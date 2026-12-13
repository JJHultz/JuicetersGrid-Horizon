//! The Patch Bay (docs/GEAR.md): the upgrade station. Put a piece of gear on it and it charges and repairs it from the
//! network; its screen makes it into its line's next version, fits patches (both bought with materials from the player's
//! inventory, once they've researched them) and swaps the rack parts powered gear runs on. The gear lies on the bench
//! for everyone to see.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

use mod_api::{
    BlockEntityPart, BlockEntitySubmitEvent, BlockEntityTickEvent, BlockEntityTicksEvent, BlockEntityUpdateTagEvent,
    BlockPart, CanPlaceItemEvent, ClientHost, Compound, Host, ItemDisplayContext, ItemKey, ItemStack, MenuButtonEvent,
    MenuContainer, MenuPart, MenuSlotRulesEvent, ModContainer, Registrar, Screen, ScreenClickEvent,
    ScreenDrawEvent, ScreenEvent, ServerHost, SoundSource, Tag, Text,
};

use crate::content;
use crate::gear::{self, Gear, Kind, Line};
use crate::gear_item::{self, Held, can_pay, count};
use crate::grid::{self, Snapshot};
use crate::research::{self, Research};
use crate::server_rack::{facing_vec, prop, tr};
use crate::util::{self, MOD, Saved, crt, inside, slot};

pub const BLOCK: &str = "patch_bay";
pub const MENU: &str = "juicetersgrid:patch_bay";
const GEAR_SLOT: usize = 0;
const PART_SLOT: usize = 1;
const SLOTS: usize = 2;
pub const DATA_COUNT: usize = 4;

/// FE a point of wear takes to repair.
const REPAIR_COST: i64 = 40;
/// How often the power it took is put into the gear: not every tick, so the stack isn't rewritten each one.
const APPLY_TICKS: i64 = 10;

// What it's doing.
const EMPTY: i32 = 0;
const READY: i32 = 1;
const CHARGING: i32 = 2;
const REPAIRING: i32 = 3;
const NO_POWER: i32 = 4;

const KEY_ASKED: &str = "asked";
const KEY_BANK: &str = "bank";
const KEY_LOOK: &str = "look";
/// Which gear lies on the bench: its place in [`Kind::all`], from 1.
const SYNC_KIND: &str = "kind";
const SYNC_GEAR: &str = "gear";

/// FE/t a piece of gear of version `v` is repaired with.
fn repair_rate(v: u8) -> i64 {
    [20, 40, 80][usize::from(v.clamp(1, 3)) - 1]
}

/// What a version costs at the bench, on top of the one before it.
fn version_cost(kind: Kind) -> &'static [(&'static str, u32)] {
    match (kind.line, kind.v) {
        (_, 3) => &[("juicetersgrid:nano_chip", 8), ("minecraft:netherite_ingot", 1)],
        (Line::SafeBoots | Line::NumPad, _) => &[("juicetersgrid:microchip", 12), ("minecraft:diamond", 4)],
        _ => &[("juicetersgrid:switch", 1), ("minecraft:diamond", 3)],
    }
}

/// The version after this one, if there's one.
fn next(kind: Kind) -> Option<Kind> {
    (kind.v < 3).then(|| Kind::new(kind.line, kind.v + 1))
}

struct Keys {
    /// Each patch's materials, as items.
    costs: Vec<Vec<(ItemKey, u32)>>,
    /// And each later version's.
    versions: Vec<(Kind, Vec<(ItemKey, u32)>)>,
    parts: Vec<(ItemKey, &'static str, content::PartStats)>,
}

static KEYS: OnceLock<Keys> = OnceLock::new();

pub fn register(registrar: &mut dyn Registrar) {
    let costs =
        gear::PATCHES.iter().map(|p| p.cost.iter().map(|(id, n)| (registrar.item_key(id), *n)).collect()).collect();
    let versions = Kind::all()
        .filter(|k| k.v > 1)
        .map(|k| (k, version_cost(k).iter().map(|(id, n)| (registrar.item_key(id), *n)).collect()))
        .collect();
    let parts = content::PARTS
        .iter()
        .filter(|(_, p)| gear::PART_KINDS.contains(&p.kind))
        .map(|(name, p)| (registrar.item_key(&format!("{MOD}:{name}")), *name, *p))
        .collect();
    let _ = KEYS.set(Keys { costs, versions, parts });
}

/// Its gear and its spare part are the player's business: hoppers reach neither.
pub fn container() -> ModContainer {
    ModContainer {
        slots: SLOTS,
        faces: [vec![], vec![], vec![], vec![], vec![], vec![]],
        inputs: vec![],
        outputs: vec![],
        menu: Some(MENU.to_owned()),
    }
}

/// Which of the three part places a rack part goes in, its name and its numbers.
fn part_of(item: ItemKey) -> Option<(usize, &'static str, content::PartStats)> {
    let (_, name, stats) = KEYS.get()?.parts.iter().find(|(k, ..)| *k == item)?;
    Some((gear::PART_KINDS.iter().position(|k| *k == stats.kind)?, name, *stats))
}

fn may_hold(slot: usize, stack: &ItemStack) -> bool {
    match slot {
        GEAR_SLOT => gear_item::kind_in(stack).is_some(),
        PART_SLOT => part_of(stack.item()).is_some(),
        _ => false,
    }
}

// --- fitting ---------------------------------------------------------------------------------------------

/// Where a patch stands for a piece of gear and the player at the bench.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Standing {
    Fitted,
    /// Both forks come with version 3.
    BuiltIn,
    NeedsVersion(u8),
    NeedsResearch,
    Open,
}

fn standing(gear: &Gear, v: u8, patch: usize, research: &Research) -> Standing {
    let p = &gear::PATCHES[patch];
    if gear::is_fork(patch) && v >= 3 {
        Standing::BuiltIn
    } else if gear.has(patch) {
        Standing::Fitted
    } else if v < p.version {
        Standing::NeedsVersion(p.version)
    } else if !research.has(p.id) {
        Standing::NeedsResearch
    } else {
        Standing::Open
    }
}

/// What row `row` of the list costs: the next version, or a patch.
fn cost(kind: Kind, row: usize) -> &'static [(ItemKey, u32)] {
    let Some(keys) = KEYS.get() else {
        return &[];
    };
    match row {
        VERSION => next(kind).and_then(|to| keys.versions.iter().find(|(k, _)| *k == to)).map_or(&[], |(_, c)| c),
        _ if row >= PATCHES => &keys.costs[patch_at(kind.line, row)],
        _ => &[],
    }
}

// --- the block entity ------------------------------------------------------------------------------------

pub struct PatchBayPart;

#[mod_api::horizon_part]
impl BlockPart for PatchBayPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for PatchBayPart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        Some(may_hold(event.slot as usize, event.stack))
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let Some(level) = util::level_now(host) else {
            return;
        };
        let pos = event.pos;
        let now = level.game_time(&*host).unwrap_or(0);
        if event.entity.items.len() != SLOTS {
            event.entity.items.resize(SLOTS, None);
        }
        let mut saved = Saved::take(&mut event.entity.nbt);
        let asked = saved.long(KEY_ASKED);
        let fraction = grid::take_outcome(level, pos).map_or(0.0, |o| o.fraction).clamp(0.0, 1.0);
        let mut bank = saved.long(KEY_BANK) + (asked as f64 * f64::from(fraction)).floor() as i64;

        let mut held = event.entity.items[GEAR_SLOT].take().and_then(Held::of);
        let mut want = 0;
        let mut state = EMPTY;
        if let Some(h) = &mut held {
            let k = h.kind;
            let wear = h.stack.damage();
            if now % APPLY_TICKS == 0 && bank > 0 {
                let missing = i64::from(h.gear.capacity(k) - h.gear.charge).max(0);
                let charge = bank.min(missing);
                bank -= charge;
                if charge > 0 {
                    h.gear.charge += charge as i32;
                    gear::write(&mut h.stack, h.gear.clone(), k);
                }
                let mended = (bank / REPAIR_COST).min(i64::from(wear)) as u32;
                if mended > 0 {
                    bank -= i64::from(mended) * REPAIR_COST;
                    h.stack.set_damage(wear - mended);
                }
            }
            let charging = h.gear.charge < h.gear.capacity(k);
            let repairing = h.stack.damage() > 0;
            want = if charging { i64::from(k.version().charge_rate) } else { 0 }
                + if repairing { repair_rate(k.v) } else { 0 };
            state = match () {
                _ if want == 0 => READY,
                _ if asked > 0 && fraction <= 0.0 => NO_POWER,
                _ if charging => CHARGING,
                _ => REPAIRING,
            };
        }
        if want == 0 {
            bank = 0;
        }
        saved.set_long(KEY_ASKED, want);
        saved.set_long(KEY_BANK, bank);
        // What clients draw on the bench: sent again when it looks different.
        let look = held.as_ref().map_or(String::new(), |h| {
            let g = &h.gear;
            format!("{:?} {} {} {} {}", h.kind, g.form, g.hot, g.charge > 0, g.step(h.kind))
        });
        if saved.string(KEY_LOOK).unwrap_or_default() != look {
            saved.set_string(KEY_LOOK, Some(&look));
            host.block_entity_sync(pos);
        }
        saved.put_back(&mut event.entity.nbt);
        event.entity.items[GEAR_SLOT] = held.map(|h| h.stack);

        grid::report(level, pos, Snapshot::machine(want));
        let working = matches!(state, CHARGING | REPAIRING);
        host.set_block_property(pos, "lit", if working { "true" } else { "false" });
        let data = &mut event.entity.data;
        data.resize(DATA_COUNT, 0);
        data[0] = state;
        data[1] = (fraction * 100.0).round() as i32;
        data[2] = want as i32;
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let mut out = Compound::new();
        let stack = event.entity.items.first().and_then(|s| s.as_ref());
        let kind = stack.and_then(gear_item::kind_in).and_then(|kind| Kind::all().position(|k| k == kind));
        out.insert(SYNC_KIND.into(), Tag::Int(kind.map_or(0, |i| i as i32 + 1)));
        out.insert(SYNC_GEAR.into(), Tag::Compound(stack.and_then(|s| s.components()).map(|c| c.as_nbt().clone()).unwrap_or_default()));
        Some(out)
    }

    /// The gear, lying against the bench's panel.
    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let nbt = Tag::Compound(event.entity.nbt.clone());
        let (Some(Tag::Int(at @ 1..)), Some(Tag::Compound(patch))) = (nbt.get(SYNC_KIND), nbt.get(SYNC_GEAR)) else {
            return;
        };
        let kind = Kind::all().nth(*at as usize - 1);
        let Some(mut stack) = kind.and_then(gear_item::item).and_then(|key| ItemStack::new(key, 1)) else {
            return;
        };
        let _ = stack.apply_components(patch);
        let facing = prop(host, event.state, "facing").unwrap_or_default();
        let [fx, _, fz] = facing_vec(&facing);
        // Seen from the front, +x is to the left: the gear's own front faces south, so it turns to face the player.
        let yaw = (fx as f32).atan2(fz as f32).to_degrees();
        let draw = &mut *event.draw;
        draw.push();
        draw.translate([0.5, 0.0, 0.5]);
        draw.rotate_about([0.0, 1.0, 0.0], yaw, [0.0; 3]);
        draw.translate([0.0, 0.80, 0.02]);
        draw.rotate_about([1.0, 0.0, 0.0], -35.0, [0.0; 3]);
        draw.rotate_about([0.0, 0.0, 1.0], -45.0, [0.0; 3]);
        draw.scale([0.74; 3]);
        draw.item(&stack, ItemDisplayContext::None, None, 0);
        draw.pop();
    }

    fn menu_button(&self, host: &mut dyn ServerHost, event: &mut MenuButtonEvent<'_>) {
        let id = event.context.id;
        let Some(player) = host.player(event.context.player) else {
            return;
        };
        let Some(mut held) = event.entity.items.first().cloned().flatten().and_then(Held::of) else {
            return;
        };
        let k = held.kind;
        let mut upgraded = false;
        let done = match id {
            B_VERSION => {
                let research = research::of(host, event.context.player);
                let to = next(k).filter(|to| research.has(to.version().item));
                // Made first: nothing is paid for a version that can't be.
                let made = to.and_then(|to| gear_item::made_from(to, &held.stack)).and_then(Held::of);
                match made {
                    Some(made) if gear_item::pay(host, player, cost(k, VERSION)).is_some() => {
                        held = made;
                        upgraded = true;
                        true
                    }
                    _ => false,
                }
            }
            _ if (B_PATCH..B_PATCH + gear::PATCHES.len() as i32).contains(&id) => {
                let patch = (id - B_PATCH) as usize;
                let research = research::of(host, event.context.player);
                let open = k.line.patches().contains(&patch) && standing(&held.gear, k.v, patch, &research) == Standing::Open;
                let paid = open && gear_item::pay(host, player, &KEYS.get().expect("set at registration").costs[patch]).is_some();
                if paid {
                    held.gear.fit(patch);
                }
                paid
            }
            _ if (B_PART..B_PART + 3).contains(&id) && k.v >= 2 => {
                let place = (id - B_PART) as usize;
                let spare = event.entity.items.get(PART_SLOT).cloned().flatten();
                swap_part(&mut held, place, spare).is_some_and(|spare| {
                    event.entity.items[PART_SLOT] = spare;
                    true
                })
            }
            _ => false,
        };
        if !done {
            return;
        }
        let k = held.kind;
        held.gear.charge = held.gear.charge.min(held.gear.capacity(k));
        gear::write(&mut held.stack, held.gear, k);
        event.entity.items[GEAR_SLOT] = Some(held.stack);
        let [x, y, z] = event.context.pos.map(|n| f64::from(n) + 0.5);
        if let Some(level) = util::level_now(host) {
            level.play_sound(host, "minecraft:block.smithing_table.use", [x, y, z], SoundSource::Blocks, 0.6, 1.5);
            if upgraded {
                level.play_sound(host, "minecraft:block.beacon.power_select", [x, y, z], SoundSource::Blocks, 0.6, 1.4);
                gear_item::particles(host, level, gear_item::Puff::Crit, [x, y + 0.5, z], [0.25, 0.15, 0.25], 0.2, 24);
            }
        }
    }

    fn screen(&self, _host: &dyn Host, _event: &mut ScreenEvent<'_>) -> Option<Screen> {
        Some(Screen {
            width: W,
            height: H,
            slots: vec![Some(GEAR_XY), Some(PART_XY)],
            inventory_y: H - 82.0,
            inventory_x: 8.0,
            own_labels: true,
            own_background: true,
            ..Default::default()
        })
    }

    fn screen_draw(&self, host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
        draw(host, event);
    }

    fn screen_click(&self, host: &dyn ClientHost, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
        if event.right {
            return None;
        }
        click(host, event.at)
    }
}

/// Puts `spare` in the gear's `place`, or takes out what's there when there's no spare. Answers what's left for
/// the part slot, or `None` when that can't be done.
fn swap_part(held: &mut Held, place: usize, spare: Option<ItemStack>) -> Option<Option<ItemStack>> {
    let old = std::mem::take(&mut held.gear.parts[place]);
    let old_stack = if old.is_empty() {
        None
    } else {
        let key = KEYS.get()?.parts.iter().find(|(_, name, _)| *name == old).map(|(k, ..)| *k)?;
        Some(ItemStack::new(key, 1)?)
    };
    let refuse = |held: &mut Held| {
        held.gear.parts[place] = old.clone();
        None
    };
    let Some(spare) = spare else {
        return if old_stack.is_some() { Some(old_stack) } else { refuse(held) };
    };
    match part_of(spare.item()) {
        // One part goes in; with more of them in the slot, there's nowhere to put the old one.
        Some((at, name, stats))
            if at == place && stats.era <= held.kind.version().era && (spare.count() == 1 || old_stack.is_none()) =>
        {
            held.gear.parts[place] = name.to_owned();
            Some(if spare.count() > 1 { spare.shrink(1) } else { old_stack })
        }
        _ => refuse(held),
    }
}

pub struct PatchBayMenuPart;

#[mod_api::horizon_part]
impl MenuPart for PatchBayMenuPart {
    fn menu_slot_rules(&self, _host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container == MenuContainer::Main {
            event.may_place = event.may_place && may_hold(event.slot, event.stack);
        }
    }
}

// --- the screen ------------------------------------------------------------------------------------------

const W: f32 = 314.0;
const H: f32 = 206.0;
const GEAR_XY: [f32; 2] = [13.0, 23.0];
const PART_XY: [f32; 2] = [13.0, 63.0];
/// The small CRT that shows the gear, and the big one that lists what goes in it.
const VIEW: [f32; 4] = [38.0, 17.0, 132.0, 92.0];
const LIST: [f32; 4] = [176.0, 17.0, 130.0, 181.0];
const ROW: f32 = 9.0;
const ROWS_Y: f32 = LIST[1] + 4.0;
/// The list's rows: the next version, the three parts, then the line's patches.
const VERSION: usize = 0;
const PARTS: usize = 1;
const PATCHES: usize = PARTS + 3;
/// The most patches a line has: the list keeps room for them.
const MOST_PATCHES: usize = 10;

/// The button under the list: its word for a version is longer than a patch's.
fn button(row: usize) -> [f32; 4] {
    let wide = if row == VERSION { 52.0 } else { 37.0 };
    [LIST[0] + LIST[2] - 3.0 - wide, LIST[1] + LIST[3] - 15.0, wide, 12.0]
}

const B_VERSION: i32 = 1;
const B_PATCH: i32 = 100;
const B_PART: i32 = 200;

/// The row picked on this client.
static PICKED: AtomicUsize = AtomicUsize::new(VERSION);

fn rows(line: Line) -> usize {
    PATCHES + line.patches().len()
}

fn picked(line: Line) -> usize {
    PICKED.load(Ordering::Relaxed).min(rows(line) - 1)
}

/// The patch a row below the parts is for.
fn patch_at(line: Line, row: usize) -> usize {
    line.patches().start + row - PATCHES
}

fn row_rect(row: usize) -> [f32; 4] {
    // Gaps between the version, the parts and the patches.
    let gap = if row >= PATCHES { 8.0 } else if row >= PARTS { 4.0 } else { 0.0 };
    [LIST[0] + 2.0, ROWS_Y + gap + row as f32 * ROW, LIST[2] - 4.0, ROW]
}

/// The stacks this client sees in the open menu's two slots.
fn shown(host: &dyn ClientHost) -> (Option<Held>, Option<ItemStack>) {
    let Some(menu) = host.screen_menu() else {
        return (None, None);
    };
    let at = |i: usize| menu.slot(host, i).flatten();
    (at(GEAR_SLOT).and_then(Held::of), at(PART_SLOT))
}

/// What the button does for the picked row: its label, and whether it can be pressed.
fn offer(host: &dyn ClientHost, held: &Held, spare: Option<&ItemStack>) -> Option<(&'static str, bool)> {
    let row = picked(held.kind.line);
    if (PARTS..PATCHES).contains(&row) {
        if held.kind.v < 2 {
            return None;
        }
        let place = row - PARTS;
        let fits = spare.map(|s| {
            part_of(s.item()).is_some_and(|(at, _, p)| at == place && p.era <= held.kind.version().era)
                && (s.count() == 1 || held.gear.parts[place].is_empty())
        });
        return match (fits, held.gear.parts[place].is_empty()) {
            (Some(ok), _) => Some(("fit", ok)),
            (None, false) => Some(("take_out", true)),
            (None, true) => Some(("fit", false)),
        };
    }
    let research = research::client(host);
    let label = if row == VERSION {
        next(held.kind).filter(|to| research.has(to.version().item))?;
        "upgrade"
    } else {
        let patch = patch_at(held.kind.line, row);
        if standing(&held.gear, held.kind.v, patch, &research) != Standing::Open {
            return None;
        }
        "fit"
    };
    let me = host.local_player()?;
    let free = me.is_creative(host) == Some(true);
    Some((label, free || can_pay(&me.inventory(host).unwrap_or_default(), cost(held.kind, row))))
}

fn click(host: &dyn ClientHost, at: [f32; 2]) -> Option<i32> {
    let (held, spare) = shown(host);
    let held = held?;
    let line = held.kind.line;
    if let Some(row) = (0..rows(line)).find(|row| inside(at, row_rect(*row))) {
        PICKED.store(row, Ordering::Relaxed);
        return None;
    }
    let (_, ready) = offer(host, &held, spare.as_ref())?;
    let row = picked(line);
    (ready && inside(at, button(row))).then(|| match row {
        VERSION => B_VERSION,
        _ if row < PATCHES => B_PART + (row - PARTS) as i32,
        _ => B_PATCH + patch_at(line, row) as i32,
    })
}

fn key(name: &str) -> String {
    format!("{MOD}.patch_bay.{name}")
}

fn draw(host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
    let [ox, oy] = event.origin;
    let data = event.data;
    let draw = &mut *event.draw;
    draw.sprite("juicetersgrid:gui/patch_bay", [0.0, 0.0, W, H], [ox, oy, W, H], None);
    draw.text(&tr(host, "container.juicetersgrid.patch_bay", &[]), [ox + 8.0, oy + 5.0], crt::LABEL, false);
    draw.text("Inventory", [ox + 8.0, oy + H - 93.0], crt::LABEL, false);
    let label = |draw: &mut dyn mod_api::DrawContext, name: &str, y: f32| {
        util::crt_line(draw, &tr(host, &key(name), &[]).to_uppercase(), [ox + 11.0, oy + y], crt::LABEL);
    };
    label(draw, "gear", 43.0);
    label(draw, "part", 83.0);

    let (held, spare) = shown(host);
    let Some(held) = held else {
        let mut y = oy + VIEW[1] + 24.0;
        for line in ["empty.1", "empty.2"] {
            util::crt_line(draw, &tr(host, &key(line), &[]).to_uppercase(), [ox + VIEW[0] + 8.0, y], crt::DIM);
            y += crt::LINE;
        }
        draw_list(host, draw, [ox, oy], None, None);
        return;
    };

    // The gear itself, three times the size of a slot's, and how it's doing.
    draw.item_stack(&held.stack, [ox + VIEW[0] + 5.0, oy + VIEW[1] + 14.0], 48.0);
    let (g, k) = (&held.gear, held.kind);
    let x = ox + VIEW[0] + 60.0;
    let mut y = oy + VIEW[1] + 6.0;
    let mut line = |draw: &mut dyn mod_api::DrawContext, text: String, color: u32| {
        util::crt_line(draw, &text, [x, y], color);
        y += crt::LINE + 2.0;
    };
    line(draw, format!("VERSION {}", g.version_text(k)), crt::BRIGHT);
    let most = k.version().durability;
    line(draw, format!("WEAR {}%", held.stack.damage() * 100 / most), if held.shut_down() { crt::RED } else { crt::GREEN });
    if k.v >= 2 {
        let capacity = g.capacity(k).max(1);
        line(draw, format!("CHARGE {}%", i64::from(g.charge) * 100 / i64::from(capacity)), crt::GREEN);
        line(draw, format!("{}/{}", util::fe(i64::from(g.charge)), util::fe(i64::from(capacity))), crt::DIM);
    }
    let (status, color) = match slot(data, 0) {
        CHARGING => ("> CHARGING", crt::BRIGHT),
        REPAIRING => ("> REPAIRING", crt::BRIGHT),
        NO_POWER => ("> NO POWER", crt::RED),
        _ => ("> READY", crt::GREEN),
    };
    line(draw, status.to_owned(), color);
    if matches!(slot(data, 0), CHARGING | REPAIRING) {
        line(draw, format!("{} FE/T {}%", slot(data, 2), slot(data, 1)), crt::DIM);
    }
    draw_list(host, draw, [ox, oy], Some(&held), spare.as_ref());
}

fn draw_list(
    host: &dyn ClientHost,
    draw: &mut dyn mod_api::DrawContext,
    [ox, oy]: [f32; 2],
    held: Option<&Held>,
    spare: Option<&ItemStack>,
) {
    let Some(held) = held else {
        return;
    };
    let (g, k) = (&held.gear, held.kind);
    let (v, line) = (k.v, k.line);
    let research = research::client(host);
    let right = LIST[0] + LIST[2] - 5.0;
    let width = |draw: &dyn mod_api::DrawContext, s: &str| draw.text_width(s) * crt::SCALE;
    for row in 0..rows(line) {
        let [x, y, w, h] = row_rect(row);
        if row == picked(line) {
            draw.fill([ox + x, oy + y, w, h], 0xFF1C3A24);
        }
        let (name, status, color) = if row == VERSION {
            let to = next(k);
            let (status, color) = match to {
                None => ("latest", crt::BRIGHT),
                Some(to) if research.has(to.version().item) => ("open", crt::AMBER),
                Some(_) => ("locked", crt::DIM),
            };
            (format!("VERSION {}", to.unwrap_or(k).v), tr(host, &key(status), &[]).to_uppercase(), color)
        } else if row < PATCHES {
            let kind = ["CPU", "POWER", "COOLER"][row - PARTS];
            let part = &g.parts[row - PARTS];
            match () {
                _ if v < 2 => (kind.to_owned(), "V2".to_owned(), crt::DIM),
                _ if part.is_empty() => (kind.to_owned(), "--".to_owned(), crt::DIM),
                _ => (kind.to_owned(), tr(host, &format!("item.{MOD}.{part}"), &[]).to_uppercase(), crt::GREEN),
            }
        } else {
            let patch = patch_at(line, row);
            let name = tr(host, &format!("{MOD}.gear.patch.{}", gear::PATCHES[patch].id), &[]).to_uppercase();
            let (status, color) = match standing(g, v, patch, &research) {
                Standing::Fitted => ("fitted", crt::BRIGHT),
                Standing::BuiltIn => ("built_in", crt::BRIGHT),
                Standing::NeedsVersion(2) => ("v2", crt::DIM),
                Standing::NeedsVersion(_) => ("v3", crt::DIM),
                Standing::NeedsResearch => ("locked", crt::DIM),
                Standing::Open => ("open", crt::AMBER),
            };
            (name, tr(host, &key(status), &[]).to_uppercase(), color)
        };
        util::crt_line(draw, &name, [ox + x + 2.0, oy + y + 1.5], if color == crt::DIM { crt::DIM } else { crt::GREEN });
        let at = right - width(draw, &status);
        util::crt_line(draw, &status, [ox + at, oy + y + 1.5], color);
    }

    // What the picked row does, what it costs, and the button.
    let row = picked(line);
    // Under the longest list, whatever this line's is.
    let [_, last, ..] = row_rect(PATCHES + MOST_PATCHES - 1);
    let mut y = oy + last + ROW + 4.0;
    draw.fill([ox + LIST[0] + 3.0, y - 2.0, LIST[2] - 6.0, 1.0], 0xFF1F4A2A);
    let text = if row == VERSION {
        match next(k) {
            None => tr(host, &key("version.latest"), &[]),
            Some(to) if research.has(to.version().item) => tr(host, &key(&format!("version.{}", to.v)), &[]),
            Some(to) => {
                let node = research::by_id(to.version().item).map(|n| tr(host, &n.name_key(), &[])).unwrap_or_default();
                tr(host, &key("version.locked"), &[node])
            }
        }
    } else if row < PATCHES {
        let place = row - PARTS;
        let new = |s: &ItemStack| part_of(s.item()).is_some_and(|(at, _, p)| at == place && p.era > k.version().era);
        // A dim button on its own doesn't say why.
        if v >= 2 && spare.is_some_and(new) {
            tr(host, &key("part.too_new"), &[])
        } else {
            part_text(host, g, k, place)
        }
    } else {
        tr(host, &format!("{MOD}.gear.patch.{}.what", gear::PATCHES[patch_at(line, row)].id), &[])
    };
    for line in crate::research_screen::wrap_px(draw, &text.to_uppercase(), LIST[2] - 10.0, "", 2) {
        util::crt_line(draw, &line, [ox + LIST[0] + 5.0, y + 1.0], crt::GREEN);
        y += crt::LINE;
    }
    let Some((label, ready)) = offer(host, held, spare) else {
        return;
    };
    let [bx, by, bw, bh] = button(row);
    let fit = [ox + bx, oy + by, bw, bh];
    let _ = draw.widget_button(fit, &Text::literal(tr(host, &key(label), &[])), ready, false);
    let mine = host.local_player().and_then(|p| p.inventory(host)).unwrap_or_default();
    let mut x = ox + LIST[0] + 5.0;
    for (item, n) in cost(k, row) {
        draw.item(*item, [x, fit[1] - 1.0], 12.0);
        let color = if count(&mine, *item) >= *n { crt::GREEN } else { crt::RED };
        util::crt_line(draw, &format!("x{n}"), [x + 13.0, fit[1] + 4.0], color);
        x += 28.0;
    }
}

/// What the part in `place` gives, or what one there would do.
fn part_text(host: &dyn ClientHost, g: &Gear, k: Kind, place: usize) -> String {
    let say = |name: &str, args: &[String]| tr(host, &key(&format!("part.{name}")), args);
    if k.v < 2 {
        return say("later", &[]);
    }
    if g.parts[place].is_empty() {
        return say(["cpu", "power", "cooler"][place], &[]);
    }
    match place {
        0 => say(&format!("cpu.has.{}", k.line.id()), &[format!("{:.0}", g.cpu_effect(k.line) * 100.0)]),
        1 => say("power.has", &[util::fe(i64::from(g.capacity(k)))]),
        _ => say("cooler.has", &[format!("{:.1}", g.cooling())]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn knows(nodes: &[&str]) -> Research {
        let mut r = Research::default();
        r.unlocked.extend(nodes.iter().map(|n| (*n).to_owned()));
        r
    }

    #[test]
    fn a_patch_needs_its_version_and_its_research() {
        let g = Gear::fresh(Kind::new(Line::Switchblade, 1));
        let none = knows(&[]);
        let hinges = knows(&["oiled_hinges", "batch_job", "blade_server"]);
        assert_eq!(standing(&g, 1, gear::OILED_HINGES, &none), Standing::NeedsResearch);
        assert_eq!(standing(&g, 1, gear::OILED_HINGES, &hinges), Standing::Open);
        assert_eq!(standing(&g, 1, gear::BATCH_JOB, &hinges), Standing::NeedsVersion(2));
        assert_eq!(standing(&g, 2, gear::BATCH_JOB, &hinges), Standing::Open);
        assert_eq!(standing(&g, 3, gear::BATCH_JOB, &none), Standing::BuiltIn);
        let mut g = Gear::fresh(Kind::new(Line::Switchblade, 2));
        g.fit(gear::BATCH_JOB);
        assert_eq!(standing(&g, 2, gear::BATCH_JOB, &hinges), Standing::Fitted);
        // The other fork is still open: switching costs what fitting does.
        assert_eq!(standing(&g, 2, gear::BLADE_SERVER, &hinges), Standing::Open);
    }

    #[test]
    fn the_list_fits_its_screen() {
        assert!(Line::ALL.iter().all(|line| line.patches().len() <= MOST_PATCHES));
        assert!(B_PATCH + gear::PATCHES.len() as i32 <= B_PART);
        let [_, y, _, h] = row_rect(PATCHES + MOST_PATCHES - 1);
        let [_, button, ..] = button(VERSION);
        assert!(y + h + 4.0 + 2.0 * crt::LINE + 2.0 <= button, "{} {button}", y + h);
        assert!(LIST[0] + LIST[2] <= W - 7.0 && LIST[1] + LIST[3] <= H - 7.0);
    }

    #[test]
    fn every_later_version_is_researched_and_made_here() {
        for kind in Kind::all() {
            let node = research::by_id(kind.version().item);
            assert!(node.is_some_and(|n| n.unlocks.contains(&kind.version().item)), "{kind:?}");
            match next(kind) {
                None => assert_eq!(kind.v, 3),
                Some(to) => {
                    assert_eq!((to.line, to.v), (kind.line, kind.v + 1));
                    // No more than there's room for beside the button.
                    let room = button(VERSION)[0] - LIST[0] - 5.0;
                    assert!(version_cost(to).len() as f32 * 28.0 <= room);
                }
            }
        }
    }

    #[test]
    fn newer_gear_mends_faster() {
        assert_eq!([1, 2, 3].map(repair_rate), [20, 40, 80]);
    }
}
