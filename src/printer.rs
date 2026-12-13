//! The Laser Printer (docs/GEAR.md): the machine that makes new gear and the Num Pad's keycaps. Pick a blueprint on its
//! screen and press Print: it takes the materials from your inventory into its slots and builds the thing up from the
//! bed, a row at a time, for [`PRINT_TICKS`]. Later versions are the Patch Bay's job.
//!
//! It's two blocks tall, its block entity on the lower half. The server only says which blueprint it's on and when it
//! began; everything that moves is worked out from that on each client. The laser's path goes over the rows of
//! [`print_shapes`](crate::print_shapes), and its light is drawn with the world's own geometry ([`glow`]).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use mod_api::{
    BlockEntityEvent, BlockEntityPart, BlockEntitySubmitEvent, BlockEntityTickEvent, BlockEntityTicksEvent, BlockEntityUpdateTagEvent,
    BlockPart, CanPlaceItemEvent, ClientHost, Compound, CubeFace, Host, ItemDisplayContext, ItemKey, ItemStack, LevelSide,
    MenuButtonEvent, MenuContainer, MenuPart, MenuSlotRulesEvent, ModContainer, Registrar, Screen, ScreenClickEvent,
    ScreenDrawEvent, ScreenEvent, ScreenTooltipEvent, ServerHost, SoundSource, StatefulBlockEntityEvent, SubmitCustomGeometryEvent, Tag, Text,
    WorldDepth, WorldQuad,
};

use crate::gear_item::{self, can_pay, count};
use crate::grid::{self, Snapshot};
use crate::print_shapes::{SHAPES, Shape};
use crate::server_rack::{facing_vec, prop, tr};
use crate::util::{self, MOD, Saved, crt, inside, slot};
use crate::{gear, research};

pub const BLOCK: &str = "laser_printer";
pub const MENU: &str = "juicetersgrid:laser_printer";
/// How long everything takes to print: 15 seconds.
pub const PRINT_TICKS: i32 = 300;
/// FE a tick while it prints: what one Combustion Generator makes.
pub const POWER: i64 = 40;
const OUTPUT: usize = 3;
const SLOTS: usize = 4;
pub const DATA_COUNT: usize = 4;

// What it's doing.
const IDLE: i32 = 0;
const PRINTING: i32 = 1;
const NO_POWER: i32 = 2;
const FULL: i32 = 3;

const KEY_PICK: &str = "blueprint";
const KEY_PROGRESS: &str = "progress";
const KEY_READY: &str = "ready";
const KEY_DONE: &str = "done";
const KEY_LOOK: &str = "look";

// What clients are sent: the print it's on and what lies in its output (their places in `PRINTS`, from 1), when the
// print began (or how far it got, while it stands still), when the last one was done, and the finished thing's own data.
const SYNC_PRINT: &str = "print";
const SYNC_ON: &str = "on";
const SYNC_FROM: &str = "from";
const SYNC_MADE: &str = "made";
const SYNC_DATA: &str = "made_data";

/// A blueprint: what it makes, what that takes (the first thing lends gear its name and enchantments), and the research
/// it needs.
pub struct Print {
    pub id: &'static str,
    pub inputs: &'static [(&'static str, u32)],
    pub research: &'static str,
}

const fn print(id: &'static str, inputs: &'static [(&'static str, u32)], research: &'static str) -> Print {
    Print { id, inputs, research }
}

const CHIP: &str = "juicetersgrid:microchip";
const BUTTON: &str = "minecraft:stone_button";

/// The first blueprints are the lines' own, in their order; the keycaps follow.
pub const PRINTS: &[Print] = &[
    print("switchblade", &[("minecraft:iron_sword", 1), ("minecraft:iron_pickaxe", 1), (CHIP, 4)], "switchblade"),
    print("microkernel", &[("minecraft:iron_axe", 1), ("minecraft:iron_shovel", 1), (CHIP, 4)], "microkernel"),
    print("patch_cable", &[("juicetersgrid:poe_cable", 8), ("minecraft:lead", 1), (CHIP, 4)], "patch_cable"),
    print("safe_boots", &[("minecraft:iron_boots", 1), ("minecraft:leather", 4), (CHIP, 4)], "safe_boots"),
    print("num_pad", &[(BUTTON, 9), ("juicetersgrid:copper_wire", 4), (CHIP, 4)], "num_pad"),
    print("keycap_shift", &[(BUTTON, 1), (CHIP, 2), ("minecraft:ender_pearl", 1)], "num_pad"),
    print("keycap_caps_lock", &[(BUTTON, 1), (CHIP, 2), ("minecraft:note_block", 1)], "num_pad"),
    print("keycap_page_up", &[(BUTTON, 1), (CHIP, 2), ("minecraft:ladder", 8)], "page_up"),
    print("keycap_esc", &[(BUTTON, 1), (CHIP, 2), ("minecraft:feather", 4)], "page_up"),
    print("keycap_home", &[(BUTTON, 1), (CHIP, 2), ("minecraft:compass", 1)], "home_key"),
    print("keycap_pause", &[(BUTTON, 1), (CHIP, 2), ("minecraft:packed_ice", 2)], "pause_key"),
    print("keycap_alt_tab", &[(BUTTON, 1), (CHIP, 2), ("minecraft:ender_pearl", 2)], "pause_key"),
    print("keycap_ctrl_z", &[(BUTTON, 1), (CHIP, 2), ("minecraft:clock", 1)], "undo_key"),
    print("keycap_print_screen", &[(BUTTON, 1), (CHIP, 2), ("minecraft:armor_stand", 1)], "undo_key"),
];

/// How many of them are gear.
const GEAR: usize = gear::Line::ALL.len();

struct Keys {
    inputs: Vec<Vec<(ItemKey, u32)>>,
    outputs: Vec<ItemKey>,
}

static KEYS: OnceLock<Keys> = OnceLock::new();

fn keys() -> &'static Keys {
    KEYS.get().expect("blueprints are resolved at registration")
}

pub fn register(registrar: &mut dyn Registrar) {
    let inputs =
        PRINTS.iter().map(|p| p.inputs.iter().map(|(id, n)| (registrar.item_key(id), *n)).collect()).collect();
    let outputs = PRINTS.iter().map(|p| registrar.item_key(&format!("{MOD}:{}", p.id))).collect();
    let _ = KEYS.set(Keys { inputs, outputs });
}

/// Hoppers bring what the picked blueprint takes from the top and sides, and take prints from the bottom.
pub fn container() -> ModContainer {
    let inputs = vec![0, 1, 2];
    ModContainer {
        slots: SLOTS,
        faces: [vec![OUTPUT], inputs.clone(), inputs.clone(), inputs.clone(), inputs.clone(), inputs.clone()],
        inputs,
        outputs: vec![OUTPUT],
        menu: Some(MENU.to_owned()),
    }
}

fn by_id(id: &str) -> Option<usize> {
    PRINTS.iter().position(|p| p.id == id)
}

fn loaded(index: usize, items: &[Option<ItemStack>]) -> bool {
    let stacks: Vec<ItemStack> = items.iter().take(OUTPUT).flatten().cloned().collect();
    can_pay(&stacks, &keys().inputs[index])
}

/// Uses up one print's materials and answers what they make.
fn make(index: usize, items: &mut [Option<ItemStack>]) -> Option<ItemStack> {
    let mut first = None;
    for (i, (item, n)) in keys().inputs[index].iter().enumerate() {
        let mut left = *n;
        for place in items.iter_mut().take(OUTPUT) {
            let Some(stack) = place.take_if(|s| left > 0 && s.item() == *item) else {
                continue;
            };
            if i == 0 && first.is_none() {
                first = Some(stack.clone());
            }
            let take = left.min(stack.count());
            left -= take;
            *place = stack.shrink(take);
        }
    }
    let made = ItemStack::new(keys().outputs[index], 1)?;
    match gear_item::kind_in(&made) {
        Some(kind) => gear_item::made_from(kind, &first?),
        None => Some(made),
    }
}

/// The output has room for it.
fn fits(host: &dyn Host, index: usize, out: Option<&ItemStack>) -> bool {
    let Some(made) = ItemStack::new(keys().outputs[index], 1) else {
        return false;
    };
    out.is_none_or(|out| out.is_stackable_with(&made) && out.count() < host.max_stack_size(out.item()).unwrap_or(64))
}

// --- the block entity ------------------------------------------------------------------------------------

pub struct PrinterPart;

#[mod_api::horizon_part]
impl BlockPart for PrinterPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for PrinterPart {
    /// Only the lower half holds the printer.
    fn stateful_block_entity(&self, _host: &dyn Host, event: &mut StatefulBlockEntityEvent<'_>) {
        event.stateful = true;
    }

    fn block_entity(&self, level: LevelSide, event: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        let level = match level {
            LevelSide::Server(level) | LevelSide::Client(level) => level,
        };
        (level.state_property(event.state, "half") != Some("upper")).then(Compound::new)
    }

    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    /// Hoppers: only what the picked blueprint takes, each thing in its own slot.
    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        let place = event.slot as usize;
        let mut nbt = event.entity.nbt.clone();
        let pick = Saved::take(&mut nbt).string(KEY_PICK).and_then(|id| by_id(&id));
        Some(pick.is_some_and(|pick| {
            keys().inputs[pick].get(place).is_some_and(|(item, _)| place < OUTPUT && event.stack.item() == *item)
        }))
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
        let mut progress = saved.int(KEY_PROGRESS);
        let was_ready = saved.int(KEY_READY) != 0;
        let fraction = grid::take_outcome(level, pos).map_or(0.0, |o| o.fraction);
        let powered = was_ready && fraction >= 0.999;
        let pick = saved.string(KEY_PICK).and_then(|id| by_id(&id));

        let mut items = std::mem::take(&mut event.entity.items);
        let centre = [f64::from(pos[0]) + 0.5, f64::from(pos[1]) + 1.0, f64::from(pos[2]) + 0.5];
        let sound = |host: &mut dyn ServerHost, name: &str, volume: f32, pitch: f32| {
            level.play_sound(host, name, centre, SoundSource::Blocks, volume, pitch);
        };
        let ready = |host: &dyn Host, items: &[Option<ItemStack>]| {
            pick.filter(|p| loaded(*p, items) && fits(host, *p, items[OUTPUT].as_ref()))
        };
        match ready(&*host, &items) {
            Some(print) if powered => {
                if progress == 0 {
                    sound(host, "minecraft:block.beacon.activate", 0.5, 1.7);
                } else if progress % 40 == 0 {
                    sound(host, "minecraft:block.beacon.ambient", 0.6, 1.9);
                }
                progress += 1;
                if progress >= PRINT_TICKS {
                    progress = 0;
                    if let Some(made) = make(print, &mut items) {
                        items[OUTPUT] = match items[OUTPUT].take() {
                            None => Some(made),
                            Some(mut out) => {
                                let _ = out.grow(1);
                                Some(out)
                            }
                        };
                    }
                    saved.set_long(KEY_DONE, now);
                    sound(host, "minecraft:block.beacon.power_select", 0.5, 1.6);
                    gear_item::particles(host, level, gear_item::Puff::Crit, centre, [0.15, 0.2, 0.15], 0.15, 14);
                }
            }
            Some(_) => {}
            None => progress = 0,
        }

        let on_it = pick.filter(|p| loaded(*p, &items));
        let next = ready(&*host, &items).is_some();
        grid::report(level, pos, Snapshot::machine(if next { POWER } else { 0 }));
        let state = match () {
            _ if on_it.is_none() => IDLE,
            _ if !next => FULL,
            _ if was_ready && !powered => NO_POWER,
            _ => PRINTING,
        };
        let on = state == PRINTING && powered;
        let status = if on { "on" } else { "off" };
        host.set_block_property(pos, "status", status);
        host.set_block_property(util::above(pos), "status", status);

        // Clients work out the rest from when it began, so nothing is sent while it runs.
        let made = items[OUTPUT].as_ref().and_then(|s| keys().outputs.iter().position(|k| *k == s.item()));
        let from = if on { now - i64::from(progress) } else { i64::from(progress) };
        let look = format!("{on_it:?} {on} {from} {made:?} {}", saved.long(KEY_DONE));
        let changed = saved.string(KEY_LOOK).unwrap_or_default() != look;
        if changed {
            saved.set_string(KEY_LOOK, Some(&look));
        }
        saved.set_int(SYNC_PRINT, on_it.map_or(0, |p| p as i32 + 1));
        saved.set_int(SYNC_ON, i32::from(on));
        saved.set_long(SYNC_FROM, from);
        saved.set_int(KEY_PROGRESS, progress);
        saved.set_int(KEY_READY, i32::from(next));
        saved.put_back(&mut event.entity.nbt);
        event.entity.items = items;
        if changed {
            host.block_entity_sync(pos);
        }

        // 0 state, 1 blueprint + 1, 2 progress permille, 3 seconds left.
        let data = &mut event.entity.data;
        data.resize(DATA_COUNT, 0);
        data[0] = state;
        data[1] = on_it.map_or(0, |p| p as i32 + 1);
        data[2] = progress * 1000 / PRINT_TICKS;
        data[3] = (PRINT_TICKS - progress + 19) / 20;
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let mut nbt = event.entity.nbt.clone();
        let saved = Saved::take(&mut nbt);
        let mut out = Compound::new();
        out.insert(SYNC_PRINT.into(), Tag::Int(saved.int(SYNC_PRINT)));
        out.insert(SYNC_ON.into(), Tag::Int(saved.int(SYNC_ON)));
        out.insert(SYNC_FROM.into(), Tag::Long(saved.long(SYNC_FROM)));
        out.insert(KEY_DONE.into(), Tag::Long(saved.long(KEY_DONE)));
        let stack = event.entity.items.get(OUTPUT).and_then(|s| s.as_ref());
        let made = stack.and_then(|s| keys().outputs.iter().position(|k| *k == s.item()));
        out.insert(SYNC_MADE.into(), Tag::Int(made.map_or(0, |i| i as i32 + 1)));
        let data = stack.and_then(|s| s.components()).map(|c| c.as_nbt().clone()).unwrap_or_default();
        out.insert(SYNC_DATA.into(), Tag::Compound(data));
        Some(out)
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        submit(host, event);
    }

    /// Print takes the materials from the player and loads them; Cancel gives them back.
    fn menu_button(&self, host: &mut dyn ServerHost, event: &mut MenuButtonEvent<'_>) {
        let Some(player) = host.player(event.context.player) else {
            return;
        };
        if event.entity.items.len() != SLOTS {
            event.entity.items.resize(SLOTS, None);
        }
        let mut nbt = event.entity.nbt.clone();
        let busy = Saved::take(&mut nbt)
            .string(KEY_PICK)
            .and_then(|id| by_id(&id))
            .is_some_and(|p| loaded(p, &event.entity.items));
        let id = event.context.id;
        let wanted = usize::try_from(id - B_PRINT).ok().filter(|i| *i < PRINTS.len());
        let pick = match wanted {
            None if id == B_CANCEL => None,
            Some(print) if !busy && research::of(host, event.context.player).has(PRINTS[print].research) => Some(print),
            _ => return,
        };
        // What's left in the slots goes back first: it may be what the next print needs.
        for place in 0..OUTPUT {
            if let Some(stack) = event.entity.items[place].take() {
                let _ = player.give_stack(host, stack);
            }
        }
        if let Some(print) = pick {
            let Some(paid) = gear_item::pay(host, player, &keys().inputs[print]) else {
                return;
            };
            for (place, stack) in paid.into_iter().enumerate() {
                event.entity.items[place] = Some(stack);
            }
        }
        let mut saved = Saved::take(&mut event.entity.nbt);
        saved.set_string(KEY_PICK, pick.map(|p| PRINTS[p].id));
        saved.set_int(KEY_PROGRESS, 0);
        saved.put_back(&mut event.entity.nbt);
    }

    fn screen(&self, _host: &dyn Host, _event: &mut ScreenEvent<'_>) -> Option<Screen> {
        Some(Screen {
            width: W,
            height: H,
            slots: IN_XY.iter().map(|xy| Some(*xy)).chain([Some(OUT_XY)]).collect(),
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
        if let Some(i) = (0..PRINTS.len()).find(|i| inside(event.at, cell(*i))) {
            PICKED.store(i, Ordering::Relaxed);
            return None;
        }
        let (label, ready) = offer(host, event.data);
        (ready && inside(event.at, BUTTON_AT)).then(|| if label == "cancel" { B_CANCEL } else { B_PRINT + picked() as i32 })
    }

    fn screen_tooltip(&self, host: &dyn ClientHost, event: &mut ScreenTooltipEvent<'_>) {
        if let Some(i) = (0..PRINTS.len()).find(|i| inside(event.at, cell(*i))) {
            event.lines.push(item_name(host, &format!("{MOD}:{}", PRINTS[i].id)));
        } else if let Some(i) = (0..PRINTS[picked()].inputs.len()).find(|i| inside(event.at, material(*i))) {
            let (id, n) = PRINTS[picked()].inputs[i];
            event.lines.push(item_name(host, id));
            let has = count(&mine(host), keys().inputs[picked()][i].0);
            event.lines.push(format!("§7{}", say(host, "have", &[has.to_string(), n.to_string()])));
        }
    }
}

/// A player puts in what some blueprint takes; nothing goes into the output.
pub struct PrinterMenuPart;

#[mod_api::horizon_part]
impl MenuPart for PrinterMenuPart {
    fn menu_slot_rules(&self, _host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container == MenuContainer::Main {
            let item = event.stack.item();
            let known = keys().inputs.iter().any(|inputs| inputs.iter().any(|(k, _)| *k == item));
            event.may_place = event.may_place && event.slot < OUTPUT && known;
        }
    }
}

// --- the screen ------------------------------------------------------------------------------------------

const W: f32 = 314.0;
const H: f32 = 206.0;
const IN_XY: [[f32; 2]; 3] = [[13.0, 27.0], [13.0, 47.0], [13.0, 67.0]];
const OUT_XY: [f32; 2] = [153.0, 47.0];
/// The CRT that shows the print, and the one with the blueprints.
const VIEW: [f32; 4] = [36.0, 17.0, 112.0, 92.0];
const LIST: [f32; 4] = [176.0, 17.0, 130.0, 181.0];
/// How big a print can look on the first.
const SHOWN: f32 = 62.0;
const COLUMNS: usize = 7;
const CELL: f32 = 18.0;
const KEYCAPS_Y: f32 = 52.0;
/// Where the picked blueprint's own part of the list begins.
const ABOUT_Y: f32 = 120.0;
const BUTTON_AT: [f32; 4] = [LIST[0] + LIST[2] - 47.0, LIST[1] + LIST[3] - 16.0, 44.0, 13.0];

const B_CANCEL: i32 = 1;
const B_PRINT: i32 = 100;

/// The blueprint looked at on this client.
static PICKED: AtomicUsize = AtomicUsize::new(0);

fn picked() -> usize {
    PICKED.load(Ordering::Relaxed).min(PRINTS.len() - 1)
}

fn cell(i: usize) -> [f32; 4] {
    let (i, top) = if i < GEAR { (i, 0.0) } else { (i - GEAR, KEYCAPS_Y - 18.0) };
    let (column, row) = ((i % COLUMNS) as f32, (i / COLUMNS) as f32);
    [LIST[0] + 2.0 + column * CELL, LIST[1] + 12.0 + top + row * CELL, CELL, CELL]
}

/// Where the picked blueprint's `i`th material is shown.
fn material(i: usize) -> [f32; 4] {
    [LIST[0] + 5.0 + i as f32 * 40.0, ABOUT_Y + 30.0, 38.0, 18.0]
}

fn say(host: &dyn ClientHost, name: &str, args: &[String]) -> String {
    tr(host, &format!("{MOD}.{BLOCK}.{name}"), args)
}

/// An item's name, the game's own or this mod's, blocks included.
fn item_name(host: &dyn ClientHost, id: &str) -> String {
    let path = id.replace(':', ".");
    let block = format!("block.{path}");
    let name = tr(host, &block, &[]);
    if name == block { tr(host, &format!("item.{path}"), &[]) } else { name }
}

fn mine(host: &dyn ClientHost) -> Vec<ItemStack> {
    host.local_player().and_then(|p| p.inventory(host)).unwrap_or_default()
}

/// What the button does: its label, and whether it can be pressed.
fn offer(host: &dyn ClientHost, data: &[i32]) -> (&'static str, bool) {
    let look = picked();
    if slot(data, 0) != IDLE {
        return if slot(data, 1) == look as i32 + 1 { ("cancel", true) } else { ("print", false) };
    }
    let free = host.local_player().is_some_and(|me| me.is_creative(host) == Some(true));
    // What's in its slots comes back before it's paid.
    let mut has = mine(host);
    if let Some(menu) = host.screen_menu() {
        has.extend((0..OUTPUT).filter_map(|i| menu.slot(host, i).flatten()));
    }
    let known = research::client(host).has(PRINTS[look].research);
    ("print", known && (free || can_pay(&has, &keys().inputs[look])))
}

fn draw(host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
    let [ox, oy] = event.origin;
    let data = event.data;
    let draw = &mut *event.draw;
    let panel = format!("{MOD}:gui/{BLOCK}");
    draw.sprite(&panel, [0.0, 0.0, W, H], [ox, oy, W, H], None);
    draw.text(&tr(host, &format!("container.{MOD}.{BLOCK}"), &[]), [ox + 8.0, oy + 5.0], crt::LABEL, false);
    draw.text("Inventory", [ox + 8.0, oy + H - 93.0], crt::LABEL, false);
    let research = research::client(host);
    let look = picked();
    let state = slot(data, 0);
    let on = usize::try_from(slot(data, 1) - 1).ok().filter(|i| *i < PRINTS.len());

    // The print as it stands, or the blueprint alone: its outline above, what's done below, and the laser between.
    let shown = on.unwrap_or(look);
    let done = if on.is_some() { slot(data, 2) as f32 / 1000.0 } else { 0.0 };
    if let Some(shape) = shape(shown) {
        // As big as the CRT has room for, whatever its picture leaves empty around it.
        let texels = f32::from(shape.size);
        let (low, high) = rows(shape);
        let (first, last) = columns(shape);
        let (wide, tall) = (f32::from(last - first), f32::from(high + 1 - low));
        let k = (SHOWN / wide).min(SHOWN / tall).min(4.0);
        let (left, top) = (f32::from(first), texels - f32::from(high + 1));
        let px = ox + VIEW[0] + (VIEW[2] - wide * k) / 2.0;
        let py = oy + VIEW[1] + 4.0 + (SHOWN - tall * k) / 2.0;
        let cut = (1.0 - done) * tall;
        let name = format!("{MOD}:block/print/{}", shape.id);
        draw.sprite(&format!("{name}_ghost"), [left, top, wide, cut], [px, py, wide * k, cut * k], None);
        if on.is_some() && done > 0.0 {
            draw.sprite(&name, [left, top + cut, wide, tall - cut], [px, py + cut * k, wide * k, (tall - cut) * k], None);
            if state == PRINTING {
                draw.fill([px - 5.0, py + cut * k - 1.5, wide * k + 10.0, 3.0], 0x50FF5A2A);
                draw.fill([px - 5.0, py + cut * k - 0.5, wide * k + 10.0, 1.0], 0xFFFFC8A0);
            }
        }
    }
    let (status, color) = match state {
        PRINTING => ("printing", crt::BRIGHT),
        NO_POWER => ("no_power", crt::RED),
        FULL => ("full", crt::AMBER),
        _ => ("idle", crt::GREEN),
    };
    let left = ox + VIEW[0] + 5.0;
    let y = oy + VIEW[1] + VIEW[3];
    util::crt_line(draw, &format!("> {}", say(host, status, &[]).to_uppercase()), [left, y - 21.0], color);
    if matches!(state, PRINTING | NO_POWER) {
        let seconds = slot(data, 3);
        let text = format!("{}%  {}:{:02}", slot(data, 2) / 10, seconds / 60, seconds % 60);
        util::crt_line(draw, &text, [left, y - 12.0], crt::GREEN);
        draw.fill([left + 44.0, y - 11.0, 57.0, 4.0], 0xFF1F4A2A);
        draw.fill([left + 44.0, y - 11.0, (57.0 * done).floor(), 4.0], crt::AMBER);
    }

    // Every blueprint: the ones still to be researched in the dark.
    for (name, at) in [("gear", LIST[1] + 3.0), ("keycaps", LIST[1] + KEYCAPS_Y - 15.0)] {
        util::crt_line(draw, &say(host, name, &[]).to_uppercase(), [ox + LIST[0] + 5.0, oy + at], crt::DIM);
    }
    for (i, print) in PRINTS.iter().enumerate() {
        let [x, y, w, h] = cell(i);
        let (x, y) = (ox + x, oy + y);
        if i == look {
            draw.fill([x, y, w, h], 0xFF2A6A3C);
        }
        draw.item(keys().outputs[i], [x + 1.0, y + 1.0], 16.0);
        if !research.has(print.research) {
            draw.fill([x, y, w, h], 0xB00E1710);
        }
    }

    // The picked one.
    let print = &PRINTS[look];
    let x = ox + LIST[0] + 5.0;
    let y = oy + ABOUT_Y;
    draw.fill([ox + LIST[0] + 3.0, y - 4.0, LIST[2] - 6.0, 1.0], 0xFF1F4A2A);
    let name = item_name(host, &format!("{MOD}:{}", print.id)).to_uppercase();
    util::crt_line(draw, &name, [x, y], crt::BRIGHT);
    let knows = research.has(print.research);
    let (text, color) = if knows {
        (say(host, "cost", &[(PRINT_TICKS / 20).to_string(), POWER.to_string()]), crt::GREEN)
    } else {
        let title = research::by_id(print.research).map(|n| tr(host, &n.name_key(), &[])).unwrap_or_default();
        (say(host, "needs", &[title]), crt::AMBER)
    };
    let mut line = y + crt::LINE + 2.0;
    for text in crate::research_screen::wrap_px(draw, &text.to_uppercase(), LIST[2] - 10.0, "", 2) {
        util::crt_line(draw, &text, [x, line], color);
        line += crt::LINE;
    }
    let has = mine(host);
    for (i, (item, n)) in keys().inputs[look].iter().enumerate() {
        let [mx, my, ..] = material(i);
        draw.item(*item, [ox + mx, oy + my], 16.0);
        let enough = count(&has, *item) >= *n || on == Some(look);
        util::crt_line(draw, &format!("x{n}"), [ox + mx + 18.0, oy + my + 5.0], if enough { crt::GREEN } else { crt::RED });
    }
    let (label, ready) = offer(host, data);
    let [bx, by, bw, bh] = BUTTON_AT;
    let _ = draw.widget_button([ox + bx, oy + by, bw, bh], &Text::literal(say(host, label, &[])), ready, false);
}

// --- what it looks like ----------------------------------------------------------------------------------
//
// In model units (16 a block) from the lower block's corner, as the block's model has them when it faces north: the bed
// is at 8, the gantry's rails at 25, and the print stands in the middle, facing the same way as the printer.

const BED: f32 = 8.0;
const RAIL: f32 = 25.0;
const FOOT: f32 = 23.4;
/// The most room a print has.
const TALL: f32 = 13.6;
const WIDE: f32 = 11.0;
/// Where the head waits.
const PARKED: f32 = 12.6;
/// The ticks it takes to get going, and to go back.
const SLIDE: f32 = 12.0;
const FULL_BRIGHT: u32 = 0xF000F0;

fn shape(index: usize) -> Option<&'static Shape> {
    let id = PRINTS[index].id;
    SHAPES.iter().find(|s| s.id == id)
}

/// A shape's lowest and highest row.
fn rows(shape: &Shape) -> (u8, u8) {
    (shape.runs.first().map_or(0, |r| r.0), shape.runs.last().map_or(0, |r| r.0))
}

/// Its first column and the one after its last.
fn columns(shape: &Shape) -> (u8, u8) {
    let first = shape.runs.iter().map(|r| r.1).min().unwrap_or(0);
    (first, shape.runs.iter().map(|r| r.2).max().unwrap_or(first + 1))
}

/// Where a shape stands: its scale, the middle and the foot of it in its own model's units, and how those go with the
/// picture's pixels.
struct Placed {
    scale: f32,
    middle: f32,
    floor: f32,
    unit: f32,
    origin: f32,
}

/// Gear's pictures have half a model unit a pixel, a plain item's one (tools/gear_draw.py).
fn place(shape: &Shape) -> Placed {
    let (unit, origin) = if shape.size == 16 { (1.0, 0.0) } else { (0.5, -4.0) };
    let (low, high) = rows(shape);
    let (first, last) = columns(shape);
    let (tall, wide) = (f32::from(high + 1 - low) * unit, f32::from(last - first) * unit);
    Placed {
        scale: (TALL / tall).min(WIDE / wide).min(1.0),
        middle: f32::from(first + last) / 2.0 * unit + origin,
        floor: f32::from(low) * unit + origin,
        unit,
        origin,
    }
}

impl Placed {
    /// A point of the picture (pixels from its left and its bottom) in the printer: across, and up. The print faces
    /// north with the printer, so its left is to the east.
    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let (x, y) = (x * self.unit + self.origin, y * self.unit + self.origin);
        [8.0 - (x - self.middle) * self.scale, BED + (y - self.floor) * self.scale]
    }
}

/// Where the laser is in a print `done` of the way (0 to 1): the row, the pixel it's on, and whether that's to be drawn.
/// Rows go there and back.
fn spot(shape: &Shape, done: f32) -> (u8, f32, bool) {
    let (low, high) = rows(shape);
    let at = done.clamp(0.0, 0.9999) * f32::from(high + 1 - low);
    let row = low + at as u8;
    let mut runs = shape.runs.iter().filter(|r| r.0 == row).peekable();
    if runs.peek().is_none() {
        return (row, f32::from(shape.size) / 2.0, false);
    }
    let (first, last) = runs.clone().fold((255, 0), |(a, b), r| (a.min(r.1), b.max(r.2)));
    let along = at.fract();
    let along = if (row - low) % 2 == 0 { along } else { 1.0 - along };
    let x = f32::from(first) + along * f32::from(last - first);
    (row, x, runs.any(|r| x >= f32::from(r.1) && x <= f32::from(r.2)))
}

/// Whether a run of the row being drawn has been passed: answers how much of it is there.
fn drawn(run: &(u8, u8, u8, u8), low: u8, row: u8, x: f32) -> Option<[f32; 2]> {
    let [a, b] = [f32::from(run.1), f32::from(run.2)];
    match run.0.cmp(&row) {
        std::cmp::Ordering::Less => Some([a, b]),
        std::cmp::Ordering::Greater => None,
        std::cmp::Ordering::Equal if (row - low) % 2 == 0 => (x > a).then(|| [a, b.min(x)]),
        std::cmp::Ordering::Equal => (x < b).then(|| [a.max(x), b]),
    }
}

/// A printer's point (across, up, deep) in the world.
fn world(pos: [i32; 3], facing: &str, [x, y, z]: [f32; 3]) -> [f64; 3] {
    let (dx, dz) = (f64::from(x) / 16.0 - 0.5, f64::from(z) / 16.0 - 0.5);
    // North is how it's modelled; the others are that turned about its middle.
    let [fx, _, fz] = facing_vec(facing).map(f64::from);
    let (wx, wz) = (-dz * fx - dx * fz, -dz * fz + dx * fx);
    [f64::from(pos[0]) + 0.5 + wx, f64::from(pos[1]) + f64::from(y) / 16.0, f64::from(pos[2]) + 0.5 + wz]
}

/// A laser at work, as the last frame saw it.
struct Beam {
    pos: [i32; 3],
    facing: String,
    /// Where it meets the print, and where the head is.
    hit: [f32; 2],
    head: f32,
    /// The rows just drawn, still hot: their left bottom and right top, half their depth, and how hot.
    hot: Vec<([f32; 2], [f32; 2], f32, f32)>,
    burning: bool,
    time: f64,
    seen: Instant,
}

static BEAMS: Mutex<Vec<Beam>> = Mutex::new(Vec::new());

fn submit(host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
    let mut nbt = event.entity.nbt.clone();
    let saved = Saved::take(&mut nbt);
    let index = |key: &str| usize::try_from(saved.int(key) - 1).ok().filter(|i| *i < PRINTS.len());
    let on = saved.int(SYNC_ON) != 0;
    let facing = prop(host, event.state, "facing").unwrap_or_else(|| "north".to_owned());
    let draw = &mut *event.draw;
    let partial = draw.partial();
    let since = |tick: i64| (draw.game_time() - tick) as f32 + partial;
    let ticks = if on { since(saved.long(SYNC_FROM)) } else { saved.long(SYNC_FROM) as f32 };
    let ticks = ticks.clamp(0.0, PRINT_TICKS as f32);
    let after = since(saved.long(KEY_DONE)).max(0.0);
    let time = draw.animation_time();
    let printing = index(SYNC_PRINT).and_then(|i| Some((shape(i)?, ticks / PRINT_TICKS as f32)));
    let made = index(SYNC_MADE);

    let turn = match facing.as_str() {
        "east" => -90.0,
        "south" => 180.0,
        "west" => 90.0,
        _ => 0.0,
    };
    let light = draw.light();
    draw.push();
    draw.rotate_about([0.0, 1.0, 0.0], turn, [0.5; 3]);

    let mut head = PARKED;
    if let Some((shape, done)) = printing {
        let placed = place(shape);
        let (row, x, burning) = spot(shape, done);
        let (low, _) = rows(shape);
        let hit = placed.at(x, f32::from(row) + 1.0);
        // The head slides out to where it starts.
        let out = if ticks < SLIDE { smooth(ticks / SLIDE) } else { 1.0 };
        head = PARKED + (hit[0] - PARKED) * out;
        let sprite = format!("{MOD}:block/print/{}", shape.id);
        let texel = 16.0 / f32::from(shape.size);
        let top = f32::from(shape.size);
        for (i, run) in shape.runs.iter().enumerate() {
            let Some([a, b]) = drawn(run, low, row, x) else {
                continue;
            };
            let y = f32::from(run.0);
            let ([x1, y0], [x0, y1]) = (placed.at(a, y), placed.at(b, y + 1.0));
            let deep = f32::from(run.3) / 10.0 * placed.scale / 2.0;
            // North shows the picture as it is: its left is east, which is where `a` went.
            let uv = [b * texel, (top - y - 1.0) * texel, a * texel, (top - y) * texel];
            let front = Some(CubeFace::new(&sprite).with_uv([uv[2], uv[1], uv[0], uv[3]]));
            let back = Some(CubeFace::new(&sprite).with_uv(uv));
            let end = |at: f32| Some(CubeFace::new(&sprite).with_uv([at * texel, uv[1], (at + 1.0) * texel, uv[3]]));
            let covered = |row: u8| {
                shape.runs[i.saturating_sub(12)..(i + 12).min(shape.runs.len())]
                    .iter()
                    .any(|r| r.0 == row && r.1 <= run.1 && r.2 >= run.2 && r.3 >= run.3 && drawn(r, low, spot(shape, done).0, x) == Some([f32::from(r.1), f32::from(r.2)]))
            };
            let up = if covered(run.0 + 1) { None } else { back };
            let down = if run.0 > 0 && covered(run.0 - 1) { None } else { back };
            draw.cube([x0, y0, 8.0 - deep], [x1, y1, 8.0 + deep], [down, up, front, back, end(b - 1.0), end(a)], 0xFFFFFF);
        }
        // What's still to come, as light.
        let cut = f32::from(row) + 1.0;
        if cut < top {
            let ghost = format!("{sprite}_ghost");
            let ([x1, y0], [x0, y1]) = (placed.at(0.0, cut), placed.at(top, top));
            let [x0, x1, y0, y1, z] = [x0, x1, y0, y1, 8.0].map(|v| v / 16.0);
            let v = (top - cut) * texel;
            draw.set_light(FULL_BRIGHT);
            draw.quad(&ghost, [[x1, y1, z], [x1, y0, z], [x0, y0, z], [x0, y1, z]], [0.0, 0.0, 16.0, v], 0xFFFFFF);
            draw.quad(&ghost, [[x0, y1, z], [x0, y0, z], [x1, y0, z], [x1, y1, z]], [16.0, 0.0, 0.0, v], 0xFFFFFF);
            draw.set_light(light);
        }
        if on && out >= 1.0 {
            let hot = shape
                .runs
                .iter()
                .filter(|r| r.0 <= row && row - r.0 < 4)
                .filter_map(|r| {
                    let [a, b] = drawn(r, low, row, x)?;
                    let age = f32::from(row - r.0) + (done * f32::from(rows(shape).1 + 1 - low)).fract();
                    let deep = f32::from(r.3) / 20.0 * placed.scale;
                    Some((placed.at(a, f32::from(r.0)), placed.at(b, f32::from(r.0) + 1.0), deep, (1.0 - age / 4.0).max(0.0)))
                })
                .collect();
            shine(Beam { pos: event.pos, facing, hit, head, hot, burning, time: f64::from(time), seen: Instant::now() });
        }
    } else if let Some(index) = made {
        // Done: the thing itself, where it was printed, turning so you can look at it.
        if let Some(shape) = shape(index) {
            let placed = place(shape);
            if after < SLIDE {
                head = PARKED + (placed.at(spot(shape, 1.0).1, 0.0)[0] - PARKED) * (1.0 - smooth(after / SLIDE));
            }
            if let Some(mut stack) = ItemStack::new(keys().outputs[index], 1) {
                let synced = Tag::Compound(event.entity.nbt.clone());
                if let Some(Tag::Compound(data)) = synced.get(SYNC_DATA) {
                    let _ = stack.apply_components(data);
                }
                let spun = if after < 20.0 { 0.0 } else { (after - 20.0) * 1.5 };
                draw.push();
                draw.translate([0.5, (BED + (8.0 - placed.floor) * placed.scale) / 16.0, 0.5]);
                draw.rotate_about([0.0, 1.0, 0.0], 180.0 + spun % 360.0, [0.0; 3]);
                draw.scale([placed.scale; 3]);
                draw.translate([(8.0 - placed.middle) / 16.0, 0.0, 0.0]);
                if shape.leans {
                    draw.rotate_about([0.0, 0.0, 1.0], 45.0, [0.0; 3]);
                }
                draw.set_light(light);
                draw.item(&stack, ItemDisplayContext::None, None, 0);
                draw.pop();
            }
        }
    }

    // The head on its rails, and the foot the laser comes out of.
    let part = |name: &str| format!("{MOD}:block/{BLOCK}_{name}");
    let (casing, nozzle, lens) = (part("head"), part("nozzle"), part("lens"));
    // A box this high up has no pixels of its own in the picture, so each face is told its part.
    let boxed = |sprite, side: [f32; 4], top: [f32; 4], foot: [f32; 4]| {
        let [side, top, foot] = [side, top, foot].map(|uv| Some(CubeFace::new(sprite).with_uv(uv)));
        [foot, top, side, side, side, side]
    };
    let whole = [0.0, 0.0, 16.0, 16.0];
    let faces = boxed(&casing, whole, [0.0, 1.0, 16.0, 7.0], [0.0, 14.0, 16.0, 16.0]);
    draw.cube([head - 2.0, RAIL - 0.6, 3.4], [head + 2.0, RAIL + 1.6, 12.6], faces, 0xFFFFFF);
    let faces = boxed(&nozzle, whole, whole, [0.0, 12.0, 16.0, 16.0]);
    draw.cube([head - 1.0, FOOT, 6.9], [head + 1.0, RAIL - 0.6, 9.1], faces, 0xFFFFFF);
    if on {
        draw.set_light(FULL_BRIGHT);
    }
    let glass = if on { 0xFFFFFF } else { 0x6A4038 };
    draw.cube([head - 0.4, FOOT - 0.3, 7.6], [head + 0.4, FOOT, 8.4], boxed(&lens, whole, whole, whole), glass);
    draw.set_light(light);
    draw.pop();
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn shine(beam: Beam) {
    let mut beams = BEAMS.lock().unwrap_or_else(|e| e.into_inner());
    beams.retain(|b| b.pos != beam.pos && b.seen.elapsed() < Duration::from_millis(250));
    beams.push(beam);
}

/// The lasers' light: the head's beam and the two from the back corners, the rows still glowing, and sparks.
pub fn glow(event: &mut SubmitCustomGeometryEvent<'_>) {
    let mut beams = BEAMS.lock().unwrap_or_else(|e| e.into_inner());
    beams.retain(|b| b.seen.elapsed() < Duration::from_millis(250));
    if beams.is_empty() {
        return;
    }
    let camera = event.view.camera;
    let mut quads = Vec::new();
    for beam in beams.iter() {
        let at = |p: [f32; 3]| world(beam.pos, &beam.facing, p);
        for ([x1, y0], [x0, y1], deep, heat) in &beam.hot {
            let alpha = (heat * heat * 190.0) as u32;
            let color = (alpha << 24) | if *heat > 0.8 { 0xFFD8A8 } else { 0xFF6A28 };
            for z in [7.95 - deep, 8.05 + deep] {
                let corners = [[*x0, *y0, z], [*x1, *y0, z], [*x1, *y1, z], [*x0, *y1, z]].map(at);
                let [a, b, c, d] = corners;
                quads.push(WorldQuad::new(corners, color, WorldDepth::Tested));
                quads.push(WorldQuad::new([b, a, d, c], color, WorldDepth::Tested));
            }
        }
        if !beam.burning {
            continue;
        }
        let [hx, hy] = beam.hit;
        let hit = at([hx, hy, 8.0]);
        // It flickers a little.
        let beat = 0.85 + 0.15 * (beam.time * 2.7).sin();
        for (from, wide) in [([beam.head, FOOT, 8.0], 1.0), ([3.0, RAIL, 13.0], 0.6), ([13.0, RAIL, 13.0], 0.6)] {
            let way = [at(from), hit];
            for (width, color) in [(0.16, 0x28FF2A10u32), (0.07, 0x80FF4A20), (0.022, 0xFFFFE0D0)] {
                ray(&mut quads, way, camera, width * wide * beat, color);
            }
        }
        // Where they meet.
        for (size, color) in [(0.14, 0x40FF6A30u32), (0.07, 0xA0FFB070), (0.032, 0xFFFFFFFF)] {
            star(&mut quads, hit, camera, size * beat, color);
        }
        // Each spark lives for eight ticks, thrown a way of its own.
        for i in 0..9u32 {
            let life = 8.0;
            let clock = beam.time / life + f64::from(i) / 9.0;
            let (age, born) = (clock.fract() * life, clock.floor() as i64);
            let mut seed = (born as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (u64::from(i) << 32 | 0x51ED);
            let mut random = || {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                (seed >> 40) as f64 / f64::from(1u32 << 24) * 2.0 - 1.0
            };
            let speed = [random() * 0.035, 0.035 + random().abs() * 0.04, random() * 0.035];
            let where_ = |t: f64| {
                [hit[0] + speed[0] * t, hit[1] + speed[1] * t - 0.0075 * t * t, hit[2] + speed[2] * t]
            };
            let fade = (255.0 * (1.0 - age / life)) as u32;
            ray(&mut quads, [where_((age - 0.8).max(0.0)), where_(age)], camera, 0.014, (fade << 24) | 0xFFC070);
        }
    }
    drop(beams);
    for batch in quads.chunks(512) {
        let _ = event.draw.quads(batch);
    }
}

type P = [f64; 3];

fn minus(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn plus(a: P, b: P, k: f64) -> P {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}

fn across(a: P, b: P) -> P {
    let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let n = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt().max(1e-9);
    c.map(|v| v / n)
}

/// A flat strip that turns to face the camera.
fn ray(quads: &mut Vec<WorldQuad>, [a, b]: [P; 2], camera: P, width: f64, color: u32) {
    let side = across(minus(b, a), minus(camera, a));
    let half = width / 2.0;
    let [p, q, r, s] = [plus(a, side, half), plus(a, side, -half), plus(b, side, -half), plus(b, side, half)];
    quads.push(WorldQuad::new([p, q, r, s], color, WorldDepth::Tested));
    quads.push(WorldQuad::new([q, p, s, r], color, WorldDepth::Tested));
}

/// A square that faces the camera.
fn star(quads: &mut Vec<WorldQuad>, at: P, camera: P, size: f64, color: u32) {
    let to = minus(camera, at);
    let right = across([0.0, 1.0, 0.0], to);
    let up = across(to, right);
    // A little toward the camera, so the print it's on doesn't hide it.
    let n = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt().max(1e-9);
    let at = plus(at, to, 0.06 / n);
    let corner = |x: f64, y: f64| plus(plus(at, right, x * size), up, y * size);
    let [p, q, r, s] = [corner(-1.0, 0.0), corner(0.0, -1.0), corner(1.0, 0.0), corner(0.0, 1.0)];
    quads.push(WorldQuad::new([p, q, r, s], color, WorldDepth::Tested));
    quads.push(WorldQuad::new([q, p, s, r], color, WorldDepth::Tested));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_starts_here_and_every_print_has_a_shape() {
        for (i, line) in gear::Line::ALL.iter().enumerate() {
            assert_eq!(PRINTS[i].id, gear::Kind::new(*line, 1).version().item);
        }
        for (i, print) in PRINTS.iter().enumerate() {
            assert!(research::by_id(print.research).is_some_and(|n| n.unlocks.contains(&print.id)), "{}", print.id);
            assert!(!print.inputs.is_empty() && print.inputs.len() <= OUTPUT, "{}", print.id);
            let shape = shape(i).unwrap_or_else(|| panic!("{} has no shape", print.id));
            // From the bottom up, as it's printed.
            assert!(shape.runs.windows(2).all(|w| (w[0].0, w[0].1) < (w[1].0, w[1].1)), "{}", print.id);
        }
        assert_eq!(PRINTS.len(), SHAPES.len());
        assert_eq!(PRINT_TICKS, 15 * 20);
    }

    #[test]
    fn prints_fit_between_the_bed_and_the_head() {
        for shape in SHAPES {
            let placed = place(shape);
            for (row, a, b, _) in shape.runs {
                let ([x1, y0], [x0, y1]) = (placed.at(f32::from(*a), f32::from(*row)), placed.at(f32::from(*b), f32::from(*row) + 1.0));
                assert!(x0 >= 2.4 && x1 <= 13.6 && x0 < x1, "{} {x0} {x1}", shape.id);
                assert!(y0 >= BED - 0.01 && y1 < FOOT - 0.5, "{} {y0} {y1}", shape.id);
            }
        }
    }

    #[test]
    fn the_laser_goes_up_row_by_row_and_there_and_back() {
        let shape = Shape { id: "", size: 16, leans: false, runs: &[(2, 4, 8, 10), (3, 4, 6, 10), (3, 7, 8, 10)] };
        assert_eq!(spot(&shape, 0.0), (2, 4.0, true));
        assert_eq!(spot(&shape, 0.25), (2, 6.0, true));
        // The second row comes back from the right, over a gap.
        assert_eq!(spot(&shape, 0.5), (3, 8.0, true));
        assert_eq!(spot(&shape, 0.6875), (3, 6.5, false));
        assert_eq!(drawn(&shape.runs[0], 2, 2, 6.0), Some([4.0, 6.0]));
        assert_eq!(drawn(&shape.runs[0], 2, 3, 6.5), Some([4.0, 8.0]));
        assert_eq!(drawn(&shape.runs[1], 2, 3, 6.5), None);
        assert_eq!(drawn(&shape.runs[2], 2, 3, 6.5), Some([7.0, 8.0]));
        assert_eq!(drawn(&shape.runs[1], 2, 2, 8.0), None);
    }

    #[test]
    fn its_points_turn_with_it() {
        // A point before the middle of its front, whichever way that is.
        let front = [8.0, 8.0, 0.0];
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6);
        assert!(near(world([0; 3], "north", front), [0.5, 0.5, 0.0]));
        assert!(near(world([0; 3], "south", front), [0.5, 0.5, 1.0]));
        assert!(near(world([0; 3], "east", front), [1.0, 0.5, 0.5]));
        assert!(near(world([0; 3], "west", front), [0.0, 0.5, 0.5]));
        // East of the middle when it faces north is south of it when it faces east.
        assert!(near(world([0; 3], "north", [16.0, 0.0, 8.0]), [1.0, 0.0, 0.5]));
        assert!(near(world([0; 3], "east", [16.0, 0.0, 8.0]), [0.5, 0.0, 1.0]));
    }

    #[test]
    fn the_screen_has_room_for_every_blueprint() {
        let last = cell(PRINTS.len() - 1);
        assert!(last[1] + last[3] <= ABOUT_Y - 4.0);
        assert!(cell(GEAR - 1)[1] + CELL <= cell(GEAR)[1] - 6.0);
        let [_, y, _, h] = material(0);
        assert!(y + h <= BUTTON_AT[1]);
        assert!(material(2)[0] + 34.0 <= LIST[0] + LIST[2]);
    }
}
