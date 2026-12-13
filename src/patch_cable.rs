//! What only the Patch Cable line does (docs/GEAR.md): a whip that pulls in what it hits, and with its patches hits
//! more than one thing, chains, bounces, holds and blinds. A hit within its reach is the game's own, made longer by
//! an attribute; everything that comes with it happens here at the end of the tick.
//!
//! The cable itself is drawn by every client near it, from the points a strike went through ([`Crack`]).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use mod_api::{
    ActiveEffect, BlockFace, ClientHost, ClipBlock, ClipFluid, EffectKey, EntityRef, EquipmentSlot, Flow, Host,
    IPayloadContext, InteractionResult, LevelRef, LivingChangeTargetEvent, PayloadCodec, PayloadId, PlayerRef,
    Registrar, ServerHost, SoundSource, SubmitCustomGeometryEvent, ToClient, WorldDepth, WorldQuad,
};

use crate::gear::{self, Line};
use crate::gear_item::{self, Held, What, change, happened, held_of, middle, now, sound};
use crate::util::MOD;

/// Mobs the tails of version 2 hit, the one aimed at included.
const TAILS: usize = 9;
/// What a tail does, next to the main strike.
const TAIL_SHARE: f32 = 0.75;
/// How far round the look the tails reach: the cosine of its edge.
const CONE: f64 = 0.80;
/// Daisy Chain: jumps from each thing hit, how far, how hard, and how many in all.
const JUMPS: usize = 4;
const JUMP_RANGE: f64 = 5.0;
const JUMP_SHARE: f32 = 0.5;
const MOST_JUMPS: usize = 24;
/// Cable Ties hold for this long, Dark Fiber blinds for this long.
const TIED_TICKS: i32 = 40;
const BLIND_TICKS: i64 = 100;
/// One hit in this many takes what the mob holds (Unplugged).
const UNPLUG_ODDS: u64 = 5;
/// The Broadcast Storm hits this often, this far round, this hard.
pub const WHIRL_TICKS: i64 = 10;
const WHIRL_RANGE: f64 = 6.0;
const WHIRL_SHARE: f32 = 0.75;
/// FE an Uplink costs, its wait, and how much further than a strike it reaches.
const UPLINK_COST: i32 = 100;
const UPLINK_COOLDOWN: i32 = 12;
const UPLINK_FURTHER: f64 = 4.0;

static SLOWNESS: OnceLock<EffectKey> = OnceLock::new();
static TO_CLIENT: OnceLock<ToClient<Crack>> = OnceLock::new();
/// The mob (+ 1) whose next hit lands with the cable's tip (Crimped Ends).
static TIP: AtomicU32 = AtomicU32::new(0);
/// When each player last struck: the game doesn't say how charged a swing at the air was.
static STRUCK: Mutex<Option<HashMap<u128, i64>>> = Mutex::new(None);
/// Mobs that can't see a player, and until when.
static BLIND: Mutex<Vec<(u32, u128, i64)>> = Mutex::new(Vec::new());

pub fn register(registrar: &mut dyn Registrar) {
    let _ = SLOWNESS.set(registrar.effect_key("minecraft:slowness"));
    let mut payloads = registrar.payload_handlers();
    let mut view = payloads.registrar("1");
    let _ = TO_CLIENT.set(view.play_to_client_typed::<Crack>(PayloadId(format!("{MOD}:crack")), on_crack));
}

pub fn forget_all() {
    *STRUCK.lock().unwrap_or_else(|e| e.into_inner()) = None;
    BLIND.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

// --- points and directions -------------------------------------------------------------------------------

type P = [f64; 3];

fn add(a: P, b: P, k: f64) -> P {
    [0, 1, 2].map(|i| a[i] + b[i] * k)
}

fn dot(a: P, b: P) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

fn dist(a: P, b: P) -> f64 {
    let d = add(b, a, -1.0);
    dot(d, d).sqrt()
}

fn cross(a: P, b: P) -> P {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn unit(a: P) -> P {
    let n = dot(a, a).sqrt().max(1e-9);
    a.map(|v| v / n)
}

/// How far `p` is from the line between two points.
fn off_line(p: P, a: P, b: P) -> f64 {
    let along = add(b, a, -1.0);
    let t = (dot(add(p, a, -1.0), along) / dot(along, along).max(1e-9)).clamp(0.0, 1.0);
    dist(p, add(a, along, t))
}

/// The point of a mob's box nearest to `from`.
fn nearest([lo, hi]: [P; 2], from: P) -> P {
    [0, 1, 2].map(|i| from[i].clamp(lo[i], hi[i]))
}

// --- the strike ------------------------------------------------------------------------------------------

/// The way a strike goes: straight, until something solid stops it; with Total Reflection on from wall to wall until
/// it has gone its whole length.
fn path(host: &dyn Host, level: LevelRef, eye: P, look: P, reach: f64, bounces: bool) -> Vec<P> {
    let (mut points, mut at, mut way, mut left) = (vec![eye], eye, look, reach);
    for _ in 0..8 {
        let end = add(at, way, left);
        let hit = level.clip(host, at, end, ClipBlock::Collider, ClipFluid::None).filter(|h| !h.miss);
        let Some(hit) = hit else {
            points.push(end);
            break;
        };
        points.push(hit.location);
        left -= dist(at, hit.location);
        if !bounces || left < 0.5 {
            break;
        }
        let axis = match hit.face {
            BlockFace::East | BlockFace::West => 0,
            BlockFace::Up | BlockFace::Down => 1,
            _ => 2,
        };
        way[axis] = -way[axis];
        at = add(hit.location, way, 0.01);
    }
    points
}

/// Whether a tail or a jump may pick `e` by itself: a hostile mob, or one that's after the player.
fn enemy(host: &dyn ServerHost, player: PlayerRef, e: EntityRef) -> Option<String> {
    let kind = gear_item::fair_game(host, player, e)?;
    let after = || host.mob(e).and_then(|m| m.target(host)).is_some_and(|t| t.entity() == player.entity());
    (host.entity_type_is_enemy(&kind) || after()).then_some(kind)
}

/// Everything a strike caught: the mob, its kind, where it is, and what it's hit for next to a full strike
/// (`None`: the game has hit it already).
struct Caught {
    e: EntityRef,
    kind: String,
    at: P,
    share: Option<f32>,
}

/// The player hit something with it, as the game does it: the rest follows at the end of the tick.
pub fn attacked(host: &mut dyn ServerHost, player: PlayerRef, held: &Held, target: u32) {
    let charged = player.attack_strength_scale(&*host, 0.5).unwrap_or(0.0) > 0.9;
    let body = player.entity();
    let far = host.entity(target).and_then(|e| e.bounding_box(&*host)).zip(body.eye_position(&*host));
    let tip = far.is_some_and(|(b, eye)| at_tip(held, dist(nearest(b, eye), eye)));
    TIP.store(if tip { target + 1 } else { 0 }, Ordering::Relaxed);
    struck(player);
    happened(player, Line::PatchCable, What::Lash { target: Some(target), charged });
}

/// The last quarter of its reach, with Crimped Ends.
fn at_tip(held: &Held, far: f64) -> bool {
    held.gear.has(gear::CRIMPED_ENDS) && !held.shut_down() && far >= held.gear.reach(held.kind) * 0.75
}

/// What the hit the game is landing on `victim` is multiplied by.
pub fn tip_factor(victim: i32) -> f32 {
    let tip = TIP.load(Ordering::Relaxed);
    if tip != 0 && tip == (victim as u32).wrapping_add(1) { gear::TIP_BONUS } else { 1.0 }
}

fn struck(player: PlayerRef) -> i64 {
    let mut all = STRUCK.lock().unwrap_or_else(|e| e.into_inner());
    let now = now();
    now - all.get_or_insert_default().insert(player.uuid(), now).unwrap_or(-1000)
}

/// The player swung at the air: whatever is near the cable's way is hit all the same, which a crosshair alone makes
/// hard at sixteen blocks.
pub fn lash_out(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(held) = held_of(&*host, player, Line::PatchCable).filter(|h| !h.shut_down()) else {
        return;
    };
    let wait = 20.0 / held.gear.attack_speed(held.kind);
    if (struck(player) as f64) < wait * 0.9 {
        return;
    }
    happened(player, Line::PatchCable, What::Lash { target: None, charged: true });
}

/// The end of the tick of a strike, on `target` or at the air.
pub fn strike(host: &mut dyn ServerHost, level: LevelRef, player: PlayerRef, target: Option<u32>, charged: bool) {
    let Some(held) = held_of(&*host, player, Line::PatchCable).filter(|h| !h.shut_down()) else {
        return;
    };
    let body = player.entity();
    let (Some(eye), Some(look)) = (body.eye_position(&*host), body.view_vector(&*host)) else {
        return;
    };
    let (g, powered) = (&held.gear, held.powered());
    let reach = g.reach(held.kind);
    let through = powered && g.has(gear::TOTAL_REFLECTION) && charged;
    let way = path(&*host, level, eye, look, reach, through);
    let mut caught: Vec<Caught> = Vec::new();
    let place = |host: &dyn ServerHost, e: EntityRef| e.bounding_box(host).map(middle);
    if let Some((e, at)) = target.and_then(|id| host.entity(id)).and_then(|e| Some((e, place(&*host, e)?))) {
        let kind = e.kind(&*host).map(|k| k.id(&*host)).unwrap_or_default();
        caught.push(Caught { e, kind, at, share: None });
    }
    let near = level.entities_in(&*host, eye.map(|n| n - reach), eye.map(|n| n + reach)).unwrap_or_default();

    // Along the cable's way: the first thing a swing at the air nearly missed, or with Total Reflection everything.
    if through || caught.is_empty() {
        let mut along: Vec<(f64, Caught)> = Vec::new();
        for e in near.iter().copied().filter(|e| caught.iter().all(|c| c.e != *e)) {
            let Some(at) = place(&*host, e) else { continue };
            let wide = e.bounding_box(&*host).map_or(0.0, |[lo, hi]| (hi[0] - lo[0]).max(hi[1] - lo[1]) / 2.0);
            let mut gone = 0.0;
            let passes = way.windows(2).find_map(|w| {
                let here = gone + dist(w[0], at);
                gone += dist(w[0], w[1]);
                (off_line(at, w[0], w[1]) <= wide + 0.45).then_some(here)
            });
            if let Some(far) = passes
                && let Some(kind) = enemy(&*host, player, e)
            {
                let share = if at_tip(&held, dist(eye, at)) { gear::TIP_BONUS } else { 1.0 };
                along.push((far, Caught { e, kind, at, share: Some(share) }));
            }
        }
        along.sort_by(|a, b| a.0.total_cmp(&b.0));
        along.truncate(if through { TAILS } else { 1 });
        caught.extend(along.into_iter().map(|(_, c)| c));
    }

    // Version 2's tails: what's in front and in reach, nearest to the look first.
    if powered && charged && g.loot == 0 {
        let mut fan: Vec<(f64, Caught)> = Vec::new();
        for e in near.iter().copied().filter(|e| caught.iter().all(|c| c.e != *e)) {
            let Some(at) = place(&*host, e) else { continue };
            let (far, ahead) = (dist(eye, at), dot(unit(add(at, eye, -1.0)), look));
            if far <= reach
                && (ahead >= CONE || far < 1.5)
                && level.line_of_sight(&*host, eye, at) == Some(true)
                && let Some(kind) = enemy(&*host, player, e)
            {
                let tip = if at_tip(&held, far) { gear::TIP_BONUS } else { 1.0 };
                fan.push((-ahead, Caught { e, kind, at, share: Some(TAIL_SHARE * tip) }));
            }
        }
        fan.sort_by(|a, b| a.0.total_cmp(&b.0));
        fan.truncate(TAILS.saturating_sub(caught.len()));
        caught.extend(fan.into_iter().map(|(_, c)| c));
    }

    let base = gear_item::attack_damage(&*host, player);
    let now = now();
    let mut own = 0;
    gear_item::as_ours(|| {
        for c in &caught {
            if let Some(share) = c.share {
                own += 1;
                c.e.hurt(host, "minecraft:player_attack", base * share * g.hit_factor(&c.kind, now), Some(body), Some(body));
            }
        }
    });
    let arcs = if charged && held.forked(gear::DAISY_CHAIN) {
        chain(host, level, player, &held, &caught, base)
    } else {
        Vec::new()
    };

    // What becomes of what it hit.
    let crouching = body.is_shift_key_down(&*host) == Some(true);
    let feet = body.position(&*host).unwrap_or(eye);
    for c in &caught {
        if host.living(c.e).is_none_or(|l| l.alive(&*host) != Some(true)) {
            continue;
        }
        if !crouching && g.mode == 0 {
            pull(host, c.e, feet, look);
            if g.has(gear::CABLE_TIES)
                && let (Some(key), Some(living)) = (SLOWNESS.get(), host.living(c.e))
            {
                living.add_effect(host, &ActiveEffect::new(*key, TIED_TICKS, 9, false, false, false));
            }
        }
        if powered && g.has(gear::DARK_FIBER) {
            blind(host, c.e, player, BLIND_TICKS);
        }
        if powered && g.has(gear::UNPLUGGED) {
            unplug(host, level, player, c, now);
        }
    }
    if powered && charged && g.has(gear::LOOPBACK) {
        fetch(host, &near, eye, look, reach, feet);
    }

    // What it costs: a strike the game didn't make is paid for here, and every third thing after the first.
    if target.is_none() && own > 0 {
        happened(player, Line::PatchCable, What::Hit);
        happened(player, Line::PatchCable, What::Used { wear: 1 });
    }
    for _ in 0..(own.max(1) - 1) / 3 {
        happened(player, Line::PatchCable, What::Used { wear: 0 });
    }
    change(host, player, Line::PatchCable, |g, _| {
        g.detach_at = now;
        true
    });

    // And what it looks like.
    let mut lines: Vec<Vec<P>> = Vec::new();
    match caught.first() {
        Some(first) if !through => lines.push(vec![first.at]),
        _ => lines.push(way[1..].to_vec()),
    }
    let others = if through { caught.iter().filter(|c| c.share.is_some_and(|s| s < 1.0)).collect() } else { caught.iter().skip(1).collect::<Vec<_>>() };
    lines.extend(others.iter().map(|c| vec![c.at]));
    if powered && charged && g.loot == 0 && held.kind.v == 2 {
        // The tails that found nothing spread out around the one that did.
        for i in lines.len()..TAILS {
            let turn = i as f64 * 2.4;
            let right = unit(cross(look, [0.0, 1.0, 0.0]));
            let up = cross(right, look);
            let way = unit(add(add(look, right, turn.cos() * 0.28), up, turn.sin() * 0.2));
            lines.push(vec![add(eye, way, reach * (0.55 + 0.05 * (i % 4) as f64))]);
        }
    }
    let end = lines[0].last().copied().unwrap_or(eye);
    show(host, level, body, &held, lines, arcs, STRIKE);
    level.play_sound(host, "minecraft:entity.firework_rocket.blast", end, SoundSource::Players, 0.45, 1.9);
    sound(host, player, "minecraft:entity.fishing_bobber.throw", 0.7, 0.7);
}

/// Towards the player, so it lands a step in front of them.
fn pull(host: &mut dyn ServerHost, e: EntityRef, feet: P, look: P) {
    let Some(at) = e.position(&*host) else {
        return;
    };
    let hold = host.living(e).and_then(|l| l.attribute_value(&*host, "minecraft:knockback_resistance")).unwrap_or(0.0);
    let ahead = unit([look[0], 0.0, look[2]]);
    let to = add(feet, ahead, 1.6);
    let velocity = flight(add(to, at, -1.0), e.on_ground(&*host) == Some(true)).map(|v| v * (1.0 - hold).clamp(0.0, 1.0));
    if velocity == [0.0; 3] {
        return;
    }
    throw(host, e, velocity);
}

/// The push that carries something through the air by `way`: it lands there, the last bit sliding. From the ground it
/// takes a harder one, as the ground holds on to it for the first tick.
fn flight(way: P, grounded: bool) -> P {
    let ticks = (5.0 + dot(way, way).sqrt() * 0.55).clamp(5.0, 16.0) as i32;
    // Along the ground air takes 9% of its speed a tick, and the ground 45% once it's down. Up and down, gravity
    // takes 0.08 and air 2%: `rise` is how high a push of 1 would get by then, and `sink` how far it falls.
    let (mut rise, mut sink, mut keeps, mut falls) = (0.0, 0.0, 1.0, 0.0);
    for _ in 0..ticks {
        rise += keeps;
        sink += falls;
        falls = (falls + 0.08) * 0.98;
        keeps *= 0.98;
    }
    let speed = 0.91f64.powi(ticks);
    let mut glide = (1.0 - speed) / 0.09 + speed / (1.0 - 0.546);
    if grounded {
        glide = 1.0 + 0.6 * (glide - 1.0);
    }
    [way[0] / glide, ((way[1] + sink) / rise).clamp(-1.0, 2.5), way[2] / glide]
}

/// Sets how something moves; a player has to be told.
fn throw(host: &mut dyn ServerHost, e: EntityRef, velocity: P) {
    match host.players().server_players().into_iter().find(|p| p.entity() == e) {
        Some(player) => player.set_velocity(host, velocity),
        None => e.set_velocity(host, velocity),
    };
}

/// Daisy Chain: from each thing hit, lightning jumps to the nearest four enemies it hasn't touched yet.
fn chain(host: &mut dyn ServerHost, level: LevelRef, player: PlayerRef, held: &Held, caught: &[Caught], base: f32) -> Vec<[P; 2]> {
    let body = player.entity();
    let mut seen: Vec<EntityRef> = caught.iter().map(|c| c.e).collect();
    let mut arcs = Vec::new();
    for c in caught {
        let near = level.entities_in(&*host, c.at.map(|n| n - JUMP_RANGE), c.at.map(|n| n + JUMP_RANGE)).unwrap_or_default();
        let mut next: Vec<(f64, EntityRef, String, P)> = near
            .into_iter()
            .filter(|e| !seen.contains(e))
            .filter_map(|e| {
                let at = e.bounding_box(&*host).map(middle)?;
                let far = dist(at, c.at);
                Some((far, e, enemy(&*host, player, e).filter(|_| far <= JUMP_RANGE)?, at))
            })
            .collect();
        next.sort_by(|a, b| a.0.total_cmp(&b.0));
        next.truncate(JUMPS.min(MOST_JUMPS - arcs.len().min(MOST_JUMPS)));
        for (_, e, kind, at) in next {
            seen.push(e);
            arcs.push([c.at, at]);
            let amount = base * JUMP_SHARE * held.gear.hit_factor(&kind, now());
            gear_item::as_ours(|| e.hurt(host, "minecraft:player_attack", amount, Some(body), Some(body)));
        }
    }
    if let Some([_, at]) = arcs.first() {
        level.play_sound(host, "minecraft:entity.lightning_bolt.impact", *at, SoundSource::Players, 0.25, 1.9);
    }
    arcs
}

/// Unplugged: now and then, what a mob holds comes back with the cable.
fn unplug(host: &mut dyn ServerHost, level: LevelRef, player: PlayerRef, c: &Caught, now: i64) {
    let chance = (now as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(u64::from(c.e.id()).wrapping_mul(0xC2B2_AE3D_27D4_EB4F));
    if c.kind == "minecraft:player" || (chance >> 33) % UNPLUG_ODDS != 0 {
        return;
    }
    let Some(living) = host.living(c.e) else {
        return;
    };
    for slot in [EquipmentSlot::MainHand, EquipmentSlot::OffHand] {
        let Some(stack) = living.equipment(&*host, slot) else {
            continue;
        };
        if living.set_equipment(host, slot, None) == Ok(true) {
            let _ = player.give_stack(host, stack);
            level.play_sound(host, "minecraft:entity.item.pickup", c.at, SoundSource::Players, 0.6, 0.8);
            return;
        }
    }
}

/// Loopback: items and experience in front of the player, and within reach, come to them.
fn fetch(host: &mut dyn ServerHost, near: &[EntityRef], eye: P, look: P, reach: f64, feet: P) {
    for e in near {
        let loose = e.kind(&*host).is_some_and(|k| matches!(k.id(&*host).as_str(), "minecraft:item" | "minecraft:experience_orb"));
        let Some(at) = e.position(&*host).filter(|_| loose) else {
            continue;
        };
        let far = dist(at, eye);
        if far <= reach + 1.0 && (far < 3.0 || dot(unit(add(at, eye, -1.0)), look) > 0.55) {
            e.teleport_to(host, add(feet, [0.0, 0.3, 0.0], 1.0), None);
        }
    }
}

/// Dark Fiber, and the Pause keycap: `e` forgets the player and can't find them again for `ticks`.
pub fn blind(host: &mut dyn ServerHost, e: EntityRef, player: PlayerRef, ticks: i64) {
    let Some(mob) = host.mob(e) else {
        return;
    };
    let until = now() + ticks;
    let mut all = BLIND.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(id, who, at)| *at > now() && (*id, *who) != (e.id(), player.uuid()));
    all.push((e.id(), player.uuid(), until));
    drop(all);
    mob.set_target(host, None);
}

/// A mob is about to pick a target: not one it can't see.
pub fn change_target(host: &dyn Host, event: &mut LivingChangeTargetEvent<'_>) -> Flow {
    let Some(target) = *event.new_target else {
        return Flow::Continue;
    };
    let (mob, at) = (event.mob.entity().id(), now());
    let all = BLIND.lock().unwrap_or_else(|e| e.into_inner());
    let hidden = |who: u128| host.player(who).is_some_and(|p| p.entity() == target.entity());
    if all.iter().any(|(id, who, until)| *id == mob && *until > at && hidden(*who)) {
        return Flow::Cancel;
    }
    Flow::Continue
}

/// The Broadcast Storm, twice a second: round and round, into everything near.
pub fn whirl(host: &mut dyn ServerHost, level: LevelRef, player: PlayerRef) {
    let Some(held) = held_of(&*host, player, Line::PatchCable).filter(Held::powered) else {
        return;
    };
    let body = player.entity();
    let Some(at) = body.bounding_box(&*host).map(middle) else {
        return;
    };
    let range = WHIRL_RANGE + if held.gear.has(gear::EXTENSION_CORD) { 1.5 } else { 0.0 };
    let near = level.entities_in(&*host, at.map(|n| n - range), at.map(|n| n + range)).unwrap_or_default();
    let base = gear_item::attack_damage(&*host, player);
    let mut hits = 0;
    for e in near {
        let Some(there) = e.bounding_box(&*host).map(middle).filter(|p| dist(*p, at) <= range) else {
            continue;
        };
        let Some(kind) = enemy(&*host, player, e) else {
            continue;
        };
        hits += 1;
        let amount = base * WHIRL_SHARE * held.gear.hit_factor(&kind, now());
        gear_item::as_ours(|| e.hurt(host, "minecraft:player_attack", amount, Some(body), Some(body)));
        // Along with it, and a little inward.
        let hold = host.living(e).and_then(|l| l.attribute_value(&*host, "minecraft:knockback_resistance")).unwrap_or(0.0);
        let out = unit([there[0] - at[0], 0.0, there[2] - at[2]]);
        let round = cross([0.0, 1.0, 0.0], out);
        throw(host, e, add(add([0.0, 0.2, 0.0], round, 0.45), out, -0.12).map(|v| v * (1.0 - hold).clamp(0.0, 1.0)));
    }
    for _ in 0..1 + hits / 3 {
        happened(player, Line::PatchCable, What::Used { wear: u32::from(hits > 0) });
    }
    show(host, level, body, &held, vec![vec![[range, 0.0, 0.0]]], Vec::new(), WHIRL);
    sound(host, player, "minecraft:entity.player.attack.sweep", 0.6, 0.6);
}

// --- the Uplink ------------------------------------------------------------------------------------------

/// Where an Uplink would land: a mob it meets, or the first thing that's solid.
fn landing(host: &dyn Host, player: PlayerRef, held: &Held) -> Option<P> {
    if !held.forked(gear::UPLINK) || held.gear.charge < UPLINK_COST {
        return None;
    }
    let body = player.entity();
    let (eye, look, level) = (body.eye_position(host)?, body.view_vector(host)?, player.level(host)?);
    let far = held.gear.reach(held.kind) + UPLINK_FURTHER;
    let hit = level.clip(host, eye, add(eye, look, far), ClipBlock::Collider, ClipFluid::None).filter(|h| !h.miss)?;
    Some(hit.location)
}

pub fn can_link(host: &dyn ClientHost, me: PlayerRef, held: &Held) -> bool {
    landing(host, me, held).is_some()
}

/// A right click with the Uplink: the cable holds on to where it lands, and pulls its player there.
pub fn used(host: &mut dyn ServerHost, player: PlayerRef, held: &Held) -> Option<InteractionResult> {
    let to = landing(&*host, player, held)?;
    let body = player.entity();
    let (from, level) = (body.position(&*host)?, player.level(&*host)?);
    let way = [to[0] - from[0], to[1] + 0.4 - from[1], to[2] - from[2]];
    let velocity = flight(way, body.on_ground(&*host) == Some(true));
    change(host, player, Line::PatchCable, |g, _| {
        g.charge -= UPLINK_COST;
        g.detach_at = now();
        true
    });
    player.set_velocity(host, velocity);
    body.reset_fall_distance(host);
    let group = host.item_cooldown_group(&held.stack);
    player.set_item_cooldown(host, &group, UPLINK_COOLDOWN);
    show(host, level, body, held, vec![vec![to]], Vec::new(), LINK);
    level.play_sound(host, "minecraft:block.chain.place", to, SoundSource::Players, 0.8, 1.3);
    sound(host, player, "minecraft:entity.fishing_bobber.retrieve", 0.8, 0.6);
    Some(InteractionResult::Consume)
}

// --- what it looks like ----------------------------------------------------------------------------------

const STRIKE: i32 = 0;
const LINK: i32 = 1;
const WHIRL: i32 = 2;

/// A strike, for the clients that see it.
#[derive(Clone, Debug, PartialEq, PayloadCodec)]
pub struct Crack {
    /// The player's entity.
    by: i32,
    version: i32,
    /// [`STRIKE`], [`LINK`] or [`WHIRL`].
    what: i32,
    /// The points each cable goes through after the hand, three numbers a point. For a whirl, how far round it goes.
    lines: Vec<Vec<f64>>,
    /// Lightning: six numbers a bolt.
    arcs: Vec<f64>,
}

fn show(host: &mut dyn ServerHost, level: LevelRef, by: EntityRef, held: &Held, lines: Vec<Vec<P>>, arcs: Vec<[P; 2]>, what: i32) {
    let Some(at) = by.position(&*host) else {
        return;
    };
    let crack = Crack {
        by: by.id() as i32,
        version: i32::from(if held.powered() { held.kind.v } else { 1 }),
        what,
        lines: lines.into_iter().map(|l| l.into_iter().flatten().collect()).collect(),
        arcs: arcs.into_iter().flatten().flatten().collect(),
    };
    let Some(token) = TO_CLIENT.get() else {
        return;
    };
    for player in level.online_players(&*host).unwrap_or_default() {
        if player.entity().position(&*host).is_some_and(|p| dist(p, at) < 64.0) {
            let _ = token.send(host, player, &crack);
        }
    }
}

static SEEN: Mutex<Vec<(Crack, Instant)>> = Mutex::new(Vec::new());

fn on_crack(value: Crack, _cx: &mut dyn IPayloadContext) -> Result<(), String> {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    // One whirl turns into the next.
    if value.what == WHIRL
        && let Some((_, at)) = seen.iter_mut().find(|(c, _)| c.what == WHIRL && c.by == value.by)
    {
        *at = Instant::now();
        return Ok(());
    }
    if seen.len() > 64 {
        seen.remove(0);
    }
    seen.push((value, Instant::now()));
    Ok(())
}

/// How many ticks each kind is seen for.
fn life(what: i32) -> f32 {
    match what {
        LINK => 12.0,
        WHIRL => WHIRL_TICKS as f32 + 3.0,
        _ => 7.0,
    }
}

/// How much of its length is out, `t` ticks in: it snaps out, holds and comes back.
fn extended(what: i32, t: f32) -> f32 {
    let (out, hold, life) = (1.5, if what == LINK { 8.0 } else { 3.0 }, life(what));
    match t {
        t if t < out => t / out,
        t if t < hold => 1.0,
        t => ((life - t) / (life - hold)).max(0.0),
    }
}

/// The colours of a cable: a network cupboard's for the nine tails.
fn colours(version: i32, line: usize) -> (u32, u32, f64) {
    const TAIL: [(u32, u32); 9] = [
        (0xFFE8A33A, 0xFFB8741C), (0xFF4A86E0, 0xFF2A58A8), (0xFF58C070, 0xFF2F8848), (0xFFE05A4A, 0xFFA03426),
        (0xFFD8D8DC, 0xFF96969E), (0xFFB070E0, 0xFF7A42A8), (0xFFE8D850, 0xFFB0A028), (0xFF50C8C0, 0xFF2A8C86),
        (0xFF6A6E78, 0xFF44474E),
    ];
    match version {
        1 => (0xFF3C78DC, 0xFF234E9C, 0.085),
        2 => {
            let (light, dark) = TAIL[line % TAIL.len()];
            (light, dark, if line == 0 { 0.085 } else { 0.06 })
        }
        _ => (0xFFF4FCFF, 0x605AD0FF, 0.05),
    }
}

/// A strip along `points` that faces the camera, narrowing to its end.
fn ribbon(out: &mut Vec<WorldQuad>, points: &[P], camera: P, width: f64, colour: u32) {
    let side = |i: usize| {
        let (a, b) = (points[i.saturating_sub(1)], points[(i + 1).min(points.len() - 1)]);
        unit(cross(add(b, a, -1.0), add(camera, points[i], -1.0)))
    };
    let half = |i: usize| width * (1.0 - 0.6 * i as f64 / points.len() as f64) / 2.0;
    for i in 0..points.len().saturating_sub(1) {
        let (a, b, s, t) = (points[i], points[i + 1], side(i), side(i + 1));
        let corners = [add(a, s, half(i)), add(a, s, -half(i)), add(b, t, -half(i + 1)), add(b, t, half(i + 1))];
        // Seen from both sides.
        let [p, q, r, u] = corners;
        out.push(WorldQuad::new(corners, colour, WorldDepth::Tested));
        out.push(WorldQuad::new([q, p, u, r], colour, WorldDepth::Tested));
    }
}

/// `n` points along a way, up to `share` of its length, waving the less the longer it's been.
fn wave(way: &[P], share: f64, n: usize, t: f64, sway: f64) -> Vec<P> {
    let lengths: Vec<f64> = way.windows(2).map(|w| dist(w[0], w[1])).collect();
    let total: f64 = lengths.iter().sum();
    let mut out = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let s = i as f64 / n as f64;
        let mut left = s * share * total;
        let mut leg = 0;
        while leg + 1 < lengths.len() && left > lengths[leg] {
            left -= lengths[leg];
            leg += 1;
        }
        let along = unit(add(way[leg + 1], way[leg], -1.0));
        let right = unit(cross(along, [0.02, 1.0, 0.01]));
        let up = cross(right, along);
        // Still at both ends, where the hand and the target are.
        let swing = sway * (s * std::f64::consts::PI).sin();
        let turn = s * 7.5 - t * 1.7;
        let at = add(way[leg], along, left);
        out.push(add(add(at, right, turn.sin() * swing), up, turn.cos() * swing * 0.6));
    }
    out
}

/// Lightning between two points, different every few hundredths of a second.
fn bolt(a: P, b: P, seed: u64) -> Vec<P> {
    let mut r = seed | 1;
    let mut next = || {
        r ^= r << 13;
        r ^= r >> 7;
        r ^= r << 17;
        (r % 1000) as f64 / 1000.0 - 0.5
    };
    let n = 7;
    (0..=n)
        .map(|i| {
            let k = i as f64 / f64::from(n);
            let at = add(a, add(b, a, -1.0), k);
            let loose = if i == 0 || i == n { 0.0 } else { 0.5 };
            [at[0] + next() * loose, at[1] + next() * loose, at[2] + next() * loose]
        })
        .collect()
}

/// Where the player's cable hand is: beside the view for this client's own eyes, at their side for everyone else's.
fn hand(host: &dyn ClientHost, by: EntityRef, camera: P) -> Option<P> {
    let me = host.local_player()?.entity() == by;
    let own = me && host.camera_type().is_first_person();
    let look = by.view_vector(host).unwrap_or([0.0, 0.0, 1.0]);
    let right = unit(cross(look, [0.0, 1.0, 0.0]));
    let side = if me && host.gui_options().main_hand_left { -1.0 } else { 1.0 };
    if own {
        let up = cross(right, look);
        // Just off the screen's corner, where the swinging hand is.
        return Some(add(add(add(camera, look, 0.6), right, 0.5 * side), up, -0.46));
    }
    let feet = by.position(host)?;
    let flat = unit([look[0], 0.0, look[2]]);
    Some(add(add(add(feet, [0.0, 1.15, 0.0], 1.0), right, 0.36 * side), flat, 0.45))
}

/// Draws the cables that are out.
pub fn draw(host: &dyn ClientHost, event: &mut SubmitCustomGeometryEvent<'_>) {
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if seen.is_empty() {
        return;
    }
    let age = |at: &Instant| at.elapsed().as_secs_f32() * 20.0;
    seen.retain(|(c, at)| age(at) < life(c.what));
    let camera = event.view.camera;
    let mut quads = Vec::new();
    for (crack, at) in seen.iter() {
        let Some(by) = host.entity(crack.by as u32) else {
            continue;
        };
        let t = age(at);
        let Some(from) = hand(host, by, camera) else {
            continue;
        };
        let out = f64::from(extended(crack.what, t));
        let strip = |quads: &mut Vec<WorldQuad>, points: &[P], line: usize| {
            let (light, dark, width) = colours(crack.version, line);
            if crack.version >= 3 {
                // Light in a fiber: a thin white core in a glow.
                ribbon(quads, points, camera, width * 3.0, dark);
                ribbon(quads, points, camera, width, light);
            } else {
                ribbon(quads, points, camera, width, dark);
                ribbon(quads, points, camera, width * 0.55, light);
            }
        };
        if crack.what == WHIRL {
            let range = crack.lines.first().and_then(|l| l.first().copied()).unwrap_or(WHIRL_RANGE);
            let Some(feet) = by.position(host) else { continue };
            let turn = f64::from(event.view.game_time.rem_euclid(1200) as f32 + event.view.partial_tick) * 0.85;
            for arm in 0..3 {
                let points: Vec<P> = (0..=22)
                    .map(|i| {
                        let s = f64::from(i) / 22.0;
                        let a = turn + arm as f64 * 2.094 - s * 1.5;
                        let r = 0.5 + s * (range - 0.5);
                        [feet[0] + a.cos() * r, feet[1] + 1.1 + (a * 2.0).sin() * 0.25 * s, feet[2] + a.sin() * r]
                    })
                    .collect();
                strip(&mut quads, &points, arm);
            }
            continue;
        }
        for (i, line) in crack.lines.iter().enumerate() {
            let mut way = vec![from];
            way.extend(line.chunks_exact(3).map(|p| [p[0], p[1], p[2]]));
            if way.len() < 2 {
                continue;
            }
            let sway = (0.38 + 0.12 * (i % 3) as f64) * f64::from(1.0 - (t / life(crack.what)).min(1.0));
            let points = wave(&way, out, if i == 0 { 36 } else { 24 }, f64::from(t) + i as f64, sway);
            strip(&mut quads, &points, i);
        }
        if t < 5.0 {
            for (i, arc) in crack.arcs.chunks_exact(6).enumerate() {
                let p = |k: usize| [arc[k], arc[k + 1], arc[k + 2]];
                let seed = (t as u64 + 3).wrapping_mul(7919).wrapping_add(i as u64 * 104_729);
                let points = bolt(p(0), p(3), seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
                ribbon(&mut quads, &points, camera, 0.16, 0x5060B0FF);
                ribbon(&mut quads, &points, camera, 0.05, 0xFFE8F6FF);
            }
        }
    }
    drop(seen);
    for batch in quads.chunks(512) {
        let _ = event.draw.quads(batch);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_snaps_out_holds_and_comes_back() {
        for what in [STRIKE, LINK] {
            assert_eq!(extended(what, 0.0), 0.0);
            assert_eq!(extended(what, 2.0), 1.0);
            assert_eq!(extended(what, life(what)), 0.0);
        }
        assert!(extended(LINK, 7.0) > extended(STRIKE, 6.0));
    }

    #[test]
    fn a_cable_ends_where_its_way_does() {
        let way = [[0.0, 0.0, 0.0], [4.0, 0.0, 0.0], [4.0, 0.0, 3.0]];
        let points = wave(&way, 1.0, 20, 3.0, 0.4);
        assert_eq!(points.len(), 21);
        assert!(dist(points[0], way[0]) < 1e-6 && dist(points[20], way[2]) < 1e-6);
        // Half way out it's still on the first leg.
        assert!(dist(wave(&way, 0.5, 20, 3.0, 0.4)[20], [3.5, 0.0, 0.0]) < 1e-6);
        let mut quads = Vec::new();
        ribbon(&mut quads, &points, [2.0, 5.0, 2.0], 0.1, 0xFFFFFFFF);
        assert!(quads.iter().flat_map(|q| q.corners).flatten().all(f64::is_finite));
    }

    #[test]
    fn a_pull_lands_where_it_should() {
        for (far, high) in [(2.0, 0.0), (5.0, 0.0), (9.0, 2.0), (16.0, 0.0), (12.0, -4.0)] {
            for grounded in [false, true] {
            let [mut x, mut y] = [0.0, 0.0];
            let [mut vx, mut vy, _] = flight([far, high, 0.0], grounded);
            // As the game moves things, down to the height it should end at.
            let mut down = false;
            for tick in 0..80 {
                x += vx;
                y += vy;
                if y <= high + 1e-6 && vy < 0.0 {
                    (y, down) = (high, true);
                }
                vx *= if down || (grounded && tick == 0) { 0.546 } else { 0.91 };
                vy = if down { 0.0 } else { (vy - 0.08) * 0.98 };
            }
            assert!(down && (x - far).abs() < 0.6, "{far} blocks and {high} up came out as {x}");
            }
        }
        // Up a cliff it's still rising as it gets there.
        let [vx, vy, _] = flight([6.0, 12.0, 0.0], false);
        assert!(vx > 0.4 && vy < 2.5);
    }

    #[test]
    fn lines_know_what_they_pass() {
        assert!((off_line([2.0, 1.0, 0.0], [0.0; 3], [4.0, 0.0, 0.0]) - 1.0).abs() < 1e-9);
        assert!((off_line([6.0, 0.0, 0.0], [0.0; 3], [4.0, 0.0, 0.0]) - 2.0).abs() < 1e-9);
    }
}
