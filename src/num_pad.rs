//! What only the Num Pad line does (docs/GEAR.md): nine keycaps, each with an ability, fired from the number pad's
//! keys wherever the pad is carried.
//!
//! A press is kept until its player's next tick ([`server_tick`]), where it can move them safely. A keycap
//! remembers how often it was used, in a pad and out of one, and gets better at [`LEVELS`].

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

use mod_api::{
    ActiveEffect, ClientHost, ClipBlock, ClipFluid, Component, Compound, EffectKey,
    EntityJoinLevelEvent, EntityRef, Flow, GuiLayerPostEvent, Host, InteractionResult, ItemKey, ItemPart, ItemStack,
    LevelRef, LivingChangeTargetEvent, LivingDeathEvent, LivingIncomingDamageEvent, PlayerRef, Registrar, ServerHost,
    Tag, Text, TooltipEvent,
};

use crate::gear::{self, CAPS, Cap, Gear, Kind, Line};
use crate::gear_item::{self, Held, Puff, What, carried, change, happened, now, num, particles, say, sound, tr};
use crate::util::{self, MOD, crt};

const LINE: Line = Line::NumPad;

/// What a keycap out of a pad remembers: how often it was used.
pub const USES: &str = "juicetersgrid:keycap";

/// A kind of keycap: its item's path, its wait at level 1 in ticks, the FE it takes, and how many uses make
/// one step of [`LEVELS`].
#[derive(Debug)]
pub struct Key {
    pub id: &'static str,
    cooldown: i64,
    cost: i32,
    step: i32,
}

const fn key_of(id: &'static str, cooldown: i64, cost: i32, step: i32) -> Key {
    Key { id, cooldown, cost, step }
}

pub const KEYS: [Key; 9] = [
    key_of("keycap_shift", 120, 100, 20),
    key_of("keycap_esc", 1_200, 400, 4),
    key_of("keycap_home", 6_000, 1_000, 2),
    key_of("keycap_caps_lock", 200, 150, 10),
    key_of("keycap_page_up", 200, 200, 8),
    key_of("keycap_pause", 600, 400, 6),
    key_of("keycap_ctrl_z", 900, 500, 4),
    key_of("keycap_alt_tab", 240, 150, 12),
    key_of("keycap_print_screen", 800, 300, 5),
];
const UNDO: &str = "keycap_ctrl_z";

/// Steps to each level.
const LEVELS: [i32; 5] = [0, 1, 3, 6, 10];
pub const TOP_LEVEL: i32 = LEVELS.len() as i32;

// What the Gear Panel asks for.
pub const PRESS: i32 = 11;
pub const PICK: i32 = 12;
pub const COMBO: i32 = 13;
pub const FIT: i32 = 14;
pub const TAKE: i32 = 15;

/// No keycap is ever ready again faster than this.
const LEAST_WAIT: i64 = 10;
const SHIELD_TICKS: i64 = 20;
const ROLLOVER_TICKS: i64 = 40;
/// How far back Ctrl+Z goes, and how often it's written down where a player is.
const UNDO_TICKS: i64 = 100;
const UNDO_EVERY: i64 = 5;
/// Heat and charge of a press beyond its own cost, in blocks mined.
const WORK: usize = 2;

static ITEMS: OnceLock<Vec<ItemKey>> = OnceLock::new();
static EFFECTS: OnceLock<[EffectKey; 2]> = OnceLock::new();

pub fn register(registrar: &mut dyn Registrar) {
    let items: Vec<ItemKey> = KEYS.iter().map(|key| registrar.item_key(&format!("{MOD}:{}", key.id))).collect();
    for item in &items {
        registrar.item_part(*item, KeycapPart);
    }
    let _ = ITEMS.set(items);
    let _ = EFFECTS.set(["slowness", "weakness"].map(|name| registrar.effect_key(&format!("minecraft:{name}"))));
    for i in 0..CAPS {
        gear_item::bind(registrar, &key_id(i), &format!("key.keyboard.keypad.{}", digit(i)));
    }
}

/// The number pad's key for a slot: 1 to 9, then 0.
pub fn digit(slot: usize) -> usize {
    (slot + 1) % 10
}

fn key_id(slot: usize) -> String {
    format!("keycap_{}", digit(slot))
}

pub fn key(id: &str) -> Option<&'static Key> {
    KEYS.iter().find(|key| key.id == id)
}

/// The item of a kind of keycap, and the kind a stack is.
pub fn item(key: &Key) -> Option<ItemKey> {
    ITEMS.get()?.get(KEYS.iter().position(|k| k.id == key.id)?).copied()
}

pub fn keycap_in(stack: &ItemStack) -> Option<&'static Key> {
    KEYS.get(ITEMS.get()?.iter().position(|item| *item == stack.item())?)
}

/// A keycap's name without the word, as its key says it.
pub fn name(key: &Key) -> Text {
    tr(&format!("cap.{}", key.id), vec![])
}

impl Key {
    pub fn level(&self, uses: i32) -> i32 {
        LEVELS.iter().filter(|n| uses >= **n * self.step).count() as i32
    }

    /// Uses still missing for the next level.
    pub fn next(&self, uses: i32) -> Option<i32> {
        LEVELS.get(self.level(uses) as usize).map(|n| n * self.step - uses)
    }
}

// --- what the pad alone decides --------------------------------------------------------------------------

impl Gear {
    /// Keycaps its version holds, and how many of those work now: without power, as many as version 1's.
    pub fn cap_room(k: Kind) -> usize {
        [3, 6, CAPS][usize::from(k.v.clamp(1, 3)) - 1]
    }

    pub fn caps_live(&self, k: Kind) -> usize {
        if self.powered(k.v) { Gear::cap_room(k) } else { 3 }
    }

    /// How long a keycap waits after a use.
    pub fn cap_cooldown(&self, k: Kind, key: &Key, uses: i32) -> i64 {
        // Level 5 waits 60% as long as level 1.
        let mut ticks = key.cooldown as f64 * (1.0 - 0.1 * f64::from(key.level(uses) - 1));
        if self.powered(k.v) {
            ticks *= 1.0 - gear::OVERCLOCK_COOLDOWN * f64::from(self.step(k));
            ticks *= 1.0 - f64::from(self.cpu_bonus());
            if self.forked(k.v, gear::SHORTCUT) {
                ticks *= 0.7;
            }
            if self.hot {
                ticks *= 2.0;
            }
        }
        (ticks.round() as i64).max(LEAST_WAIT)
    }

    /// Ticks until the keycap in a slot can be used, 0 for now.
    pub fn cap_wait(&self, slot: usize, now: i64) -> i64 {
        self.caps[slot].as_ref().map_or(0, |cap| (cap.ready[self.next_charge(cap)] - now).max(0))
    }

    /// With Key Repeat a keycap has two charges; the one that's ready first goes first.
    fn next_charge(&self, cap: &Cap) -> usize {
        usize::from(self.has(gear::KEY_REPEAT) && cap.ready[1] < cap.ready[0])
    }

    /// A keycap did something: starts its wait and counts the use. Answers its new level, if it reached one.
    fn cap_used(&mut self, k: Kind, slot: usize, now: i64) -> Option<i32> {
        let cap = self.caps[slot].clone()?;
        let key = key(&cap.id)?;
        let wait = self.cap_cooldown(k, key, cap.uses);
        let i = self.next_charge(&cap);
        // The second charge only starts to come back when the first one has.
        let after = if self.has(gear::KEY_REPEAT) { cap.ready[1 - i].max(now) } else { now };
        let more = if self.has(gear::DOUBLE_SHOT) { 2 } else { 1 };
        let new = self.caps[slot].as_mut()?;
        new.ready[i] = after + wait;
        new.uses = cap.uses.saturating_add(more);
        let level = key.level(new.uses);
        (level > key.level(cap.uses)).then_some(level)
    }

    /// The slot after `from` that has a keycap in it.
    fn cap_after(&self, k: Kind, from: usize) -> Option<usize> {
        let room = Gear::cap_room(k);
        (1..=room).map(|i| (from + i) % room).find(|i| self.caps[*i].is_some())
    }
}

// --- pressing a key --------------------------------------------------------------------------------------

static PRESSES: Mutex<Vec<(u128, usize)>> = Mutex::new(Vec::new());

/// Where a player was, for Ctrl+Z.
#[derive(Clone, Debug)]
struct Then {
    at: i64,
    dimension: String,
    pos: [f64; 3],
    rotation: [f32; 2],
    health: f32,
}

static HISTORY: Mutex<Option<HashMap<u128, VecDeque<Then>>>> = Mutex::new(None);
/// Players nothing can hit, and until when (Anti-Ghosting), by entity.
static SHIELDS: Mutex<Vec<(u32, i64)>> = Mutex::new(Vec::new());
static DECOYS: Mutex<Vec<Decoy>> = Mutex::new(Vec::new());
/// Mobs that can't take their eyes off a decoy: the mob, the decoy, until when.
static LURED: Mutex<Vec<(u32, u32, i64)>> = Mutex::new(Vec::new());

fn lock<T>(of: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn forget_all() {
    lock(&PRESSES).clear();
    *lock(&HISTORY) = None;
    lock(&SHIELDS).clear();
    lock(&DECOYS).clear();
    lock(&LURED).clear();
}

/// What the Gear Panel and the number pad's keys ask for.
pub fn act(host: &mut dyn ServerHost, player: PlayerRef, action: i32, value: i32, name: &str) {
    let slot = usize::try_from(value).ok().filter(|i| *i < CAPS);
    match (action, slot) {
        (PRESS, Some(slot)) => lock(&PRESSES).push((player.uuid(), slot)),
        (PICK, Some(slot)) => {
            change(host, player, LINE, |g, k| {
                let there = slot < Gear::cap_room(k) && g.caps[slot].is_some();
                if there {
                    g.picked = slot as u8;
                }
                there
            });
        }
        (COMBO, Some(slot)) => {
            change(host, player, LINE, |g, k| {
                let may = g.forked(k.v, gear::KEY_COMBO) && g.caps[slot].is_some();
                if may {
                    let it = slot as u8 + 1;
                    g.combo = if g.combo == it { 0 } else { it };
                }
                may
            });
        }
        (FIT, _) => fit(host, player, name),
        (TAKE, Some(slot)) => take(host, player, slot),
        _ => {}
    }
}

/// Puts a keycap the player carries into the pad's first free slot.
fn fit(host: &mut dyn ServerHost, player: PlayerRef, name: &str) {
    let Some(key) = key(name) else {
        return;
    };
    let Some(held) = carried(&*host, player, LINE) else {
        return;
    };
    let room = Gear::cap_room(held.kind);
    if held.gear.caps.iter().flatten().any(|cap| cap.id == key.id) {
        return say(host, player, "cap.twice", vec![], "yellow");
    }
    let Some(free) = held.gear.caps[..room].iter().position(Option::is_none) else {
        return say(host, player, "cap.full", vec![], "yellow");
    };
    // The one that has been used most.
    let slots = player.inventory_slots(&*host).unwrap_or_default();
    let of_kind = slots.into_iter().filter(|(_, s)| keycap_in(s).is_some_and(|k| k.id == key.id));
    let Some((slot, stack)) = of_kind.max_by_key(|(_, s)| s.get(&Uses).unwrap_or(0)) else {
        return;
    };
    let uses = stack.get(&Uses).unwrap_or(0).max(0);
    if player.set_inventory_slot(host, slot, stack.shrink(1)).is_err() {
        return;
    }
    let fitted = change(host, player, LINE, |g, k| {
        // New in the pad, it has to wait once: swapping keycaps is no way round that.
        let ready = [now() + g.cap_cooldown(k, key, uses).min(100); 2];
        g.caps[free] = Some(Cap { id: key.id.to_owned(), uses, ready });
        if g.caps[usize::from(g.picked)].is_none() {
            g.picked = free as u8;
        }
        true
    });
    if fitted {
        sound(host, player, "minecraft:block.stone_button.click_on", 0.5, 1.4);
    }
}

/// Takes a keycap out of the pad and gives it back, with what it has learned.
fn take(host: &mut dyn ServerHost, player: PlayerRef, slot: usize) {
    let mut out = None;
    change(host, player, LINE, |g, k| {
        out = g.caps[slot].take();
        if usize::from(g.combo) == slot + 1 {
            g.combo = 0;
        }
        if usize::from(g.picked) == slot {
            g.picked = g.cap_after(k, slot).unwrap_or(0) as u8;
        }
        out.is_some()
    });
    let Some(cap) = out else {
        return;
    };
    if let Some(item) = key(&cap.id).and_then(item) {
        let mut stack = ItemStack::of(item);
        if cap.uses > 0 {
            let _ = stack.set(&Uses, cap.uses);
        }
        let _ = player.give_stack(host, stack);
        sound(host, player, "minecraft:block.stone_button.click_off", 0.5, 1.2);
    }
}

/// A right click with the pad in hand: the picked keycap. Crouching, picks the next one.
pub fn used(host: &mut dyn ServerHost, player: PlayerRef, held: &Held) -> Option<InteractionResult> {
    let picked = usize::from(held.gear.picked);
    if player.entity().is_shift_key_down(&*host) != Some(true) {
        lock(&PRESSES).push((player.uuid(), picked));
    } else if let Some(next) = held.gear.cap_after(held.kind, picked) {
        change(host, player, LINE, |g, _| {
            g.picked = next as u8;
            true
        });
        if let Some(key) = held.gear.caps[next].as_ref().and_then(|cap| key(&cap.id)) {
            say(host, player, "cap.picked", vec![name(key)], "aqua");
        }
        sound(host, player, "minecraft:block.stone_button.click_on", 0.3, 1.8);
    } else {
        say(host, player, "cap.none", vec![], "yellow");
    }
    Some(InteractionResult::Consume)
}

/// A player's tick is over on the server: the keys they pressed, and where they are now.
pub fn server_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let mine: Vec<usize> = {
        let mut all = lock(&PRESSES);
        let mine = all.iter().filter(|(who, _)| *who == player.uuid()).map(|(_, slot)| *slot).collect();
        all.retain(|(who, _)| *who != player.uuid());
        mine
    };
    for slot in mine {
        press(host, player, slot);
    }
    if now() % UNDO_EVERY == 0 {
        remember(&*host, player);
    }
}

fn press(host: &mut dyn ServerHost, player: PlayerRef, slot: usize) {
    let alive = host.living(player.entity()).and_then(|l| l.alive(&*host)) == Some(true);
    let Some(held) = carried(&*host, player, LINE) else {
        return;
    };
    if !alive || player.is_spectator(&*host) == Some(true) || slot >= Gear::cap_room(held.kind) {
        return;
    }
    if held.shut_down() {
        return say(host, player, "worn_out", vec![], "red");
    }
    let Some(key) = held.gear.caps[slot].as_ref().and_then(|cap| key(&cap.id)) else {
        return say(host, player, "cap.none", vec![], "yellow");
    };
    let powered = held.gear.powered(held.kind.v);
    if slot >= held.gear.caps_live(held.kind) || (powered && held.gear.charge < key.cost) {
        return say(host, player, "no_charge", vec![], "red");
    }
    let wait = held.gear.cap_wait(slot, now());
    if wait > 0 {
        return gear_item::say_wait(host, player, name(key), wait);
    }
    if let Err(why) = fire(host, player, &held, slot, key) {
        sound(host, player, "minecraft:block.stone_button.click_off", 0.4, 0.7);
        return say(host, player, why, vec![], "yellow");
    }
    // The other one of a combo, if it's ready. It keeps quiet when it isn't, or finds nothing to do.
    let Some(held) = carried(&*host, player, LINE).filter(|h| h.forked(gear::KEY_COMBO)) else {
        return;
    };
    let other = usize::from(held.gear.combo).wrapping_sub(1);
    if other != slot
        && other < held.gear.caps_live(held.kind)
        && held.gear.cap_wait(other, now()) == 0
        && let Some(key) = held.gear.caps[other].as_ref().and_then(|cap| self::key(&cap.id))
        && (!powered || held.gear.charge >= key.cost)
    {
        let _ = fire(host, player, &held, other, key);
    }
}

/// Uses a keycap and pays for it; an error says why nothing happened, and costs nothing.
fn fire(host: &mut dyn ServerHost, player: PlayerRef, held: &Held, slot: usize, key: &'static Key) -> Result<(), &'static str> {
    let uses = held.gear.caps[slot].as_ref().map_or(0, |cap| cap.uses);
    let level = key.level(uses);
    match key.id {
        "keycap_shift" => blink(host, player, level)?,
        "keycap_esc" => surface(host, player)?,
        "keycap_home" => {
            let spot = crate::safe_boots::home(&*host, player).ok_or("cap.nowhere")?;
            go(host, player, Some(&spot.dimension), spot.pos, Some([spot.yaw, 0.0]));
        }
        "keycap_caps_lock" => shout(host, player, level)?,
        "keycap_page_up" => {
            let down = player.entity().is_shift_key_down(&*host) == Some(true);
            floor(host, player, level, down)?;
        }
        "keycap_pause" => pause(host, player, level)?,
        UNDO => undo(host, player)?,
        "keycap_alt_tab" => swap(host, player, level)?,
        _ => decoy(host, player, level)?,
    }
    let mut reached = None;
    change(host, player, LINE, |g, k| {
        if g.powered(k.v) {
            g.charge = (g.charge - key.cost).max(0);
        }
        reached = g.cap_used(k, slot, now());
        true
    });
    gear_item::wear(host, player, LINE, 1);
    for _ in 0..if held.powered() { WORK } else { 0 } {
        happened(player, LINE, What::Used { wear: 0 });
    }
    if held.powered() && held.gear.has(gear::ANTI_GHOSTING) {
        let mut all = lock(&SHIELDS);
        all.retain(|(_, until)| *until > now());
        all.push((player.entity().id(), now() + SHIELD_TICKS));
    }
    if let Some(level) = reached {
        say(host, player, "cap.level", vec![name(key), num(level)], "aqua");
        sound(host, player, "minecraft:block.note_block.chime", 0.7, 1.4);
    }
    Ok(())
}

// --- what the keycaps do ---------------------------------------------------------------------------------

type P = [f64; 3];

fn along(a: P, way: P, d: f64) -> P {
    [0, 1, 2].map(|i| a[i] + way[i] * d)
}

fn distance(a: P, b: P) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

/// Whether a player has room to stand at `feet`, and not in lava.
fn fits(host: &dyn ServerHost, level: LevelRef, [x, y, z]: P) -> bool {
    let lava = |y: f64| {
        let at = [x, y, z].map(|n| n.floor() as i32);
        level.block(host, at).is_some_and(|block| block.id(host) == "minecraft:lava")
    };
    level.has_collisions(host, [x - 0.3, y + 0.001, z - 0.3, x + 0.3, y + 1.8, z + 0.3]) == Some(false)
        && !lava(y - 0.2)
        && !lava(y + 0.5)
}

/// Brings a player somewhere, with the sparks and sounds of it at both ends.
fn go(host: &mut dyn ServerHost, player: PlayerRef, dimension: Option<&str>, to: P, rotation: Option<[f32; 2]>) {
    let body = player.entity();
    gear_item::puff(host, player, Puff::Portal, 24);
    if body.is_passenger(&*host) == Some(true) {
        body.stop_riding(host);
    }
    match dimension {
        Some(dimension) => body.teleport_to_level(host, dimension, to, rotation),
        None => body.teleport_to(host, to, rotation),
    };
    body.reset_fall_distance(host);
    sound(host, player, "minecraft:entity.enderman.teleport", 0.5, 1.5);
    gear_item::puff(host, player, Puff::Portal, 24);
}

/// Where a player stands, and where they look from and to.
fn view(host: &dyn ServerHost, player: PlayerRef) -> Option<(LevelRef, P, P, P)> {
    let body = player.entity();
    Some((player.level(host)?, body.position(host)?, body.eye_position(host)?, body.view_vector(host)?))
}

/// How far `way` is open from `eye`, up to `range`.
fn open(host: &dyn ServerHost, level: LevelRef, eye: P, way: P, range: f64) -> f64 {
    match level.clip(host, eye, along(eye, way, range), ClipBlock::Collider, ClipFluid::None) {
        Some(hit) if !hit.miss => distance(eye, hit.location),
        Some(_) => range,
        None => 0.0,
    }
}

/// Shift: as far ahead as the view is open, onto whatever is there to stand on.
fn blink(host: &mut dyn ServerHost, player: PlayerRef, strength: i32) -> Result<(), &'static str> {
    let (level, feet, eye, look) = view(&*host, player).ok_or("cap.nowhere")?;
    let tall = eye[1] - feet[1];
    let mut d = open(&*host, level, eye, look, f64::from(6 + 2 * strength));
    while d >= 1.5 {
        let [x, y, z] = along(eye, look, d);
        for up in 0..=7 {
            let at = [x, y - tall + f64::from(up) * 0.25, z];
            if fits(&*host, level, at) {
                go(host, player, None, at, None);
                return Ok(());
            }
        }
        d -= 0.25;
    }
    Err("cap.no_room")
}

/// Esc: to the top of the column the player is in, past any trees.
fn surface(host: &mut dyn ServerHost, player: PlayerRef) -> Result<(), &'static str> {
    let (level, feet, ..) = view(&*host, player).ok_or("cap.nowhere")?;
    let kind = level.dimension_type(&*host).ok_or("cap.nowhere")?;
    if kind.has_ceiling {
        return Err("cap.no_surface");
    }
    let [x, z] = [feet[0].floor() + 0.5, feet[2].floor() + 0.5];
    let mut top = f64::from(kind.min_y + kind.height);
    let head = feet[1] + 1.9;
    while top > head {
        // The game answers no ray through hundreds of blocks: a few at a time.
        let next = (top - 32.0).max(head);
        let hit = level.clip(&*host, [x, top, z], [x, next, z], ClipBlock::Collider, ClipFluid::None);
        let Some(hit) = hit.filter(|hit| !hit.miss) else {
            top = next;
            continue;
        };
        let block = level.block(&*host, hit.block).ok_or("cap.nowhere")?;
        let tagged = |tag: &str| host.block_in_tag(block, tag) == Some(true);
        if tagged("minecraft:leaves") || tagged("minecraft:logs") {
            top = f64::from(hit.block[1]) - 0.001;
            continue;
        }
        // Out of the water, not to the bottom of it.
        let mut y = hit.location[1];
        let mut above = [hit.block[0], y.floor() as i32, hit.block[2]];
        while let Some(deep) = level.fluid_height(&*host, above).filter(|deep| *deep > 0.0) {
            y = f64::from(above[1]) + f64::from(deep);
            above[1] += 1;
        }
        if !fits(&*host, level, [x, y, z]) {
            return Err("cap.no_room");
        }
        go(host, player, None, [x, y, z], None);
        return Ok(());
    }
    Err("cap.at_surface")
}

/// Page Up: the next floor above, or crouching the next one below.
fn floor(host: &mut dyn ServerHost, player: PlayerRef, strength: i32, down: bool) -> Result<(), &'static str> {
    let (level, feet, ..) = view(&*host, player).ok_or("cap.nowhere")?;
    let range = 8 + 4 * strength;
    let start = feet[1].floor() as i32;
    for i in 2..=range {
        let y = start + if down { -i } else { i };
        let at = [feet[0], f64::from(y), feet[2]];
        let under = [at[0] - 0.3, at[1] - 0.55, at[2] - 0.3, at[0] + 0.3, at[1] - 0.01, at[2] + 0.3];
        if fits(&*host, level, at) && level.has_collisions(&*host, under) == Some(true) {
            go(host, player, None, at, None);
            return Ok(());
        }
    }
    Err(if down { "cap.no_floor.down" } else { "cap.no_floor.up" })
}

/// Too big to be pushed round by a keyboard.
fn boss(kind: &str) -> bool {
    matches!(kind, "minecraft:ender_dragon" | "minecraft:wither")
}

/// The mobs a keycap can do something to within `range` of `at`.
fn near(host: &dyn ServerHost, player: PlayerRef, level: LevelRef, at: P, range: f64) -> Vec<(EntityRef, P)> {
    let found = level.entities_in(host, at.map(|n| n - range), at.map(|n| n + range)).unwrap_or_default();
    let mut near = Vec::new();
    for e in found {
        if let Some(pos) = e.position(host)
            && distance(pos, at) <= range
            && gear_item::fair_game(host, player, e).is_some_and(|kind| !boss(&kind) && kind != "minecraft:mannequin")
        {
            near.push((e, pos));
        }
    }
    near
}

/// Caps Lock: everything round the player flies back.
fn shout(host: &mut dyn ServerHost, player: PlayerRef, strength: i32) -> Result<(), &'static str> {
    let (level, feet, ..) = view(&*host, player).ok_or("cap.nowhere")?;
    let mobs = near(&*host, player, level, feet, f64::from(6 + strength));
    if mobs.is_empty() {
        return Err("cap.nobody");
    }
    for (e, at) in mobs {
        let [x, z] = [at[0] - feet[0], at[2] - feet[2]];
        let flat = x.hypot(z).max(0.1);
        let steady = host.living(e).and_then(|l| l.attribute_value(&*host, "minecraft:knockback_resistance")).unwrap_or(0.0);
        let hard = (1.1 + 0.15 * f64::from(strength)) * (1.0 - steady).max(0.0);
        e.set_velocity(host, [x / flat * hard, 0.35 * hard, z / flat * hard]);
    }
    particles(host, level, Puff::Gust, [feet[0], feet[1] + 1.0, feet[2]], [0.5, 0.3, 0.5], 0.0, 4);
    sound(host, player, "minecraft:entity.ravager.roar", 0.8, 1.5);
    Ok(())
}

/// Pause: the mobs round the player stand still, and forget them.
fn pause(host: &mut dyn ServerHost, player: PlayerRef, strength: i32) -> Result<(), &'static str> {
    let (level, feet, ..) = view(&*host, player).ok_or("cap.nowhere")?;
    let mobs = near(&*host, player, level, feet, f64::from(6 + 2 * strength));
    if mobs.is_empty() {
        return Err("cap.nobody");
    }
    let ticks = 50 + 10 * strength;
    for (e, at) in mobs {
        if let (Some(living), Some([slow, weak])) = (host.living(e), EFFECTS.get()) {
            for (effect, how) in [(slow, 9), (weak, 4)] {
                let _ = living.add_effect(host, &ActiveEffect::new(*effect, ticks, how, false, false, false));
            }
        }
        e.set_velocity(host, [0.0; 3]);
        crate::patch_cable::blind(host, e, player, i64::from(ticks));
        particles(host, level, Puff::Snowflake, [at[0], at[1] + 1.0, at[2]], [0.3, 0.6, 0.3], 0.01, 10);
    }
    sound(host, player, "minecraft:block.amethyst_block.resonate", 1.0, 0.6);
    Ok(())
}

/// Writes down where a player with a Ctrl+Z keycap is.
fn remember(host: &dyn ServerHost, player: PlayerRef) {
    let has_it = |h: Held| h.gear.caps.iter().flatten().any(|cap| cap.id == UNDO);
    let body = player.entity();
    let living = host.living(body).filter(|l| l.alive(host) == Some(true));
    let mut all = lock(&HISTORY);
    let all = all.get_or_insert_default();
    if living.is_none() || !carried(host, player, LINE).is_some_and(has_it) {
        all.remove(&player.uuid());
        return;
    }
    let (Some(health), Some(pos), Some(rotation), Some(dimension)) =
        (living.and_then(|l| l.health(host)), body.position(host), body.rotation(host), player.dimension(host))
    else {
        return;
    };
    let mine = all.entry(player.uuid()).or_default();
    mine.push_back(Then { at: now(), dimension: dimension.to_string(), pos, rotation, health });
    while mine.len() as i64 > UNDO_TICKS / UNDO_EVERY + 1 {
        mine.pop_front();
    }
}

/// Ctrl+Z: back to where the player was, with the health they had if that was more.
fn undo(host: &mut dyn ServerHost, player: PlayerRef) -> Result<(), &'static str> {
    let then = {
        let mut all = lock(&HISTORY);
        let mine = all.get_or_insert_default().remove(&player.uuid()).unwrap_or_default();
        mine.front().filter(|then| now() - then.at >= 20).cloned().ok_or("cap.no_undo")?
    };
    go(host, player, Some(&then.dimension), then.pos, Some(then.rotation));
    if let Some(living) = host.living(player.entity())
        && living.health(&*host).is_some_and(|health| health < then.health)
    {
        living.set_health(host, then.health);
    }
    sound(host, player, "minecraft:block.beacon.deactivate", 0.5, 1.8);
    Ok(())
}

/// Alt+Tab: the player and the mob they look at change places.
fn swap(host: &mut dyn ServerHost, player: PlayerRef, strength: i32) -> Result<(), &'static str> {
    let (level, feet, eye, look) = view(&*host, player).ok_or("cap.nowhere")?;
    let range = open(&*host, level, eye, look, f64::from(14 + 4 * strength));
    let hits = level
        .ray_trace_entities(&*host, eye, along(eye, look, range), 0.3, Some(player.entity()))
        .unwrap_or_default();
    let mut best: Option<(f64, EntityRef)> = None;
    for hit in hits {
        let e = hit.entity;
        let kind = e.kind(&*host).map(|kind| kind.id(&*host)).unwrap_or_default();
        let alive = host.living(e).and_then(|l| l.alive(&*host)) == Some(true);
        // One's own pets and decoys too, but no players: they'd have no say in it.
        if alive && !boss(&kind) && kind != "minecraft:player" && best.is_none_or(|(d, _)| hit.distance < d) {
            best = Some((hit.distance, e));
        }
    }
    let (_, e) = best.ok_or("cap.no_target")?;
    let there = e.position(&*host).ok_or("cap.no_target")?;
    if !fits(&*host, level, there) {
        return Err("cap.no_room");
    }
    if e.is_passenger(&*host) == Some(true) {
        e.stop_riding(host);
    }
    go(host, player, None, there, None);
    e.teleport_to(host, feet, None);
    e.reset_fall_distance(host);
    Ok(())
}

// --- Print Screen ----------------------------------------------------------------------------------------

/// Marks a decoy, so that one the game saved with its world doesn't come back.
const DECOY_TAG: &str = "juicetersgrid.decoy";
const DECOY_HEALTH: f64 = 200.0;
const LURE_RANGE: f64 = 16.0;
const LURE_EVERY: i64 = 5;

struct Decoy {
    entity: EntityRef,
    owner: u128,
    level: LevelRef,
    until: i64,
}

/// Print Screen: a copy of the player that mobs go for in their place.
fn decoy(host: &mut dyn ServerHost, player: PlayerRef, strength: i32) -> Result<(), &'static str> {
    let (level, feet, ..) = view(&*host, player).ok_or("cap.nowhere")?;
    let dimension = player.dimension(&*host).ok_or("cap.nowhere")?.to_string();
    let named = player.name(&*host).ok_or("cap.nowhere")?;
    let yaw = player.entity().rotation(&*host).map_or(0.0, |r| r[0]);
    let compound = |pairs: Vec<(&str, Tag)>| {
        let mut c = Compound::new();
        for (key, value) in pairs {
            c.insert(key.into(), value);
        }
        c
    };
    let health = compound(vec![("id", Tag::String("minecraft:max_health".into())), ("base", Tag::Double(DECOY_HEALTH.to_bits()))]);
    let nbt = compound(vec![
        ("profile", Tag::Compound(compound(vec![("name", Tag::String(named.as_str().into()))]))),
        ("Tags", Tag::List(vec![Tag::String(DECOY_TAG.into())])),
        ("attributes", Tag::List(vec![Tag::Compound(health)])),
        ("Health", Tag::Float((DECOY_HEALTH as f32).to_bits())),
        ("Rotation", Tag::List(vec![Tag::Float(yaw.to_bits()), Tag::Float(0f32.to_bits())])),
        ("immovable", Tag::Byte(1)),
        ("hide_description", Tag::Byte(1)),
    ]);
    let entity = host
        .summon(&dimension, "minecraft:mannequin", feet, nbt)
        .and_then(|id| host.entity(id))
        .ok_or("cap.no_room")?;
    let until = now() + i64::from(140 + 20 * strength);
    lock(&DECOYS).push(Decoy { entity, owner: player.uuid(), level, until });
    particles(host, level, Puff::Cloud, [feet[0], feet[1] + 1.0, feet[2]], [0.3, 0.6, 0.3], 0.03, 16);
    sound(host, player, "minecraft:block.dispenser.dispense", 0.8, 1.8);
    Ok(())
}

/// The end of a level's tick: its decoys draw mobs, and go when their time is up.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let now = now();
    let mut gone = Vec::new();
    let mut draw = Vec::new();
    lock(&DECOYS).retain(|d| {
        let here = d.level == level;
        let stays = !here || now < d.until;
        if !stays {
            gone.push(d.entity);
        } else if here && now % LURE_EVERY == 0 {
            draw.push((d.entity, d.owner, d.until));
        }
        stays
    });
    for e in gone {
        if let Some(at) = e.position(&*host) {
            particles(host, level, Puff::Cloud, [at[0], at[1] + 1.0, at[2]], [0.3, 0.6, 0.3], 0.03, 16);
        }
        e.discard(host);
    }
    for (e, owner, until) in draw {
        lure(host, level, e, owner, until);
    }
}

fn lure(host: &mut dyn ServerHost, level: LevelRef, decoy: EntityRef, owner: u128, until: i64) {
    let (Some(at), Some(bait)) = (decoy.position(&*host), host.living(decoy)) else {
        lock(&DECOYS).retain(|d| d.entity != decoy);
        return;
    };
    let player = host.player(owner).map(|p| p.entity());
    let near = level.entities_in(&*host, at.map(|n| n - LURE_RANGE), at.map(|n| n + LURE_RANGE)).unwrap_or_default();
    for e in near {
        let Some(mob) = host.mob(e) else {
            continue;
        };
        let after = mob.target(&*host).map(|target| target.entity());
        let hunts = || e.kind(&*host).is_some_and(|kind| host.entity_type_is_enemy(&kind.id(&*host)));
        // The ones after its player, and the monsters that would be in a moment.
        if after == Some(decoy) || !(after.is_some() && after == player || after.is_none() && hunts()) {
            continue;
        }
        {
            let mut all = lock(&LURED);
            all.retain(|(mob, _, until)| *until > now() && *mob != e.id());
            all.push((e.id(), decoy.id(), until));
        }
        mob.set_target(host, Some(bait));
    }
}

/// A mob is about to pick a target: not another one than the decoy it's after.
pub fn change_target(event: &LivingChangeTargetEvent<'_>) -> Flow {
    let Some(target) = *event.new_target else {
        return Flow::Continue;
    };
    let mob = event.mob.entity().id();
    let decoy = lock(&LURED).iter().find(|(id, _, until)| *id == mob && *until > now()).map(|(_, decoy, _)| *decoy);
    let there = |id: u32| lock(&DECOYS).iter().any(|d| d.entity.id() == id);
    match decoy {
        Some(decoy) if decoy != target.entity().id() && there(decoy) => Flow::Cancel,
        _ => Flow::Continue,
    }
}

/// A decoy that was saved with its chunk is left out of the world again.
pub fn joined(host: &dyn ServerHost, event: &EntityJoinLevelEvent<'_>) -> Flow {
    let old = event.loaded_from_disk
        && event.kind == "minecraft:mannequin"
        && host.entity(event.entity).and_then(|e| e.tags(host)).is_some_and(|tags| tags.iter().any(|tag| tag == DECOY_TAG));
    if old { Flow::Cancel } else { Flow::Continue }
}

// --- what its patches do ---------------------------------------------------------------------------------

/// Anti-Ghosting: whether a player can't be hit right now.
pub fn shielded(event: &LivingIncomingDamageEvent<'_>) -> bool {
    event.kind == "minecraft:player"
        && !matches!(event.source.damage_type, "minecraft:generic_kill" | "minecraft:out_of_world")
        && lock(&SHIELDS).iter().any(|(id, until)| *id == event.entity as u32 && *until > now())
}

/// N-Key Rollover: a mob the player finished off takes two seconds off every wait.
pub fn killed(host: &mut dyn ServerHost, event: &LivingDeathEvent<'_>) {
    if event.source.causing == 0 {
        return;
    }
    let Some(player) = gear_item::player_with_entity(&*host, event.source.causing) else {
        return;
    };
    let has_it = |h: &Held| h.powered() && h.gear.has(gear::KEY_ROLLOVER);
    if !carried(&*host, player, LINE).is_some_and(|h| has_it(&h)) {
        return;
    }
    change(host, player, LINE, |g, _| {
        for cap in g.caps.iter_mut().flatten() {
            cap.ready = cap.ready.map(|at| at - ROLLOVER_TICKS);
        }
        true
    });
}

// --- on the client ---------------------------------------------------------------------------------------

/// The number pad's keys, wherever the pad is.
pub fn client_tick(host: &mut dyn ClientHost) {
    for slot in 0..CAPS {
        if host.consume_click(MOD, &key_id(slot))
            && host.local_player().is_some_and(|me| carried(&*host, me, LINE).is_some())
        {
            gear_item::queue(LINE, PRESS, slot as i32);
        }
    }
}

const CELL: f32 = 17.0;

/// Where a slot's key is on the number pad, in keys from the bottom left.
fn place(slot: usize, room: usize) -> [f32; 2] {
    let bottom = if room > 9 { 1 } else { 0 };
    if slot == 9 { [0.0, 0.0] } else { [(slot % 3) as f32, (slot / 3 + bottom) as f32] }
}

/// The pad in the corner of the view, while it's in hand or a keycap in it is waiting.
pub fn hud(host: &dyn ClientHost, event: &mut GuiLayerPostEvent<'_>) {
    if event.layer != "minecraft:crosshair" {
        return;
    }
    let Some(me) = host.local_player() else {
        return;
    };
    let Some(held) = carried(host, me, LINE) else {
        return;
    };
    let now = host.clock().map_or(0, |c| c.game_time);
    let (g, k) = (&held.gear, held.kind);
    let room = Gear::cap_room(k);
    let in_hand = gear_item::held(host, me).is_some_and(|h| h.kind.line == LINE);
    if !in_hand && (0..room).all(|slot| g.cap_wait(slot, now) == 0) {
        return;
    }
    let draw = &mut *event.draw;
    let [w, h] = draw.size();
    let live = if held.shut_down() { 0 } else { g.caps_live(k) };
    for slot in 0..room {
        let [col, row] = place(slot, room);
        let [x, y] = [w - 4.0 - (3.0 - col) * CELL, h - 4.0 - (row + 1.0) * CELL];
        let picked = in_hand && slot == usize::from(g.picked);
        draw.fill([x, y, CELL - 1.0, CELL - 1.0], if picked { 0xC02A6B3C } else { 0x90101410 });
        let Some((cap, key)) = g.caps[slot].as_ref().and_then(|cap| Some((cap, key(&cap.id)?))) else {
            util::crt_line(draw, &digit(slot).to_string(), [x + 6.0, y + 5.0], 0x80FFFFFF);
            continue;
        };
        if let Some(item) = item(key) {
            draw.item(item, [x + 1.0, y + 1.0], 14.0);
        }
        let wait = g.cap_wait(slot, now);
        if wait > 0 || slot >= live {
            draw.fill([x, y, CELL - 1.0, CELL - 1.0], 0x70101410);
            let share = if slot >= live { 1.0 } else { wait as f32 / g.cap_cooldown(k, key, cap.uses).max(1) as f32 };
            let tall = ((CELL - 1.0) * share.min(1.0)).ceil();
            draw.fill([x, y + CELL - 1.0 - tall, CELL - 1.0, tall], 0xB0101410);
        }
        if wait > 0 {
            let left = ((wait + 19) / 20).to_string();
            let wide = draw.text_width(&left) * crt::SCALE;
            util::crt_line(draw, &left, [x + ((CELL - 1.0 - wide) / 2.0).round(), y + 5.0], 0xFFFFFFFF);
        }
    }
}

// --- the keycaps' item -----------------------------------------------------------------------------------

/// How often a keycap was used, on its own stack.
struct Uses;

impl Component for Uses {
    type Value = i32;

    fn id(&self) -> &str {
        USES
    }

    fn decode(&self, value: &Tag) -> Option<i32> {
        match value {
            Tag::Int(n) => Some(*n),
            _ => None,
        }
    }

    fn encode(&self, value: i32) -> Tag {
        Tag::Int(value)
    }
}

pub struct KeycapPart;

#[mod_api::horizon_part]
impl ItemPart for KeycapPart {
    fn tooltip(&self, _host: &dyn ClientHost, event: &mut TooltipEvent<'_>) {
        let Some(key) = keycap_in(event.stack) else {
            return;
        };
        let uses = event.stack.get(&Uses).unwrap_or(0);
        let level = tr("cap.level_of", vec![num(key.level(uses)), num(TOP_LEVEL)]);
        for (text, argb) in [
            (what(key), gear_item::GRAY),
            (level, gear_item::AQUA),
            (tr("cap.how", vec![]), gear_item::GRAY),
        ] {
            event.lines.push((text, util::tooltip_color(argb)));
        }
    }
}

/// What a keycap does, in a line.
pub fn what(key: &Key) -> Text {
    tr(&format!("cap.{}.what", key.id), vec![])
}

/// A pad's keycaps and their levels, for its tooltip: three to a line.
pub fn lines(g: &Gear) -> Vec<Text> {
    let caps: Vec<Text> = g
        .caps
        .iter()
        .flatten()
        .filter_map(|cap| {
            let key = key(&cap.id)?;
            Some(tr("cap.with_level", vec![name(key), num(key.level(cap.uses))]))
        })
        .collect();
    caps.chunks(3).map(|caps| tr(&format!("caps.{}", caps.len()), caps.to_vec())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad(v: u8, caps: &[&str], patches: &[usize]) -> (Gear, Kind) {
        let kind = Kind::new(LINE, v);
        let mut g = Gear::fresh(kind);
        patches.iter().for_each(|p| g.fit(*p));
        for (slot, id) in g.caps.iter_mut().zip(caps) {
            *slot = Some(Cap { id: (*id).to_owned(), ..Cap::default() });
        }
        (g, kind)
    }

    #[test]
    fn keycaps_reach_every_level_by_use() {
        for key in &KEYS {
            assert_eq!(key.level(0), 1, "{}", key.id);
            assert_eq!(key.level(key.step * 10), TOP_LEVEL);
            assert_eq!(key.next(0), Some(key.step));
            assert_eq!(key.next(key.step * 10), None);
        }
    }

    #[test]
    fn every_step_up_waits_less() {
        let key = &KEYS[0];
        let (plain, k) = pad(2, &["keycap_shift"], &[]);
        assert_eq!(plain.cap_cooldown(k, key, 0), 120);
        assert_eq!(plain.cap_cooldown(k, key, key.step * 10), 72);
        let (mut fast, _) = pad(2, &["keycap_shift"], &[gear::SHORTCUT]);
        assert_eq!(fast.cap_cooldown(k, key, 0), 84);
        fast.overclock = 3;
        assert!(fast.cap_cooldown(k, key, 0) < 84);
        // Without charge it's as slow as version 1, and has as many keys.
        fast.charge = 0;
        assert_eq!((fast.cap_cooldown(k, key, 0), fast.caps_live(k)), (120, 3));
    }

    #[test]
    fn a_use_starts_the_wait_and_key_repeat_has_two() {
        let (mut g, k) = pad(3, &["keycap_shift"], &[]);
        assert_eq!(g.cap_wait(0, 1000), 0);
        g.cap_used(k, 0, 1000);
        let wait = g.cap_wait(0, 1000);
        assert!(wait > 0);
        let (mut g, k) = pad(3, &["keycap_shift"], &[gear::KEY_REPEAT]);
        g.cap_used(k, 0, 1000);
        assert_eq!(g.cap_wait(0, 1000), 0);
        g.cap_used(k, 0, 1000);
        assert_eq!(g.cap_wait(0, 1000), wait);
        // One is back after one wait, the other after two.
        assert_eq!(g.cap_wait(0, 1000 + wait), 0);
        g.cap_used(k, 0, 1000 + wait);
        assert_eq!(g.cap_wait(0, 1000 + wait), wait);
    }

    #[test]
    fn double_shot_counts_twice_and_says_when_a_level_is_reached() {
        let (mut g, k) = pad(1, &["keycap_home"], &[gear::DOUBLE_SHOT]);
        assert_eq!(g.cap_used(k, 0, 0), Some(2));
        assert_eq!(g.caps[0].as_ref().map(|cap| cap.uses), Some(2));
    }

    #[test]
    fn the_next_keycap_skips_empty_slots() {
        let (mut g, k) = pad(2, &["keycap_shift", "keycap_esc"], &[]);
        assert_eq!((g.cap_after(k, 0), g.cap_after(k, 1)), (Some(1), Some(0)));
        g.caps = Default::default();
        assert_eq!(g.cap_after(k, 0), None);
    }

    #[test]
    fn the_keys_lie_as_on_a_number_pad() {
        assert_eq!((0..10).map(digit).collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6, 7, 8, 9, 0]);
        let all: std::collections::BTreeSet<String> = (0..10).map(|i| format!("{:?}", place(i, 10))).collect();
        assert_eq!(all.len(), 10);
        assert_eq!(place(0, 3), [0.0, 0.0]);
    }
}
