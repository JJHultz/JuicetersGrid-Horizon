//! What only the Safe Boots line does (docs/GEAR.md): soft landings, jumps in the air, walls to walk up, water to
//! walk on, and a restart in place of a death.
//!
//! A player's client moves its player, so the moves are made there ([`client_tick`]), which tells the server about
//! each for its charge and so that no fall is counted. What protects the wearer runs on the server, which looks at
//! every player's feet once a tick ([`server_tick`]): a hit can't look for itself.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use mod_api::{
    AttributeModifier, AttributeOperation, ClientHost, EffectCategory, EquipmentSlot, EquipmentSlotGroup, Flow, Host,
    Identifier, ItemAttributeModifierEvent, LevelRef, LivingDeathEvent, LivingIncomingDamageEvent, LivingSpeedEvent,
    MovementInputEvent, PlayerRef, ServerHost, Text,
};

use crate::gear::{self, Gear, Kind, Line, Spot};
use crate::gear_item::{self, Held, What, carried, change, now, num, say, sound, tr};

const LINE: Line = Line::SafeBoots;

/// FE for a jump in the air, for a quarter of a second on a wall, floating or on water, and for a landing on a mob.
const JUMP_COST: i32 = 50;
const HOLD_COST: i32 = 10;
const BOUNCE_COST: i32 = 100;
/// FE for a restart, and for going back to the saved spot; and how long until it goes back again.
pub const RESTART_COST: i32 = 30_000;
const RETURN_COST: i32 = 5_000;
const RETURN_COOLDOWN: i64 = 1_200;
/// How long nothing hurts after a restart: long enough to look around, or with Safe Mode to get away.
const SAFE_TICKS: i64 = 40;
const SAFE_MODE_TICKS: i64 = 200;

/// Every [`BEAT`] ticks of holding on, floating or walking on water the server hears of it.
const BEAT: u32 = 5;
const JUMP_SPEED: f64 = 0.5;
const CLIMB_SPEED: f64 = 0.2;
const FLOAT_SPEED: f64 = 0.1;
/// What comes down faster than this goes under instead of landing on the water.
const SPLASH: f64 = 0.7;
/// A fall of this many blocks on a mob counts as landing on it.
const STOMP: f64 = 1.5;
/// Blocks walked before they're written down.
const STRIDE: i32 = 10;

// What the client tells the server it did.
pub const JUMPED: i32 = 0;
pub const HELD_ON: i32 = 1;
pub const FLOATED: i32 = 2;
// What a press on the Gear Panel's "Saved spot" asks for.
pub const SAVE: i32 = 0;
pub const GO: i32 = 1;

// --- what the stack alone decides ------------------------------------------------------------------------

impl Gear {
    /// How much faster its wearer walks: an overclock adds 5% a step, Fast Boot 15%, a CPU a few percent.
    pub fn stride(&self, k: Kind) -> f64 {
        if !self.powered(k.v) || self.hot {
            return 0.0;
        }
        let fast = if self.has(gear::FAST_BOOT) { 0.15 } else { 0.0 };
        0.05 * f64::from(self.step(k)) + fast + f64::from(self.cpu_effect(k.line))
    }
}

/// Armour, toughness and knockback resistance: iron's, diamond's, and a bit more than netherite's.
pub fn armour(g: &Gear, k: Kind) -> [f64; 3] {
    match k.v {
        3 if g.powered(k.v) => [4.0, 4.0, 0.1],
        2 if g.powered(k.v) => [3.0, 2.0, 0.0],
        _ => [2.0, 0.0, 0.0],
    }
}

/// What wearing them changes about a player. Worn out, nothing.
pub fn attributes(event: &mut ItemAttributeModifierEvent<'_>, kind: Kind) {
    let g = gear::read(event.stack, kind);
    let working = !gear::shut_down(event.stack, kind);
    let [armour, toughness, steady] = armour(&g, kind);
    let fall = if g.has(gear::SOFT_RESET) { -1.0 } else { -0.5 };
    let step = if g.has(gear::BOOTSTRAPS) { 0.5 } else { 0.0 };
    use AttributeOperation::{AddMultipliedBase, AddValue};
    for (name, amount, how) in [
        ("armor", armour, AddValue),
        ("armor_toughness", toughness, AddValue),
        ("knockback_resistance", steady, AddValue),
        ("fall_damage_multiplier", fall, AddValue),
        ("step_height", step, AddValue),
        ("movement_speed", g.stride(kind), AddMultipliedBase),
    ] {
        let (Ok(attribute), Ok(own)) =
            (Identifier::parse(&format!("minecraft:{name}")), Identifier::parse("juicetersgrid:safe_boots"))
        else {
            continue;
        };
        event.modifiers.remove_all_for(&attribute);
        if working && amount != 0.0 {
            event.modifiers.replace(attribute, AttributeModifier::new(own, amount, how), EquipmentSlotGroup::Feet);
        }
    }
}

// --- the player's moves, on their client -----------------------------------------------------------------

#[derive(Default)]
struct Moves {
    // What the keys ask for.
    jump: bool,
    sneak: bool,
    forward: f32,
    strafe: f32,
    /// The jump key was down a tick ago already.
    held_jump: bool,
    /// Jumps made in the air, and ticks since the ground.
    used: u8,
    air: u32,
    /// Ticks before it can hold on to a wall again, after a jump off it.
    loose: u32,
    beat: u32,
    /// How fast it went up a tick ago.
    rise: f64,
}

static MOVES: Mutex<Option<Moves>> = Mutex::new(None);
/// The player (its entity + 1) who walks on ground its boots know.
static AT_HOME: AtomicU32 = AtomicU32::new(0);

/// What the keys asked for this tick, read after the game has and before it acts on it.
pub fn input(event: &MovementInputEvent) {
    let mut all = MOVES.lock().unwrap_or_else(|e| e.into_inner());
    let m = all.get_or_insert_default();
    (m.jump, m.sneak, m.forward, m.strafe) = (event.jump, event.sneak, event.forward, event.strafe);
}

/// Habits are grounds: 10% faster on those.
pub fn speed(event: &mut LivingSpeedEvent<'_>) {
    if event.kind == "minecraft:player" && AT_HOME.load(Ordering::Relaxed) == event.entity.wrapping_add(1) {
        event.speed *= gear::HABIT_BONUS;
    }
}

fn under([x, y, z]: [f64; 3]) -> [i32; 3] {
    [x, y - 0.2, z].map(|n| n.floor() as i32)
}

fn ground_key(host: &dyn Host, level: LevelRef, feet: [f64; 3]) -> Option<String> {
    let id = level.block(host, under(feet))?.id(host);
    (!matches!(id.as_str(), "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")).then(|| format!("block:{id}"))
}

/// The top of the water at or just under `feet`, if it's open above. A client can't ask what fluid it is.
fn surface(host: &dyn Host, level: LevelRef, feet: [f64; 3]) -> Option<f64> {
    let [x, _, z] = feet.map(|n| n.floor() as i32);
    let depth = |y: i32| level.fluid_height(host, [x, y, z]).filter(|deep| *deep > 0.0);
    let y = [feet[1].floor() as i32, (feet[1] - 1.0).floor() as i32].into_iter().find(|y| depth(*y).is_some())?;
    if depth(y + 1).is_some() || level.block(host, [x, y, z])?.id(host) == "minecraft:lava" {
        return None;
    }
    Some(f64::from(y) + f64::from(depth(y)?))
}

/// The local player's tick is over: what its boots do to the next one.
pub fn client_tick(host: &mut dyn ClientHost, me: PlayerRef) {
    let mut all = MOVES.lock().unwrap_or_else(|e| e.into_inner());
    let m = all.get_or_insert_default();
    let pressed = m.jump && !m.held_jump;
    m.held_jump = m.jump;
    m.loose = m.loose.saturating_sub(1);
    let body = me.entity();
    let held = carried(&*host, me, LINE).filter(|h| !h.shut_down());
    let seen = (body.position(&*host), body.velocity(&*host), me.level(&*host), body.bounding_box(&*host), body.rotation(&*host));
    let (Some(held), (Some(feet), Some(v), Some(level), Some([lo, hi]), Some([yaw, _]))) = (held, seen) else {
        AT_HOME.store(0, Ordering::Relaxed);
        *m = Moves { held_jump: m.jump, ..Moves::default() };
        return;
    };
    let (g, powered) = (&held.gear, held.powered());
    // Only a server can ask a player whether it's on the ground (and whether it rides).
    let grounded = v[1] <= 0.0
        && level.has_collisions(&*host, [lo[0], lo[1] - 0.02, lo[2], hi[0], lo[1] - 0.001, hi[2]]) == Some(true);
    if grounded {
        let home = ground_key(&*host, level, feet).is_some_and(|key| g.is_habit(&key));
        AT_HOME.store(if home { body.id() + 1 } else { 0 }, Ordering::Relaxed);
    }
    let rose = v[1] - m.rise;
    m.rise = v[1];
    let abilities = me.abilities(&*host);
    let living = host.living(body);
    let elsewhere = abilities.as_ref().is_some_and(|a| a.flying)
        || me.is_spectator(&*host) == Some(true)
        || body.vehicle(&*host).is_some()
        || living.is_some_and(|l| l.is_gliding(&*host) == Some(true) || l.is_climbing(&*host) == Some(true));
    if !powered || elsewhere || body.is_in_water(&*host) == Some(true) {
        (m.used, m.air) = (0, 0);
        return;
    }
    let (mut to, mut did) = (v, None);
    if grounded || rose > 0.6 {
        // Back on the ground, or thrown up again by something: by a mob under the boots, for one.
        m.used = 0;
    }
    m.air = if grounded { 0 } else { m.air + 1 };

    // A wall to walk up, or to hang on to.
    let touches = |dx: f64, dz: f64, low: f64, high: f64| {
        let wide = |d: f64| [d.min(0.0), d.max(0.0)];
        let ([x0, x1], [z0, z1]) = (wide(dx), wide(dz));
        let aabb = [lo[0] + x0, lo[1] + low, lo[2] + z0, hi[0] + x1, lo[1] + high, hi[2] + z1];
        level.has_collisions(&*host, aabb) == Some(true)
    };
    let mut walled = false;
    if held.forked(gear::STICKY_KEYS) && g.mode == 0 && m.loose == 0 {
        let (sin, cos) = f64::from(yaw).to_radians().sin_cos();
        let (forward, strafe) = (f64::from(m.forward), f64::from(m.strafe));
        let way = [strafe * cos - forward * sin, forward * cos + strafe * sin];
        let into = |d: f64| if d.abs() > 0.5 { d.signum() * 0.1 } else { 0.0 };
        let ahead = (into(way[0]) != 0.0 && touches(into(way[0]), 0.0, 0.01, 0.9))
            || (into(way[1]) != 0.0 && touches(0.0, into(way[1]), 0.01, 0.9));
        let beside = || [[0.1, 0.0], [-0.1, 0.0], [0.0, 0.1], [0.0, -0.1]].iter().any(|[x, z]| touches(*x, *z, 0.2, 1.4));
        if m.sneak && !grounded && beside() {
            (to, walled) = ([0.0; 3], true);
        } else if !m.sneak && ahead {
            (to[1], walled) = (v[1].max(CLIMB_SPEED + 0.02 * f64::from(g.step(held.kind))), true);
        }
    }
    if walled {
        (m.used, did) = (0, Some(HELD_ON));
    }

    // Another jump. With an elytra on, the same press opens that instead; a flying player's is their flight's.
    let wings = living
        .and_then(|l| l.equipment(&*host, EquipmentSlot::Chest))
        .is_some_and(|s| s.item().id(&*host) == "minecraft:elytra");
    let most = 1 + u8::from(g.has(gear::JUMP_TABLE));
    let may = m.air >= 2 && !wings && !abilities.is_some_and(|a| a.may_fly);
    if pressed && may && (walled || m.used < most) && g.charge >= JUMP_COST {
        m.used += u8::from(!walled);
        m.loose = 8;
        to = [v[0], JUMP_SPEED, v[2]];
        gear_item::queue(LINE, gear_item::MOVED, JUMPED);
    } else if !walled && held.forked(gear::FLOAT) && g.loot == 0 {
        let on_water = (!m.sneak && to[1] > -SPLASH)
            .then(|| surface(&*host, level, feet))
            .flatten()
            .filter(|top| feet[1] >= top - 0.12 && feet[1] + to[1] <= top + 0.01);
        if let Some(top) = on_water {
            // It stands on it as on the ground: walking, jumping and stepping up from there are the game's own.
            to[1] = (top - feet[1]).max(0.0);
            host.set_local_player_on_ground(true);
            (m.used, m.air, did) = (0, 0, Some(FLOATED));
        } else if m.jump && !grounded && to[1] < -FLOAT_SPEED {
            to[1] = (to[1] * 0.7).min(-FLOAT_SPEED);
            did = Some(FLOATED);
        }
    }
    if to != v {
        host.set_local_player_velocity(to);
        m.rise = to[1];
    }
    if let Some(did) = did {
        if m.beat % BEAT == 0 {
            gear_item::queue(LINE, gear_item::MOVED, did);
        }
        m.beat += 1;
    } else {
        m.beat = 0;
    }
}

/// The client says its boots did something.
pub fn moved(host: &mut dyn ServerHost, player: PlayerRef, did: i32) {
    let Some(held) = carried(&*host, player, LINE).filter(Held::powered) else {
        return;
    };
    let (able, cost) = match did {
        JUMPED => (true, JUMP_COST),
        HELD_ON => (held.forked(gear::STICKY_KEYS), HOLD_COST),
        FLOATED => (held.forked(gear::FLOAT), HOLD_COST),
        _ => (false, 0),
    };
    if !able {
        return;
    }
    change(host, player, LINE, |g, _| {
        g.charge = (g.charge - cost).max(0);
        true
    });
    player.entity().reset_fall_distance(host);
    worn(|all| {
        if let Some(w) = all.get_mut(&player.entity().id()) {
            w.fell = 0.0;
        }
    });
    if did == JUMPED {
        sound(host, player, "minecraft:entity.breeze.jump", 0.35, 1.5);
        puff(host, player, gear_item::Puff::Cloud, 8);
    }
}

fn puff(host: &mut dyn ServerHost, player: PlayerRef, what: gear_item::Puff, n: i32) {
    if let (Some(level), Some(at)) = (player.level(&*host), player.entity().position(&*host)) {
        let tall = if matches!(what, gear_item::Puff::Portal) { 0.6 } else { 0.05 };
        gear_item::particles(host, level, what, [at[0], at[1] + tall, at[2]], [0.2, tall, 0.2], 0.02, n);
    }
}

// --- who wears what, on the server -----------------------------------------------------------------------

/// What a hit and the next tick have to know about a player's boots.
struct Worn {
    player: u128,
    cold: bool,
    powered: bool,
    safe_until: i64,
    /// When a hit last cost them charge.
    hit_at: i64,
    feet: [f64; 3],
    level: LevelRef,
    /// Blocks fallen since the ground.
    fell: f64,
    /// Blocks walked on each kind of ground, not written down yet; and the part of a block on top.
    steps: HashMap<String, i32>,
    part: f64,
}

static WORN: Mutex<Option<HashMap<u32, Worn>>> = Mutex::new(None);
/// Players to bring to their saved spot (or bed) in their next tick, and whether they died.
static TRIPS: Mutex<Vec<(u128, bool)>> = Mutex::new(Vec::new());

fn worn<T>(f: impl FnOnce(&mut HashMap<u32, Worn>) -> T) -> T {
    f(WORN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

pub fn forget_all() {
    worn(HashMap::clear);
    TRIPS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    *MOVES.lock().unwrap_or_else(|e| e.into_inner()) = None;
    AT_HOME.store(0, Ordering::Relaxed);
}

/// A player's tick is over on the server.
pub fn server_tick(host: &mut dyn ServerHost, player: PlayerRef) {
    let trip = {
        let mut all = TRIPS.lock().unwrap_or_else(|e| e.into_inner());
        all.iter().position(|(who, _)| *who == player.uuid()).map(|i| all.swap_remove(i))
    };
    if let Some((_, died)) = trip {
        bring_back(host, player, died);
    }
    let body = player.entity();
    let boots = carried(&*host, player, LINE).filter(|h| !h.shut_down());
    let (Some(held), Some(feet), Some(level)) = (boots, body.position(&*host), player.level(&*host)) else {
        worn(|all| all.remove(&body.id()));
        return;
    };
    let (g, powered) = (&held.gear, held.powered());
    let grounded = body.on_ground(&*host) == Some(true);
    let walks = grounded && body.is_passenger(&*host) != Some(true) && player.abilities(&*host).is_none_or(|a| !a.flying);
    let ground = if walks { ground_key(&*host, level, feet) } else { None };
    let (from, fell, done) = worn(|all| {
        let w = all.entry(body.id()).or_insert_with(|| Worn {
            player: player.uuid(),
            cold: false,
            powered: false,
            safe_until: 0,
            hit_at: i64::MIN,
            feet,
            level,
            fell: 0.0,
            steps: HashMap::new(),
            part: 0.0,
        });
        // Nobody walks or falls from one level to another, or ten blocks in a tick.
        let gone = [0, 1, 2].map(|i| feet[i] - w.feet[i]);
        let flat = gone[0].hypot(gone[2]);
        let from = if w.level == level && flat < 10.0 && gone[1].abs() < 10.0 { w.feet } else { feet };
        (w.player, w.level, w.feet) = (player.uuid(), level, feet);
        (w.cold, w.powered, w.safe_until) = (g.has(gear::COLD_BOOT), powered, g.safe_until);
        w.fell = if grounded || gone[1] > 0.0 || from == feet { 0.0 } else { w.fell - gone[1] };
        if let Some(key) = ground
            && from != feet
        {
            w.part += flat;
            let whole = w.part.floor();
            w.part -= whole;
            *w.steps.entry(key).or_default() += whole as i32;
        }
        let enough = w.steps.values().sum::<i32>() >= STRIDE;
        (from, w.fell, if enough { std::mem::take(&mut w.steps) } else { HashMap::new() })
    });
    if !done.is_empty() {
        walked(host, player, done, held.gear.stride(held.kind) > 0.0);
    }
    if held.gear.has(gear::COLD_BOOT) && body.ticks_frozen(&*host).is_some_and(|n| n > 0) {
        body.set_ticks_frozen(host, 0);
    }
    if powered && held.gear.has(gear::BOOT_LOOP) && fell >= STOMP && held.gear.charge >= BOUNCE_COST {
        bounce(host, player, level, from, feet, fell);
    }
}

/// Counts the blocks walked, and what going faster than the game costs: one unit of work every ten.
fn walked(host: &mut dyn ServerHost, player: PlayerRef, steps: HashMap<String, i32>, hurries: bool) {
    let mut learned = Vec::new();
    let blocks: i32 = steps.values().sum();
    change(host, player, LINE, |g, _| {
        for (key, n) in steps {
            if g.practise(&key, n) {
                learned.push(key);
            }
        }
        true
    });
    for key in learned {
        gear_item::say_learned(host, player, &key);
    }
    for _ in 0..if hurries { (blocks / STRIDE).min(5) } else { 0 } {
        gear_item::happened(player, LINE, What::Used { wear: 0 });
    }
}

/// Boot Loop: whatever is under a falling player takes the fall, and they go up again.
fn bounce(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, from: [f64; 3], feet: [f64; 3], fell: f64) {
    // As far as the next tick will bring them: by then they'd be on the ground.
    let drop = (from[1] - feet[1]).max(0.1);
    let lo = [feet[0] - 0.4, feet[1] - drop - 0.1, feet[2] - 0.4];
    let hi = [feet[0] + 0.4, from[1], feet[2] + 0.4];
    for e in level.entities_in(&*host, lo, hi).unwrap_or_default() {
        let Some([_, top]) = e.bounding_box(&*host).filter(|[_, top]| (lo[1]..=hi[1] + 0.1).contains(&top[1])) else {
            continue;
        };
        if gear_item::fair_game(&*host, player, e).is_none() {
            continue;
        }
        let body = player.entity();
        let amount = (2.0 + fell) as f32;
        gear_item::as_ours(|| e.hurt(host, "minecraft:player_attack", amount, Some(body), Some(body)));
        // It stays where it is, to be landed on again.
        e.set_velocity(host, [0.0; 3]);
        let way = [feet[0] - from[0], feet[2] - from[2]];
        player.set_velocity(host, [way[0], (0.55 + fell * 0.04).min(1.3), way[1]]);
        body.reset_fall_distance(host);
        worn(|all| {
            if let Some(w) = all.get_mut(&body.id()) {
                w.fell = 0.0;
            }
        });
        change(host, player, LINE, |g, _| {
            g.charge = (g.charge - BOUNCE_COST).max(0);
            true
        });
        let at = [feet[0], top[1], feet[2]];
        gear_item::particles(host, level, gear_item::Puff::Crit, at, [0.3, 0.1, 0.3], 0.2, 12);
        return sound(host, player, "minecraft:block.slime_block.fall", 0.9, 1.1);
    }
}

/// Something is about to hurt an entity: is it wearing boots that won't have it?
pub fn incoming_damage(event: &LivingIncomingDamageEvent<'_>) -> Flow {
    if event.kind != "minecraft:player" {
        return Flow::Continue;
    }
    let what = event.source.damage_type;
    let Some((player, costs, spared)) = worn(|all| {
        let w = all.get_mut(&(event.entity as u32))?;
        let hot_or_cold = matches!(what, "minecraft:hot_floor" | "minecraft:campfire" | "minecraft:freeze");
        let safe = now() < w.safe_until && what != "minecraft:generic_kill" && what != "minecraft:out_of_world";
        // Being stuck in a wall is asked about every tick, and hurts twice a second.
        let costs = w.powered && now() >= w.hit_at.saturating_add(10);
        if costs {
            w.hit_at = now();
        }
        Some((w.player, costs, (w.cold && hot_or_cold) || safe))
    }) else {
        return Flow::Continue;
    };
    if spared {
        return Flow::Cancel;
    }
    if costs {
        gear_item::happened_to(player, LINE, What::Used { wear: 0 });
    }
    Flow::Continue
}

// --- restarting ------------------------------------------------------------------------------------------

/// A player is about to die. With Reboots charged enough they don't.
pub fn dying(host: &mut dyn ServerHost, event: &LivingDeathEvent<'_>) -> Flow {
    if event.kind != "minecraft:player" || event.source.damage_type == "minecraft:generic_kill" {
        return Flow::Continue;
    }
    let Some(player) = gear_item::player_with_entity(&*host, event.entity as i32) else {
        return Flow::Continue;
    };
    let ready = |h: &Held| h.kind.v >= 3 && !h.shut_down() && h.gear.charge >= RESTART_COST;
    let (Some(held), Some(living)) = (carried(&*host, player, LINE).filter(ready), host.living(player.entity())) else {
        return Flow::Continue;
    };
    let half = living.max_health(&*host).unwrap_or(20.0) / 2.0;
    if !living.set_health(host, half) {
        return Flow::Continue;
    }
    let until = now() + if held.gear.has(gear::SAFE_MODE) { SAFE_MODE_TICKS } else { SAFE_TICKS };
    change(host, player, LINE, |g, _| {
        g.charge -= RESTART_COST;
        g.safe_until = until;
        true
    });
    worn(|all| {
        if let Some(w) = all.get_mut(&player.entity().id()) {
            (w.safe_until, w.fell) = (until, 0.0);
        }
    });
    TRIPS.lock().unwrap_or_else(|e| e.into_inner()).push((player.uuid(), true));
    Flow::Cancel
}

/// Moves a player to the spot their boots remember, or their bed, or where the world begins.
fn bring_back(host: &mut dyn ServerHost, player: PlayerRef, died: bool) {
    let spot = carried(&*host, player, LINE).and_then(|h| h.gear.spot).or_else(|| home(&*host, player));
    let body = player.entity();
    if let Some(living) = host.living(body)
        && died
    {
        body.clear_fire(host);
        body.set_ticks_frozen(host, 0);
        for effect in living.effects(&*host).unwrap_or_default() {
            if effect.id.category(&*host) == Some(EffectCategory::Harmful) {
                living.remove_effect(host, effect.id);
            }
        }
    }
    sound(host, player, "minecraft:entity.enderman.teleport", 0.7, 0.7);
    puff(host, player, gear_item::Puff::Portal, 30);
    if let Some(spot) = &spot {
        if body.is_passenger(&*host) == Some(true) {
            body.stop_riding(host);
        }
        body.teleport_to_level(host, &spot.dimension, spot.pos, Some([spot.yaw, 0.0]));
    }
    player.set_velocity(host, [0.0; 3]);
    body.reset_fall_distance(host);
    puff(host, player, gear_item::Puff::Portal, 30);
    if died {
        sound(host, player, "minecraft:item.totem.use", 0.5, 1.4);
        say(host, player, "restarted", vec![], "green");
    } else {
        sound(host, player, "minecraft:entity.enderman.teleport", 0.7, 1.2);
    }
}

/// The player's bed or anchor, or where the world begins.
fn home(host: &dyn ServerHost, player: PlayerRef) -> Option<Spot> {
    let on = |[x, y, z]: [i32; 3], up: f64| [f64::from(x) + 0.5, f64::from(y) + up, f64::from(z) + 0.5];
    if let Some(Some(bed)) = player.respawn_config(host) {
        let pos = bed.position.pos();
        return Some(Spot {
            dimension: bed.position.dimension().to_string(),
            pos: on([pos.x, pos.y, pos.z], if bed.forced { 0.1 } else { 0.6 }),
            yaw: bed.yaw,
        });
    }
    let start = player.level(host)?.respawn_data(host)?;
    Some(Spot { dimension: "minecraft:overworld".into(), pos: on(start.pos, 0.1), yaw: start.yaw })
}

/// The Gear Panel's "Saved spot", and the special key: saves where the player stands, or brings them back there.
pub fn spot(host: &mut dyn ServerHost, player: PlayerRef, what: i32) {
    let Some(held) = carried(&*host, player, LINE).filter(|h| h.kind.v >= 3) else {
        return;
    };
    let body = player.entity();
    if what == SAVE {
        let (Some(pos), Some(dimension)) = (body.position(&*host), player.dimension(&*host)) else {
            return;
        };
        let yaw = body.rotation(&*host).map_or(0.0, |r| r[0]);
        change(host, player, LINE, |g, _| {
            g.spot = Some(Spot { dimension: dimension.to_string(), pos, yaw });
            true
        });
        say(host, player, "spot.saved", vec![], "green");
        return sound(host, player, "minecraft:block.note_block.chime", 0.6, 1.6);
    }
    if !held.gear.has(gear::RESTORE_POINT) {
        return;
    }
    if held.gear.spot.is_none() {
        return say(host, player, "spot.none", vec![], "yellow");
    }
    let ready = held.gear.detach_at + RETURN_COOLDOWN;
    if now() < ready {
        return gear_item::say_wait(host, player, gear_item::patch_name(gear::RESTORE_POINT), ready - now());
    }
    if held.shut_down() || held.gear.charge < RETURN_COST {
        return say(host, player, "no_charge", vec![], "red");
    }
    change(host, player, LINE, |g, _| {
        g.charge -= RETURN_COST;
        g.detach_at = now();
        true
    });
    TRIPS.lock().unwrap_or_else(|e| e.into_inner()).push((player.uuid(), false));
}

/// What a tooltip says about the saved spot.
pub fn spot_text(g: &Gear) -> Text {
    match &g.spot {
        Some(spot) => tr("spot", spot.pos.map(|n| num(n.floor() as i64)).to_vec()),
        None => tr("spot.bed", vec![]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boots(v: u8, patches: &[usize]) -> (Gear, Kind) {
        let kind = Kind::new(LINE, v);
        let mut g = Gear::fresh(kind);
        patches.iter().for_each(|p| g.fit(*p));
        (g, kind)
    }

    #[test]
    fn they_protect_better_with_every_version_and_only_with_charge() {
        let worth = |v: u8| {
            let (g, k) = boots(v, &[]);
            armour(&g, k).iter().sum::<f64>()
        };
        assert!(worth(1) < worth(2) && worth(2) < worth(3));
        let (mut g, k) = boots(3, &[]);
        g.charge = 0;
        assert_eq!(armour(&g, k), [2.0, 0.0, 0.0]);
    }

    #[test]
    fn going_faster_takes_power_and_stops_when_hot() {
        let (mut g, k) = boots(2, &[gear::FAST_BOOT]);
        assert!((g.stride(k) - 0.15).abs() < 1e-9);
        g.overclock = 3;
        assert!((g.stride(k) - 0.30).abs() < 1e-9);
        g.hot = true;
        assert_eq!(g.stride(k), 0.0);
        (g.hot, g.charge) = (false, 0);
        assert_eq!(g.stride(k), 0.0);
    }

    #[test]
    fn a_full_charge_holds_two_restarts() {
        let (g, k) = boots(3, &[]);
        assert_eq!(g.capacity(k) / RESTART_COST, 2);
    }

    #[test]
    fn the_block_underfoot_is_the_one_stood_on() {
        assert_eq!(under([-0.5, 64.0, 3.2]), [-1, 63, 3]);
        assert_eq!(under([0.5, 64.5, 0.5]), [0, 64, 0]);
    }
}
