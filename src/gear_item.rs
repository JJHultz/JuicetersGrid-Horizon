//! What every line of gear shares in the world (docs/GEAR.md): finding a piece and changing it, the keys and what
//! they ask for, folding, what hits and blocks cost, what it learns from them, and what a stack alone decides. What a
//! line does that no other does is in its own module.
//!
//! - What it digs like is the `minecraft:tool` on its stack, changed with its shape ([`gear::write`]), so the game
//!   itself knows what it can harvest. Power, overclocking, heat and habits come on top, in [`dig_speed`].
//! - What it hits like is its attribute modifiers, which depend on the stack alone ([`attributes`]), and the
//!   bonuses of the moment, in [`incoming_damage`].
//! - What an action costs is settled at the end of the tick ([`tick`]): during a hit or a break the game holds its
//!   own copy of the stack and would write it back over ours.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};

use mod_api::{ParticleKey, ParticleOptions, 
    AttackEntityEvent, AttributeModifier, AttributeOperation, BlockFace, BlockHit, BlockKey, BreakBlockEvent,
    CanPerformActionEvent, ClientHost, DamageItemEvent,
    EntityRef, EquipmentSlot, EquipmentSlotGroup, Flow, GetEnchantmentLevelEvent, Hand, Host, HostSide,
    IPayloadContext, Identifier, InteractionResult, InventoryTickEvent, ItemAttributeModifierEvent,
    HostBlockStates, ItemDecorationsEvent, ItemKey, ItemPart, ItemStack, KeyConflictContext, KeyRegistration, LevelRef,
    LivingDeathEvent, LivingIncomingDamageEvent, PayloadCodec, PayloadId, PlayerBreakSpeedEvent,
    PlayerDestroyedBlockEvent, PlayerRef, Registrar, ServerHost, ShouldCauseBlockBreakResetEvent,
    ShouldCauseReequipAnimationEvent, SoundSource, Text, ToServer, TooltipEvent, UseItemEvent, UseOnEvent,
};

use crate::gear::{self, Gear, Kind, Line};
use crate::{microkernel, num_pad, patch_cable, safe_boots, switchblade};
use crate::util::{self, MOD};

static KEYS: OnceLock<Vec<(ItemKey, Kind)>> = OnceLock::new();
static TO_SERVER: OnceLock<ToServer<Action>> = OnceLock::new();

/// The world's game time as of its last tick, for hooks that are told no level.
static NOW: AtomicI64 = AtomicI64::new(0);

pub fn now() -> i64 {
    NOW.load(Ordering::Relaxed)
}

// The keys Controls lists under this mod.
pub const KEY_FOLD: &str = "gear_fold";
pub const KEY_TURBO: &str = "gear_turbo";
pub const KEY_DETACH: &str = "gear_detach";
pub const KEY_PANEL: &str = "gear_panel";

pub fn register(registrar: &mut dyn Registrar) {
    // In the order of `Puff`.
    let _ = PARTICLES.set(["cloud", "crit", "portal", "gust", "snowflake"].map(|name| registrar.particle_key(&format!("minecraft:{name}"))));
    let keys: Vec<(ItemKey, Kind)> =
        Kind::all().map(|k| (registrar.item_key(&format!("{MOD}:{}", k.version().item)), k)).collect();
    for (key, _) in &keys {
        registrar.item_part(*key, GearPart);
    }
    let _ = KEYS.set(keys);
    for (id, key) in [
        (KEY_FOLD, "key.keyboard.r"),
        (KEY_TURBO, "key.keyboard.v"),
        (KEY_DETACH, "key.keyboard.h"),
        (KEY_PANEL, "key.keyboard.k"),
    ] {
        bind(registrar, id, key);
    }
    let mut payloads = registrar.payload_handlers();
    let mut view = payloads.registrar("1");
    let _ = TO_SERVER.set(view.play_to_server_typed::<Action>(PayloadId(format!("{MOD}:gear_action")), on_action));
}

pub fn bind(registrar: &mut dyn Registrar, id: &str, key: &str) {
    let mapping = KeyRegistration::new(id, key).label(&format!("key.{MOD}.{id}")).context(KeyConflictContext::InGame);
    registrar.register_key_mapping(mapping);
}

// --- finding a piece and changing it ---------------------------------------------------------------------

/// Which gear a stack is, if it's any.
pub fn kind_in(stack: &ItemStack) -> Option<Kind> {
    let item = stack.item();
    KEYS.get()?.iter().find(|(key, _)| *key == item).map(|(_, kind)| *kind)
}

pub fn item(kind: Kind) -> Option<ItemKey> {
    KEYS.get()?.iter().find(|(_, k)| *k == kind).map(|(key, _)| *key)
}

/// A piece of gear: its stack, what it is and what it remembers.
pub struct Held {
    pub stack: ItemStack,
    pub kind: Kind,
    pub gear: Gear,
}

impl Held {
    pub fn of(stack: ItemStack) -> Option<Held> {
        let kind = kind_in(&stack)?;
        let gear = gear::read(&stack, kind);
        Some(Held { stack, kind, gear })
    }

    pub fn shut_down(&self) -> bool {
        gear::shut_down(&self.stack, self.kind)
    }

    /// Runs on power and has some, and isn't worn out.
    pub fn powered(&self) -> bool {
        self.gear.powered(self.kind.v) && !self.shut_down()
    }

    /// Version 1 works without power; later ones need charge for what they do by themselves.
    pub fn works(&self) -> bool {
        !self.shut_down() && (self.kind.v < 2 || self.gear.charge > 0)
    }

    /// One of its line's forks, and the power to run it.
    pub fn forked(&self, fork: usize) -> bool {
        self.gear.forked(self.kind.v, fork) && self.powered()
    }
}

/// What `entity` holds in its main hand, if that's gear.
pub fn held_by(host: &dyn Host, entity: EntityRef) -> Option<Held> {
    Held::of(host.living(entity)?.hand_item(host, Hand::Main)?)
}

pub fn held(host: &dyn Host, player: PlayerRef) -> Option<Held> {
    held_by(host, player.entity())
}

/// What `player` holds, if it's of this line.
pub fn held_of(host: &dyn Host, player: PlayerRef, line: Line) -> Option<Held> {
    held(host, player).filter(|h| h.kind.line == line)
}

/// The piece of a line that works for `player` now: in the hand, on the feet, or for a pad anywhere on them.
pub fn carried(host: &dyn Host, player: PlayerRef, line: Line) -> Option<Held> {
    let of_line = |stack: ItemStack| Held::of(stack).filter(|h| h.kind.line == line);
    let living = host.living(player.entity())?;
    match line {
        Line::SafeBoots => of_line(living.equipment(host, EquipmentSlot::Feet)?),
        Line::NumPad => [Hand::Main, Hand::Off]
            .into_iter()
            .find_map(|hand| of_line(living.hand_item(host, hand)?))
            .or_else(|| player.inventory(host)?.into_iter().find_map(of_line)),
        _ => of_line(living.hand_item(host, Hand::Main)?),
    }
}

// The inventory's own numbers for what's worn and held in the off hand.
const FEET: u32 = 36;
const OFF_HAND: u32 = 40;

/// The slot [`carried`] finds a piece in.
fn slot_of(host: &dyn ServerHost, player: PlayerRef, line: Line) -> Option<u32> {
    let is_it = |stack: &ItemStack| kind_in(stack).is_some_and(|k| k.line == line);
    let selected = player.selected_slot(host)? as u32;
    let slots = player.inventory_slots(host)?;
    let at = |slot: u32| slots.iter().any(|(i, stack)| *i == slot && is_it(stack)).then_some(slot);
    match line {
        Line::SafeBoots => at(FEET),
        Line::NumPad => at(selected).or_else(|| at(OFF_HAND)).or_else(|| slots.iter().find(|(i, s)| *i < FEET && is_it(s)).map(|(i, _)| *i)),
        _ => at(selected),
    }
}

/// Changes the piece of `line` that `player` uses, where it is. `change` says whether there's anything to write.
pub fn change(host: &mut dyn ServerHost, player: PlayerRef, line: Line, change: impl FnOnce(&mut Gear, Kind) -> bool) -> bool {
    let Some(slot) = slot_of(&*host, player, line) else {
        return false;
    };
    let stack = player.inventory_slots(&*host).unwrap_or_default().into_iter().find(|(i, _)| *i == slot).map(|(_, s)| s);
    let Some(mut held) = stack.and_then(Held::of) else {
        return false;
    };
    if !change(&mut held.gear, held.kind) {
        return false;
    }
    let Held { mut stack, kind, gear } = held;
    gear::write(&mut stack, gear, kind);
    player.update_inventory_slot(host, slot, stack).is_ok()
}

/// A new piece of `kind` made from `from`: its name, its enchantments and everything gear remembers come along, its
/// wear doesn't.
pub fn made_from(kind: Kind, from: &ItemStack) -> Option<ItemStack> {
    let mut made = ItemStack::new(item(kind)?, 1)?;
    let mut kept = from.components().map(|c| c.as_nbt().clone()).unwrap_or_default();
    kept.retain(|key, _| !matches!(key.to_string_lossy().as_str(), "minecraft:damage" | "minecraft:tool"));
    let _ = made.apply_components(&kept);
    let mut gear = gear::read(&made, kind);
    // A new version comes with a full battery, shut, and cool.
    gear.charge = gear.capacity(kind);
    (gear.form, gear.hot, gear.turbo, gear.detached, gear.heat) = (0, false, false, false, 0.0);
    gear::write(&mut made, gear, kind);
    Some(made)
}

/// How many of an item there are in some stacks.
pub fn count(stacks: &[ItemStack], item: ItemKey) -> u32 {
    stacks.iter().filter(|s| s.item() == item).map(|s| s.count()).sum()
}

pub fn can_pay(stacks: &[ItemStack], costs: &[(ItemKey, u32)]) -> bool {
    costs.iter().all(|(item, n)| count(stacks, *item) >= *n)
}

/// Takes materials from the player's main inventory and answers them, in the order of `costs`; a player in creative
/// keeps theirs. `None`, and nothing taken, when there aren't enough.
pub fn pay(host: &mut dyn ServerHost, player: PlayerRef, costs: &[(ItemKey, u32)]) -> Option<Vec<ItemStack>> {
    if player.has_infinite_materials(&*host) == Some(true) {
        return costs.iter().map(|(item, n)| ItemStack::new(*item, *n)).collect();
    }
    let mut slots: Vec<(u32, Option<ItemStack>)> =
        player.inventory_slots(&*host)?.into_iter().filter(|(i, _)| *i < 36).map(|(i, s)| (i, Some(s))).collect();
    let stacks: Vec<ItemStack> = slots.iter().filter_map(|(_, s)| s.clone()).collect();
    if !can_pay(&stacks, costs) {
        return None;
    }
    let mut taken = Vec::with_capacity(costs.len());
    for (item, n) in costs {
        let mut left = *n;
        let mut got: Option<ItemStack> = None;
        for (i, slot) in &mut slots {
            let Some(stack) = slot.take_if(|s| left > 0 && s.item() == *item) else {
                continue;
            };
            let take = left.min(stack.count());
            left -= take;
            got = match got {
                None => stack.clone().shrink(stack.count() - take),
                Some(mut got) => {
                    let _ = got.grow(take);
                    Some(got)
                }
            };
            *slot = stack.shrink(take);
            player.set_inventory_slot(host, *i, slot.clone()).ok()?;
        }
        taken.push(got?);
    }
    Some(taken)
}

/// Wears the piece of `line` that `player` uses, wherever it is. It stops one short of breaking ([`GearPart`]).
pub fn wear(host: &mut dyn ServerHost, player: PlayerRef, line: Line, n: i32) {
    let Some(slot) = slot_of(&*host, player, line) else {
        return;
    };
    let held = match slot {
        OFF_HAND => Some(EquipmentSlot::OffHand),
        _ if player.selected_slot(&*host).is_some_and(|i| i as u32 == slot) => Some(EquipmentSlot::MainHand),
        _ => None,
    };
    if let Some(living) = host.living(player.entity())
        && let Some(hand) = held
    {
        living.hurt_and_break(host, hand, n);
    } else if player.is_creative(&*host) != Some(true)
        && let Some((_, mut stack)) = player.inventory_slots(&*host).unwrap_or_default().into_iter().find(|(i, _)| *i == slot)
        && let Some(kind) = kind_in(&stack)
    {
        let most = kind.version().durability - 1;
        stack.set_damage((stack.damage() + n.max(0) as u32).min(most));
        let _ = player.update_inventory_slot(host, slot, stack);
    }
}

pub fn sound(host: &mut dyn ServerHost, player: PlayerRef, name: &str, volume: f32, pitch: f32) {
    if let (Some(level), Some(at)) = (player.level(&*host), player.entity().position(&*host)) {
        level.play_sound(host, name, at, SoundSource::Players, volume, pitch);
    }
}

/// The plain particles gear makes.
#[derive(Clone, Copy, Debug)]
pub enum Puff {
    Cloud,
    Crit,
    Portal,
    Gust,
    Snowflake,
}

static PARTICLES: OnceLock<[ParticleKey; 5]> = OnceLock::new();

/// `n` of a particle around a player: their whole body, or just the feet for a cloud.
pub fn puff(host: &mut dyn ServerHost, player: PlayerRef, what: Puff, n: i32) {
    if let (Some(level), Some(at)) = (player.level(&*host), player.entity().position(&*host)) {
        let tall = if matches!(what, Puff::Cloud) { 0.05 } else { 0.6 };
        particles(host, level, what, [at[0], at[1] + tall, at[2]], [0.2, tall, 0.2], 0.02, n);
    }
}

/// `n` of a particle around `at`.
pub fn particles(host: &mut dyn ServerHost, level: LevelRef, puff: Puff, at: [f64; 3], spread: [f64; 3], speed: f64, n: i32) {
    if let Some(keys) = PARTICLES.get() {
        level.send_particles(host, &ParticleOptions::simple(keys[puff as usize]), None, at, spread, speed, n);
    }
}

pub fn say(host: &mut dyn ServerHost, player: PlayerRef, key: &str, args: Vec<Text>, color: &str) {
    let mut style = mod_api::text::TextStyle::default();
    style.color = Some(color.to_owned());
    let _ = player.action_bar(host, tr(key, args).with_style(style));
}

/// "Turbo Button: ready in 12 s".
pub fn say_wait(host: &mut dyn ServerHost, player: PlayerRef, what: Text, ticks: i64) {
    let seconds = (ticks as f64 / 20.0).ceil() as i64;
    say(host, player, "wait", vec![what, num(seconds)], "yellow");
}

/// The name of something a habit is about: `block:minecraft:stone`.
pub fn habit_name(key: &str) -> Text {
    let (kind, id) = key.split_once(':').unwrap_or(("block", key));
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    Text::translate(&format!("{}.{ns}.{path}", if kind == "mob" { "entity" } else { "block" }), vec![])
}

pub fn middle([a, b]: [[f64; 3]; 2]) -> [f64; 3] {
    [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0)
}

/// Whether a swing of this player's may catch `e` along the way: alive, and not a player, an armour stand or one of
/// the player's own animals.
pub fn fair_game(host: &dyn ServerHost, player: PlayerRef, e: EntityRef) -> Option<String> {
    let living = host.living(e)?;
    if e == player.entity() || living.alive(host) != Some(true) || living.owner(host) == Some(player.uuid()) {
        return None;
    }
    let kind = e.kind(host)?.id(host);
    (kind != "minecraft:player" && kind != "minecraft:armor_stand").then_some(kind)
}

/// The player's attack damage now, from what's in their hand and what they've drunk.
pub fn attack_damage(host: &dyn ServerHost, player: PlayerRef) -> f32 {
    host.living(player.entity()).and_then(|l| l.attribute_value(host, "minecraft:attack_damage")).unwrap_or(1.0) as f32
}

// --- what the player asks of it --------------------------------------------------------------------------

/// Something the player did with a piece of their gear.
#[derive(Clone, Debug, PartialEq, PayloadCodec)]
pub struct Action {
    /// Its line's place in [`Line::ALL`].
    pub line: i32,
    pub action: i32,
    pub value: i32,
    /// What it's about, for what a number can't say.
    pub name: String,
}

/// `value`: 0 turns it to its next shape, `n` to shape `n - 1`.
pub const FOLD: i32 = 0;
/// The ability its line has on the Turbo key.
pub const BURST: i32 = 1;
/// The one on the Detached Process key.
pub const SECOND: i32 = 2;
pub const OVERCLOCK: i32 = 3;
pub const MODE: i32 = 4;
pub const LOOT: i32 = 5;
/// `value`: 1 when it should only fold by hand.
pub const MANUAL: i32 = 6;
/// `name`: an item that's junk from now on, or isn't any more.
pub const JUNK: i32 = 7;
/// A Patch Cable was swung at the air.
pub const LASH: i32 = 8;
/// `value`: what Safe Boots did for their wearer ([`safe_boots::JUMPED`] and so on).
pub const MOVED: i32 = 9;
/// `value`: [`safe_boots::SAVE`] or [`safe_boots::GO`].
pub const SPOT: i32 = 10;
/// The most things on a junk list.
pub const MOST_JUNK: usize = 18;

fn on_action(value: Action, cx: &mut dyn IPayloadContext) -> Result<(), String> {
    let player = cx.player().map_err(|e| format!("{e:?}"))?;
    let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
    if let Some(line) = usize::try_from(value.line).ok().and_then(|i| Line::ALL.get(i)) {
        act(host, player, *line, value.action, value.value, &value.name);
    }
    Ok(())
}

pub fn act(host: &mut dyn ServerHost, player: PlayerRef, line: Line, action: i32, value: i32, name: &str) {
    match action {
        _ if line == Line::NumPad && action != OVERCLOCK => num_pad::act(host, player, action, value, name),
        FOLD => fold(host, player, line, u8::try_from(value - 1).ok()),
        BURST => burst(host, player, line),
        SECOND if line == Line::Switchblade => crate::detached::start(player),
        SECOND if line == Line::SafeBoots => safe_boots::spot(host, player, safe_boots::GO),
        SPOT if line == Line::SafeBoots => safe_boots::spot(host, player, value),
        MOVED if line == Line::SafeBoots => safe_boots::moved(host, player, value),
        OVERCLOCK => {
            change(host, player, line, |g, k| {
                let to = value.clamp(0, i32::from(k.version().max_overclock)) as u8;
                let moved = g.overclock != to;
                g.overclock = to;
                moved
            });
        }
        MODE | LOOT | MANUAL => {
            change(host, player, line, |g, k| {
                let allowed = k.v >= 2 && dial_open(g, k, action);
                if allowed {
                    match action {
                        MODE => g.mode = value.clamp(0, 2) as u8,
                        LOOT => g.loot = value.clamp(0, 2) as u8,
                        _ => g.manual = value != 0,
                    }
                }
                allowed
            });
        }
        LASH if line == Line::PatchCable => patch_cable::lash_out(host, player),
        JUNK => {
            let Some(id) = Identifier::parse(name).ok().filter(|id| host.item_key(id).is_some()) else {
                return;
            };
            change(host, player, line, |g, k| {
                if !dial_open(g, k, JUNK) {
                    return false;
                }
                let id = id.to_string();
                g.junk.remove(&id) || (g.junk.len() < MOST_JUNK && g.junk.insert(id))
            });
        }
        _ => {}
    }
}

/// Whether this gear has what a dial sets.
pub fn dial_open(g: &Gear, k: Kind, action: i32) -> bool {
    match (k.line, action) {
        (Line::Switchblade, MODE) => g.forked(k.v, gear::BATCH_JOB),
        (Line::Switchblade, LOOT) => g.has(gear::LOSSLESS_LOSSY),
        (Line::Microkernel, MODE) => g.forked(k.v, gear::TREE_TRAVERSAL),
        (Line::Microkernel, LOOT) => g.has(gear::FLAT_FILE),
        (Line::Microkernel, JUNK) => k.v >= 3 && g.has(gear::SPAM_FILTER),
        (Line::Switchblade | Line::Microkernel, MANUAL) => true,
        (Line::PatchCable, MODE | LOOT) => true,
        (Line::SafeBoots, MODE) => g.forked(k.v, gear::STICKY_KEYS),
        (Line::SafeBoots, LOOT) => g.forked(k.v, gear::FLOAT),
        _ => false,
    }
}

/// Folds what `player` holds into another of its shapes (`None`: the next).
pub fn fold(host: &mut dyn ServerHost, player: PlayerRef, line: Line, want: Option<u8>) {
    let now = now();
    let mut folded = None;
    change(host, player, line, |g, k| {
        let to = want.unwrap_or_else(|| g.next_form(line));
        if to == g.form || !g.can_be(line, to) || g.folding(now) || g.detached {
            return false;
        }
        if g.has(gear::REGENERATIVE) && k.v >= 3 && now - g.fold_at >= 20 {
            g.charge = (g.charge + gear::REGEN_FOLD).min(g.capacity(k));
        }
        (g.was, g.form, g.fold_at) = (g.form, to, now);
        g.snap = g.has(gear::OILED_HINGES);
        folded = Some((to, g.has(gear::OILED_HINGES)));
        true
    });
    let Some((to, oiled)) = folded else {
        return;
    };
    let open = to != 0;
    let pitch = if oiled { 1.9 } else { 1.6 } + if open { 0.1 } else { -0.1 };
    sound(host, player, if open { "minecraft:block.iron_trapdoor.open" } else { "minecraft:block.iron_trapdoor.close" }, 0.5, pitch);
    if oiled {
        sound(host, player, "minecraft:entity.player.attack.sweep", 0.15, 2.0);
    }
}

/// Switches a line's timed ability on.
fn burst(host: &mut dyn ServerHost, player: PlayerRef, line: Line) {
    let (Some(burst), Some(held)) = (line.burst(), held_of(&*host, player, line)) else {
        return;
    };
    if !held.gear.has(burst.patch) || held.kind.v < 2 || held.gear.turbo {
        return;
    }
    let now = now();
    let ready = held.gear.turbo_at + burst.ticks + burst.cooldown;
    if now < ready {
        return say_wait(host, player, patch_name(burst.patch), ready - now);
    }
    if held.shut_down() || held.gear.charge < burst.cost {
        return say(host, player, "no_charge", vec![], "red");
    }
    change(host, player, line, |g, _| {
        g.charge -= burst.cost;
        g.turbo = true;
        g.turbo_at = now;
        true
    });
    say(host, player, &format!("on.{}", gear::PATCHES[burst.patch].id), vec![], "green");
    sound(host, player, "minecraft:block.beacon.activate", 0.6, 2.0);
}

// --- what happened this tick -----------------------------------------------------------------------------

/// Something a player did with a piece of gear, settled in [`tick`].
pub enum What {
    /// A hit landed or was thrown: it costs power and heat, and uses up the fold's bonus.
    Hit,
    /// An open Switchblade's sweep around what it hit.
    Sweep { target: u32 },
    /// A Patch Cable struck, at something the game has hit already or at the air.
    Lash { target: Option<u32>, charged: bool },
    /// Its Broadcast Storm goes round.
    Whirl,
    Mined { block: String },
    /// It did something to a block: that costs power and heat, and this much wear.
    Used { wear: u32 },
    Killed { kind: String },
}

struct Event {
    player: u128,
    line: Line,
    what: What,
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
/// Gear is hurting things by its own rules: that damage is already worked out.
static OURS: AtomicBool = AtomicBool::new(false);
/// Gear is breaking blocks by its own rules: those breaks don't start more of them.
static BATCH: AtomicBool = AtomicBool::new(false);

pub fn happened(player: PlayerRef, line: Line, what: What) {
    happened_to(player.uuid(), line, what);
}

pub fn happened_to(player: u128, line: Line, what: What) {
    EVENTS.lock().unwrap_or_else(|e| e.into_inner()).push(Event { player, line, what });
}

/// Runs `work` with its hits marked as already worked out.
pub fn as_ours<T>(work: impl FnOnce() -> T) -> T {
    OURS.store(true, Ordering::Relaxed);
    let out = work();
    OURS.store(false, Ordering::Relaxed);
    out
}

pub fn attack_entity(host: &mut dyn ServerHost, event: &AttackEntityEvent<'_>) {
    let Some(player) = host.players().acting_player() else {
        return;
    };
    let Some(held) = held(&*host, player).filter(|h| !h.kind.version().hits.is_empty()) else {
        return;
    };
    happened(player, held.kind.line, What::Hit);
    match held.kind.line {
        Line::Switchblade => switchblade::attacked(host, player, &held, event.entity as u32),
        Line::PatchCable => patch_cable::attacked(host, player, &held, event.entity as u32),
        _ => {}
    }
}

/// A piece of gear's hit is about to land: the fold's bonus, a lunge, habits.
pub fn incoming_damage(event: &mut LivingIncomingDamageEvent<'_>) {
    if OURS.load(Ordering::Relaxed) || event.source.damage_type != "minecraft:player_attack" {
        return;
    }
    let Some((weapon, kind)) = event.weapon.and_then(|w| kind_in(w).map(|k| (w, k))) else {
        return;
    };
    if gear::shut_down(weapon, kind) {
        return;
    }
    let gear = gear::read(weapon, kind);
    let tip = if kind.line == Line::PatchCable { patch_cable::tip_factor(event.entity) } else { 1.0 };
    let _ = event.container.scale_original(gear.hit_factor(event.kind, now()) * tip);
    if gear.turbo && kind.line == Line::Switchblade {
        // Mobs shrug off a second hit for half a second, which would waste the turbo.
        event.container.set_post_attack_invulnerability_ticks(14);
    }
}

pub fn player_with_entity(host: &dyn ServerHost, entity: i32) -> Option<PlayerRef> {
    host.players().server_players().into_iter().find(|p| p.entity().id() == entity as u32)
}

pub fn died(host: &mut dyn ServerHost, event: &LivingDeathEvent<'_>) {
    if event.source.causing == 0 || event.source.damage_type != "minecraft:player_attack" {
        return;
    }
    let Some(player) = player_with_entity(&*host, event.source.causing) else {
        return;
    };
    if let Some(held) = held(&*host, player).filter(|h| !h.kind.version().hits.is_empty()) {
        happened(player, held.kind.line, What::Killed { kind: event.kind.to_owned() });
    }
}

// --- digging ---------------------------------------------------------------------------------------------

/// Whether `block` is what this gear digs, in the shape it's in.
fn digs(host: &dyn Host, held: &Held, block: BlockKey) -> bool {
    let tagged = |tag: &str| host.block_in_tag(block, tag) == Some(true);
    match held.kind.line {
        Line::Switchblade => held.gear.digs() && tagged(switchblade::PICKAXE),
        Line::Microkernel => microkernel::digs(held.gear.form).iter().any(|tag| tagged(tag)),
        _ => false,
    }
}

/// What its power, heat, habits and half-open blades do to how fast it digs.
pub fn dig_speed(host: HostSide, event: &mut PlayerBreakSpeedEvent) {
    let (host, now): (&dyn Host, i64) = match host {
        HostSide::Server(host) => (&*host, now()),
        HostSide::Client(host) => {
            let now = host.clock().map_or(0, |c| c.game_time);
            (&*host, now)
        }
    };
    let Some(entity) = host.entity(event.player) else {
        return;
    };
    let Some(held) = held_by(host, entity).filter(|h| !h.kind.version().hits.is_empty()) else {
        return;
    };
    if held.shut_down() {
        event.new_speed = event.new_speed.min(0.5);
        return;
    }
    let Some(block) = entity.level(host).and_then(|l| l.block(host, event.pos)) else {
        return;
    };
    if held.kind.line == Line::Microkernel && held.gear.turbo && held.powered() && microkernel::panics(host, block) {
        // At a touch.
        event.new_speed = event.new_speed.max(100_000.0);
        return;
    }
    if digs(host, &held, block) {
        event.new_speed *= held.gear.dig_factor(held.kind, &block.id(host), now);
        if held.gear.detached {
            // Just the hilt.
            event.new_speed *= 0.5;
        }
    }
}

/// A block is about to break: the gear that breaks more than one takes over.
pub fn break_block(host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
    if BATCH.load(Ordering::Relaxed) {
        return Flow::Continue;
    }
    let Some(player) = host.players().acting_player() else {
        return Flow::Continue;
    };
    let (Some(held), Some(level)) = (held(&*host, player), player.level(&*host)) else {
        return Flow::Continue;
    };
    match held.kind.line {
        Line::Switchblade => switchblade::break_block(host, player, level, &held, event.pos),
        Line::Microkernel => microkernel::break_block(host, player, level, &held, event.pos),
        _ => Flow::Continue,
    }
}

/// The eight blocks round `pos`, flat against the face being dug, that the same tool digs.
pub fn area(host: &dyn ServerHost, level: LevelRef, player: PlayerRef, pos: [i32; 3], tag: &str) -> Vec<[i32; 3]> {
    let hardness = |p: [i32; 3]| level.block_state(host, p).and_then(|s| host.block_states().destroy_speed(s));
    let tagged = |p: [i32; 3]| level.block(host, p).is_some_and(|b| host.block_in_tag(b, tag) == Some(true));
    let Some(hit) = player.entity().pick(host, 7.0).filter(|h| !h.miss && tagged(pos)) else {
        return Vec::new();
    };
    let (a, b) = match hit.face {
        BlockFace::Up | BlockFace::Down => ([1, 0, 0], [0, 0, 1]),
        BlockFace::North | BlockFace::South => ([1, 0, 0], [0, 1, 0]),
        _ => ([0, 0, 1], [0, 1, 0]),
    };
    // Nothing much harder than what was dug: no obsidian for the price of stone.
    let limit = hardness(pos).unwrap_or(0.0).max(1.0) * 2.0 + 0.5;
    (-1..=1)
        .flat_map(|i| (-1..=1).map(move |j| (i, j)))
        .filter(|at| *at != (0, 0))
        .map(|(i, j)| [0, 1, 2].map(|k| pos[k] + a[k] * i + b[k] * j))
        .filter(|p| tagged(*p) && hardness(*p).is_some_and(|h| (0.0..=limit).contains(&h)))
        .collect()
}

/// Breaks the block at `pos` and as many of `more` as the gear has the power and the life left for.
pub fn break_all(host: &mut dyn ServerHost, player: PlayerRef, held: &Held, pos: [i32; 3], mut more: Vec<[i32; 3]>, direct: bool) {
    let afford = (held.gear.charge / held.gear.action_cost(held.kind)).max(1) as usize;
    let life = held.kind.version().durability.saturating_sub(held.stack.damage() + 1) as usize;
    more.truncate(afford.min(life).saturating_sub(1));
    BATCH.store(true, Ordering::Relaxed);
    player.destroy_block(host, pos, direct);
    for pos in more {
        player.destroy_block(host, pos, direct);
    }
    BATCH.store(false, Ordering::Relaxed);
}

/// A piece of gear breaks one block for its player: it drops, wears and counts as if they had.
pub fn break_for(host: &mut dyn ServerHost, player: PlayerRef, pos: [i32; 3], direct: bool) {
    BATCH.store(true, Ordering::Relaxed);
    player.destroy_block(host, pos, direct);
    BATCH.store(false, Ordering::Relaxed);
}

pub fn destroyed(host: &mut dyn ServerHost, event: &PlayerDestroyedBlockEvent) {
    let Some(player) = host.players().acting_player() else {
        return;
    };
    if let Some(held) = held(&*host, player).filter(|h| !h.kind.version().hits.is_empty()) {
        happened(player, held.kind.line, What::Mined { block: event.state.block().id(&*host) });
    }
}

// --- the end of the tick ---------------------------------------------------------------------------------

/// The end of a level's tick: what its players did with their gear is paid for and remembered.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    if let Some(time) = level.game_time(&*host) {
        NOW.store(time, Ordering::Relaxed);
    }
    let now = now();
    let mut here: Vec<(PlayerRef, Line, Vec<What>)> = Vec::new();
    let mut add = |player: PlayerRef, line: Line, what: What| match here.iter_mut().find(|(p, l, _)| *p == player && *l == line) {
        Some((_, _, whats)) => whats.push(what),
        None => here.push((player, line, vec![what])),
    };
    let mut later = Vec::new();
    let all = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|e| e.into_inner()));
    for event in all {
        let Some(player) = host.player(event.player) else {
            continue;
        };
        // A player in another level waits for that level's tick.
        if player.level(&*host) != Some(level) {
            later.push(event);
            continue;
        }
        match event.what {
            What::Sweep { target } => switchblade::sweep(host, level, player, target),
            What::Lash { target, charged } => patch_cable::strike(host, level, player, target, charged),
            What::Whirl => patch_cable::whirl(host, level, player),
            what => add(player, event.line, what),
        }
    }
    // What those finished off, and what they cost, belongs to this tick too.
    let more = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|e| e.into_inner()));
    for event in more {
        match host.player(event.player) {
            Some(player) if !matches!(event.what, What::Sweep { .. } | What::Lash { .. } | What::Whirl) => {
                match here.iter_mut().find(|(p, l, _)| *p == player && *l == event.line) {
                    Some((_, _, whats)) => whats.push(event.what),
                    None => here.push((player, event.line, vec![event.what])),
                }
            }
            _ => later.push(event),
        }
    }
    EVENTS.lock().unwrap_or_else(|e| e.into_inner()).extend(later);
    for (player, line, whats) in here {
        settle(host, player, line, &whats, now);
    }
    crate::detached::tick(host, level, now);
    num_pad::tick(host, level);
}

fn settle(host: &mut dyn ServerHost, player: PlayerRef, line: Line, whats: &[What], now: i64) {
    let mut learned: Vec<String> = Vec::new();
    let mut overheated = false;
    let mut wear = 0;
    change(host, player, line, |g, k| {
        let mut work = 0;
        for what in whats {
            match what {
                What::Hit => {
                    work += 1;
                    g.snap = false;
                }
                What::Mined { block } => {
                    work += 1;
                    let key = format!("block:{block}");
                    if g.practise(&key, 1) {
                        learned.push(key);
                    }
                }
                What::Killed { kind } => {
                    let key = format!("mob:{kind}");
                    if g.practise(&key, 1) {
                        learned.push(key);
                    }
                    if k.v >= 3 && g.has(gear::REGENERATIVE) {
                        g.charge = (g.charge + gear::REGEN_KILL).min(g.capacity(k));
                    }
                }
                What::Used { wear: n } => {
                    work += 1;
                    wear += n;
                }
                What::Sweep { .. } | What::Lash { .. } | What::Whirl => {}
            }
        }
        overheated = g.work(k, work, now);
        true
    });
    if wear > 0
        && let Some(living) = host.living(player.entity())
    {
        living.hurt_and_break(host, EquipmentSlot::MainHand, wear as i32);
    }
    if overheated {
        say_overheated(host, player);
    }
    if let Some(key) = learned.first() {
        say_learned(host, player, key);
    }
}

pub fn say_overheated(host: &mut dyn ServerHost, player: PlayerRef) {
    say(host, player, "overheated", vec![], "red");
    sound(host, player, "minecraft:block.fire.extinguish", 0.6, 1.2);
}

pub fn say_learned(host: &mut dyn ServerHost, player: PlayerRef, key: &str) {
    say(host, player, "learned", vec![habit_name(key)], "aqua");
    sound(host, player, "minecraft:block.note_block.chime", 0.7, 1.4);
}

pub fn forget_all() {
    EVENTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    crate::detached::forget_all();
    patch_cable::forget_all();
    safe_boots::forget_all();
    num_pad::forget_all();
}

// --- what the stack alone decides ------------------------------------------------------------------------

/// What holding or wearing it changes about a player. Worn out, it does no more than a bare hand.
pub fn attributes(event: &mut ItemAttributeModifierEvent<'_>) {
    let Some(kind) = kind_in(event.stack) else {
        return;
    };
    if kind.line == Line::SafeBoots {
        return safe_boots::attributes(event, kind);
    }
    if kind.version().hits.is_empty() {
        return;
    }
    let id = |name: &str| Identifier::parse(name).ok();
    let (Some(damage), Some(speed), Some(base_damage), Some(base_speed)) = (
        id("minecraft:attack_damage"),
        id("minecraft:attack_speed"),
        id("minecraft:base_attack_damage"),
        id("minecraft:base_attack_speed"),
    ) else {
        return;
    };
    event.modifiers.remove_all_for(&damage);
    event.modifiers.remove_all_for(&speed);
    if gear::shut_down(event.stack, kind) {
        return;
    }
    let gear = gear::read(event.stack, kind);
    // A player has 1 damage and 4 attacks a second with nothing in hand.
    let add = |id: Identifier, amount: f64| AttributeModifier::new(id, amount, AttributeOperation::AddValue);
    event.modifiers.replace(damage, add(base_damage, gear.damage(kind) - 1.0), EquipmentSlotGroup::MainHand);
    event.modifiers.replace(speed, add(base_speed, gear.attack_speed(kind) - 4.0), EquipmentSlotGroup::MainHand);
    // A player reaches three blocks with nothing in hand.
    if kind.line == Line::PatchCable
        && let (Some(range), Some(own)) = (id("minecraft:entity_interaction_range"), id("juicetersgrid:cable"))
    {
        event.modifiers.replace(range, add(own, gear.reach(kind) - 3.0), EquipmentSlotGroup::MainHand);
    }
}

/// Enchantments gear gives itself.
pub fn enchantments(event: &mut GetEnchantmentLevelEvent<'_>) {
    if let Some(kind) = kind_in(event.stack)
        && kind.line == Line::Switchblade
    {
        switchblade::enchantments(event, kind);
    }
}

// --- the item --------------------------------------------------------------------------------------------

/// Every piece of gear's item part.
pub struct GearPart;

const GREEN: u32 = 0xFF55FF55;
pub const AQUA: u32 = 0xFF55FFFF;
pub const GRAY: u32 = 0xFFAAAAAA;
const GOLD: u32 = 0xFFFFAA00;
const RED: u32 = 0xFFFF5555;

pub fn tr(key: &str, args: Vec<Text>) -> Text {
    Text::translate(&format!("{MOD}.gear.{key}"), args)
}

pub fn num(n: impl ToString) -> Text {
    Text::literal(n.to_string())
}

pub fn patch_name(patch: usize) -> Text {
    tr(&format!("patch.{}", gear::PATCHES[patch].id), vec![])
}

pub fn part_name(name: &str) -> Text {
    Text::translate(&format!("item.{MOD}.{name}"), vec![])
}

/// The name of a key from its id (`key.keyboard.r`): the language's, else the letter it ends in.
fn key_name(id: &str, translated: &str) -> String {
    if translated != id {
        return translated.to_owned();
    }
    id.rsplit('.').next().unwrap_or(id).to_uppercase()
}

/// The key one of our bindings is on now. (A `keybind` text finds only the game's own bindings: it shows a mod's by
/// name, not by key.)
pub fn bound(host: &dyn ClientHost, binding: &str) -> Text {
    let Some((id, held)) = host.mod_key(MOD, binding) else {
        return Text::translate(&format!("key.{MOD}.{binding}"), vec![]);
    };
    let translated = host.text_string(&Text::translate(&id, vec![])).unwrap_or_else(|_| id.clone());
    let with: String = [(1, "Shift + "), (2, "Ctrl + "), (4, "Alt + ")]
        .iter()
        .filter(|(bit, _)| held.bits & bit != 0)
        .map(|(_, name)| *name)
        .collect();
    Text::literal(with + &key_name(&id, &translated))
}

/// The word for the shape it's in, for the lines that have more than one.
fn shape_name(g: &Gear, line: Line) -> Option<Text> {
    match line {
        Line::Switchblade => Some(tr(if g.open() { "open" } else { "closed" }, vec![])),
        Line::Microkernel => Some(tr(&format!("head.{}", gear::HEADS[usize::from(g.form.min(5))]), vec![])),
        _ => None,
    }
}

/// The tooltip's lines: what it is, what it runs on, what's been fitted, and what it has learned.
fn describe(host: &dyn ClientHost, held: &Held) -> Vec<(Text, u32)> {
    let (g, k) = (&held.gear, held.kind);
    let version = num(g.version_text(k));
    let mut lines = vec![(
        match shape_name(g, k.line) {
            Some(shape) => tr("version", vec![version, shape]),
            None => tr("version.plain", vec![version]),
        },
        GREEN,
    )];
    if held.shut_down() {
        lines.push((tr("worn_out", vec![]), RED));
    }
    if k.v >= 2 {
        let fe = |n: i32| Text::literal(util::fe(i64::from(n)));
        lines.push((tr("charge", vec![fe(g.charge), fe(g.capacity(k))]), if g.charge > 0 { AQUA } else { RED }));
        lines.push((tr("overclock", vec![num(g.overclock), num(k.version().max_overclock)]), AQUA));
        for part in g.parts.iter().filter(|p| !p.is_empty()) {
            lines.push((tr("part", vec![part_name(part)]), GRAY));
        }
    }
    let key = |id: &str| bound(host, id);
    // The ones on a key each get a line; the rest go three to a line, or the list outgrows the screen.
    let mut plain = Vec::new();
    for i in k.line.patches().filter(|i| g.has(*i)) {
        let on = match i {
            gear::DETACHED | gear::RESTORE_POINT => Some(KEY_DETACH),
            _ if k.line.burst().is_some_and(|b| b.patch == i) => Some(KEY_TURBO),
            _ => None,
        };
        match on {
            Some(binding) => lines.push((tr("patch_key", vec![patch_name(i), key(binding)]), GOLD)),
            None => plain.push(patch_name(i)),
        }
    }
    for names in plain.chunks(3) {
        lines.push((tr(&format!("patch.{}", names.len()), names.to_vec()), GOLD));
    }
    for (habit, _) in g.habits() {
        lines.push((tr("habit", vec![habit_name(habit)]), AQUA));
    }
    lines.push((tr(&format!("how.{}", k.line.id()), vec![key(KEY_FOLD)]), GRAY));
    lines.extend(num_pad::lines(g).into_iter().map(|line| (line, AQUA)));
    if k.line == Line::SafeBoots && k.v >= 3 {
        lines.push((safe_boots::spot_text(g), GRAY));
    }
    if k.line == Line::PatchCable && g.forked(k.v, gear::UPLINK) {
        lines.push((tr("how.uplink", vec![]), GRAY));
    }
    if k.v >= 2 {
        lines.push((tr("panel", vec![key(KEY_PANEL)]), GRAY));
    }
    lines
}

/// Where a right click landed on a block.
#[derive(Clone, Copy)]
pub struct At {
    pub pos: [i32; 3],
    pub hit: BlockHit,
}

impl At {
    pub fn side(&self) -> BlockFace {
        match self.hit.face {
            [0, -1, 0] => BlockFace::Down,
            [0, 0, -1] => BlockFace::North,
            [0, 0, 1] => BlockFace::South,
            [-1, 0, 0] => BlockFace::West,
            [1, 0, 0] => BlockFace::East,
            _ => BlockFace::Up,
        }
    }
}

/// A right click with gear in the main hand, at a block or past them all.
fn used(host: HostSide, hand: Hand, player: u128, at: Option<At>) -> Option<InteractionResult> {
    if hand != Hand::Main {
        return None;
    }
    match host {
        HostSide::Server(host) => {
            let player = host.player(player)?;
            let held = held(&*host, player)?;
            let line = held.kind.line;
            if player.entity().is_shift_key_down(&*host) == Some(true) && folds(line) {
                fold(host, player, line, None);
                return Some(InteractionResult::Consume);
            }
            match line {
                Line::Switchblade => switchblade::used(host, player, &held),
                Line::Microkernel => microkernel::used(host, player, &held, at),
                Line::PatchCable => patch_cable::used(host, player, &held),
                Line::NumPad => num_pad::used(host, player, &held),
                Line::SafeBoots => None,
            }
        }
        HostSide::Client(host) => {
            let me = host.local_player()?;
            let held = held(&*host, me)?;
            let line = held.kind.line;
            if me.entity().is_shift_key_down(&*host) == Some(true) && folds(line) {
                return Some(InteractionResult::Consume);
            }
            let now = host.clock().map_or(0, |c| c.game_time);
            match line {
                Line::Switchblade => switchblade::can_lunge(&held, now).then_some(InteractionResult::Consume),
                Line::Microkernel => microkernel::would(&*host, me, &held, at).then_some(InteractionResult::Success),
                Line::PatchCable => patch_cable::can_link(&*host, me, &held).then_some(InteractionResult::Consume),
                Line::NumPad => Some(InteractionResult::Consume),
                Line::SafeBoots => None,
            }
        }
    }
}

/// The lines with more than one shape.
fn folds(line: Line) -> bool {
    matches!(line, Line::Switchblade | Line::Microkernel)
}

#[mod_api::horizon_part]
impl ItemPart for GearPart {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        used(host, event.hand, event.player, None)
    }

    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        used(host, event.hand, event.player, Some(At { pos: event.pos, hit: event.hit }))
    }

    /// A Microkernel with its shears out is shears.
    fn can_perform_action(&self, _host: &dyn Host, event: &mut CanPerformActionEvent<'_>) {
        if let Some(held) = Held::of(event.stack.clone())
            && held.kind.line == Line::Microkernel
        {
            event.can_perform |= microkernel::shears(&held, event.ability);
        }
    }

    /// It never breaks: the wear stops one short, and it shuts down until it's repaired.
    fn damage_item(&self, _host: &mut dyn ServerHost, event: &mut DamageItemEvent<'_>) -> Flow {
        if let Some(kind) = kind_in(event.stack) {
            let left = kind.version().durability as i32 - 1 - event.stack.damage() as i32;
            event.amount = event.amount.min(left.max(0));
        }
        Flow::Continue
    }

    /// Things that run out by themselves: the turbo, the overheating, the detached blades.
    fn inventory_tick(&self, host: &mut dyn ServerHost, event: &mut InventoryTickEvent<'_>) {
        let Some(kind) = kind_in(event.stack) else {
            return;
        };
        let mut gear = gear::read(event.stack, kind);
        if !(gear.hot || gear.turbo || gear.detached) {
            return;
        }
        let now = now();
        if kind.line == Line::PatchCable
            && gear.turbo
            && event.selected
            && (now - gear.turbo_at) % patch_cable::WHIRL_TICKS == 1
            && let Some(player) = host.players().acting_player()
        {
            happened(player, Line::PatchCable, What::Whirl);
        }
        let burst = kind.line.burst().map_or(0, |b| b.ticks);
        let cooled = gear.hot && gear.heat_now(now) <= gear::COOL_ENOUGH;
        let turbo_over = gear.turbo && !(0..burst).contains(&(now - gear.turbo_at));
        let blades_back = gear.detached && !(0..gear::DETACH_TICKS).contains(&(now - gear.detach_at));
        if !(cooled || turbo_over || blades_back) {
            return;
        }
        gear.hot &= !cooled;
        gear.turbo &= !turbo_over;
        gear.detached &= !blades_back;
        // This hook counts worn slots from 100 and the off hand as -106; the inventory's own numbers go on from 35.
        let slot = match event.slot {
            100..=103 => FEET + (event.slot - 100) as u32,
            -106 => OFF_HAND,
            slot => slot as u32,
        };
        let Some(player) = host.players().acting_player() else {
            return;
        };
        let mut stack = event.stack.clone();
        gear::write(&mut stack, gear, kind);
        let _ = player.update_inventory_slot(host, slot, stack);
        let in_use = event.selected || slot >= FEET;
        if cooled && in_use {
            say(host, player, "cooled", vec![], "green");
        }
        if turbo_over && in_use {
            sound(host, player, "minecraft:block.beacon.deactivate", 0.4, 2.0);
        }
    }

    fn tooltip(&self, host: &dyn ClientHost, event: &mut TooltipEvent<'_>) {
        if let Some(held) = Held::of(event.stack.clone()) {
            for (text, argb) in describe(host, &held) {
                event.lines.push((text, util::tooltip_color(argb)));
            }
        }
    }

    /// Its charge, as a second bar just above the one the game draws for wear.
    fn item_decorations(&self, _host: &dyn ClientHost, event: &mut ItemDecorationsEvent<'_>) {
        let Some(kind) = kind_in(event.stack) else {
            return;
        };
        let gear = gear::read(event.stack, kind);
        let capacity = gear.capacity(kind);
        if capacity > 0 && gear.charge < capacity {
            let width = (13.0 * gear.charge as f32 / capacity as f32).ceil();
            event.draw.fill([event.x + 2.0, event.y + 11.0, 13.0, 2.0], 0xFF000000);
            event.draw.fill([event.x + 2.0, event.y + 11.0, width, 1.0], if gear.hot { 0xFFFF5540 } else { 0xFF40C8FF });
        }
    }

    /// Folding, charging and heating don't lower the hand: it's the same thing in it.
    fn should_cause_reequip_animation(&self, _host: &dyn ClientHost, event: &mut ShouldCauseReequipAnimationEvent<'_>) {
        if !event.slot_changed && event.old.is_some_and(|old| old.item() == event.stack.item()) {
            event.reequip = false;
        }
    }

    /// Nor do they start the block being dug over.
    fn should_cause_block_break_reset(&self, _host: &dyn ClientHost, event: &mut ShouldCauseBlockBreakResetEvent<'_>) {
        if event.held.is_some_and(|held| held.item() == event.stack.item()) {
            event.reset = false;
        }
    }
}

// --- the client ------------------------------------------------------------------------------------------

/// Actions waiting for the next client tick (screens can't send).
static PENDING: Mutex<Vec<Action>> = Mutex::new(Vec::new());

pub fn queue(line: Line, action: i32, value: i32) {
    queue_named(line, action, value, String::new());
}

pub fn queue_named(line: Line, action: i32, value: i32, name: String) {
    let line = Line::ALL.iter().position(|l| *l == line).unwrap_or(0) as i32;
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push(Action { line, action, value, name });
}

/// A left click at nothing: a Patch Cable strikes all the same.
pub fn swung(host: &dyn ClientHost) {
    if host.local_player().and_then(|me| held(host, me)).is_some_and(|h| h.kind.line == Line::PatchCable) {
        queue(Line::PatchCable, LASH, 0);
    }
}

/// How long the crosshair has asked for another shape, and when a fold was last asked for.
static WANTS: Mutex<(u32, i64)> = Mutex::new((0, 0));

/// Whether a line has something on the key that asks for `action`.
fn answers(line: Line, action: i32) -> bool {
    match action {
        FOLD => folds(line),
        BURST => line.burst().is_some(),
        _ => matches!(line, Line::Switchblade | Line::SafeBoots),
    }
}

pub fn client_tick(host: &mut dyn ClientHost) {
    // A key goes to what's in the hand, or else to what's worn, if it has something on that key.
    let lines = host.local_player().map_or(vec![], |me| {
        let worn = carried(&*host, me, Line::SafeBoots);
        held(&*host, me).into_iter().chain(worn).map(|h| h.kind.line).collect::<Vec<_>>()
    });
    for (id, action) in [(KEY_FOLD, FOLD), (KEY_TURBO, BURST), (KEY_DETACH, SECOND)] {
        if host.consume_click(MOD, id)
            && let Some(line) = lines.iter().find(|line| answers(**line, action))
        {
            queue(*line, action, 0);
        }
    }
    if let Some((line, form)) = wanted_shape(&*host) {
        queue(line, FOLD, i32::from(form) + 1);
    }
    let actions = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
    // The Gear Panel's come while its screen is open, so this can't ask `playing`.
    if actions.is_empty() || host.local_player().is_none() {
        return;
    }
    if let Some(token) = TO_SERVER.get() {
        for a in actions {
            let _ = token.send(host, &a);
        }
    }
}

/// The shape powered gear should take for what its player is looking at, when it isn't in it.
fn wanted_shape(host: &dyn ClientHost) -> Option<(Line, u8)> {
    let me = host.local_player()?;
    let held = held(host, me).filter(|h| folds(h.kind.line))?;
    let now = host.clock()?.game_time;
    let g = &held.gear;
    if held.kind.v < 2 || g.manual || !held.powered() || g.folding(now) || g.detached {
        return None;
    }
    let attacking = matches!(host.mapping("key.attack"), Ok(Some(key)) if key.down);
    let target = host.crosshair_target()?;
    let want = match held.kind.line {
        Line::Switchblade => switchblade::wanted(host, me, &target, attacking),
        Line::Microkernel => microkernel::wanted(host, &held, &target, attacking),
        _ => None,
    };
    let mut wants = WANTS.lock().unwrap_or_else(|e| e.into_inner());
    match want {
        Some(form) if form != g.form => {
            wants.0 += 1;
            // Two ticks of looking at it, and time for the server to answer the last one.
            if wants.0 >= 2 && !(0..10).contains(&(now - wants.1)) {
                *wants = (0, now);
                return Some((held.kind.line, form));
            }
            None
        }
        _ => {
            wants.0 = 0;
            None
        }
    }
}

/// Whether `e` is a hostile mob. (A client can't ask a mob whether it's alive: `living` is the local player's alone
/// there.)
pub fn hostile(host: &dyn ClientHost, e: EntityRef) -> bool {
    e.kind(host).is_some_and(|k| host.entity_type_is_enemy(&k.id(host)))
}

// --- /jg gear --------------------------------------------------------------------------------------------

pub fn usages() -> Vec<mod_api::Command> {
    ["jg gear info", "jg gear set <key:word> <value:integer>", "jg gear fit <key:word>", "jg gear part <kit:word>",
     "jg gear practise <kit:word> <key:word> <value:integer>"]
        .map(|usage| mod_api::Command::op(usage, 2))
        .to_vec()
}

/// `jg gear ...`: reads or sets what the held gear remembers, or the boots with nothing in hand.
pub fn run(
    host: &mut dyn ServerHost,
    literals: &[&str],
    kit: Option<&str>,
    key: Option<&str>,
    value: Option<i32>,
    player: Option<PlayerRef>,
) -> Option<Text> {
    let ["jg", "gear", what] = literals else {
        return None;
    };
    let hold = Some(Text::literal("Hold a piece of gear, or wear one."));
    let Some(player) = player else {
        return hold;
    };
    let Some(line) = held(&*host, player).or_else(|| carried(&*host, player, Line::SafeBoots)).or_else(|| carried(&*host, player, Line::NumPad)).map(|h| h.kind.line) else {
        return hold;
    };
    let mut problem = None;
    let (value, now) = (value.unwrap_or(0), now());
    if *what != "info" {
        change(host, player, line, |g, k| {
            match (*what, key.unwrap_or("")) {
                ("set", "charge") => g.charge = value.clamp(0, g.capacity(k)),
                ("set", "heat") => {
                    (g.heat, g.heat_at) = (value.clamp(0, 100) as f32, now);
                    g.hot = value >= 100;
                }
                ("set", "overclock") => g.overclock = value.clamp(0, i32::from(k.version().max_overclock)) as u8,
                ("set", "mode") => g.mode = value.clamp(0, 2) as u8,
                ("set", "loot") => g.loot = value.clamp(0, 2) as u8,
                ("set", "manual") => g.manual = value != 0,
                ("set", "ready") => {
                    (g.turbo_at, g.detach_at) = (-10_000, -10_000);
                    g.caps.iter_mut().flatten().for_each(|cap| cap.ready = [0; 2]);
                }
                ("fit", id) => match gear::patch_by_id(id).filter(|p| line.patches().contains(p)) {
                    Some(patch) => g.fit(patch),
                    None => problem = Some(format!("No patch called {id} for this.")),
                },
                ("part", _) => {
                    let name = kit.unwrap_or("");
                    let kind = crate::content::part(&format!("{MOD}:{name}")).map(|p| p.kind);
                    match gear::PART_KINDS.iter().position(|k| Some(*k) == kind) {
                        Some(slot) => g.parts[slot] = name.to_owned(),
                        None => problem = Some(format!("{name} doesn't fit.")),
                    }
                }
                ("practise", name) if line == Line::NumPad => {
                    let named = |cap: &&mut gear::Cap| cap.id == format!("keycap_{name}");
                    match g.caps.iter_mut().flatten().find(named) {
                        Some(cap) => cap.uses += value,
                        None => problem = Some(format!("No {name} keycap in it.")),
                    }
                }
                ("practise", name) => {
                    g.practise(&format!("{}:minecraft:{name}", kit.unwrap_or("block")), value);
                }
                (_, key) => problem = Some(format!("Nothing called {key}.")),
            }
            true
        });
    }
    let held = carried(&*host, player, line)?;
    let (g, k) = (&held.gear, held.kind);
    let shape = match line {
        Line::Switchblade => if g.open() { "open" } else { "closed" },
        Line::Microkernel => gear::HEADS[usize::from(g.form.min(5))],
        _ => "-",
    };
    Some(Text::literal(problem.unwrap_or_else(|| {
        format!(
            "v{} {shape} | wear {}/{} | {}/{} FE | heat {:.0}{} cooling {:.1}/s | overclock {} (counts {}) | damage {} speed {:.2} | \
             mode {} loot {} manual {} | parts {:?} | patches {} | turbo {} detached {} | counts {:?} | habits {:?} | caps {:?}",
            g.version_text(k),
            held.stack.damage(),
            k.version().durability,
            g.charge,
            g.capacity(k),
            g.heat_now(now),
            if g.hot { " HOT" } else { "" },
            g.cooling(),
            g.overclock,
            g.step(k),
            g.damage(k),
            g.attack_speed(k),
            g.mode,
            g.loot,
            g.manual,
            g.parts,
            line.patches().filter(|&i| g.has(i)).map(|i| gear::PATCHES[i].id).collect::<Vec<_>>().join(" "),
            g.turbo,
            g.detached,
            g.counts,
            g.habits(),
            g.caps.iter().flatten().map(|cap| (&cap.id[7..], cap.uses, cap.ready.map(|at| (at - now).max(0)))).collect::<Vec<_>>(),
        )
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_named_by_the_language_or_their_letter() {
        assert_eq!(key_name("key.keyboard.r", "key.keyboard.r"), "R");
        assert_eq!(key_name("key.keyboard.space", "Space"), "Space");
        assert_eq!(key_name("key.keyboard.unknown", "Not Bound"), "Not Bound");
    }
}
