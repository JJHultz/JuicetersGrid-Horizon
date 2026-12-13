//! Detached Process: a Core Switchblade's two blades fly off and work beside their player for ten seconds. They go
//! for hostile mobs near the player first. With none about, they dig on at whatever the player last dug: the same
//! block, in reach, with air next to it.
//!
//! Each blade is an item display the server moves every tick; clients ease between its places. One that outlives
//! its job (the game stopped in the middle) is cleared away by its tag.

use std::sync::Mutex;

use mod_api::{Compound, EntityRef, HostBlockStates, LevelRef, PlayerRef, ServerHost, Tag};

use crate::gear::{self, Kind, Line};
use crate::gear_item::{self, held_of};
use crate::util::MOD;

/// Only version 3 has them.
const CORE: Kind = Kind::new(Line::Switchblade, 3);
const DISPLAY: &str = "minecraft:item_display";
const TAG: &str = "juicetersgrid.detached_blade";
/// How far from their player they look for mobs, and for blocks.
const FIGHT_RANGE: f64 = 8.0;
const DIG_RANGE: i32 = 4;
/// Blocks a tick, and how close is close enough to strike.
const SPEED: f64 = 0.9;
const REACH: f64 = 1.1;
const HIT_TICKS: i64 = 10;
/// A blade is half the weapon.
const SHARE: f32 = 0.5;

struct Blade {
    entity: u32,
    pos: [f64; 3],
    aim: [f32; 2],
    mob: Option<u32>,
    block: Option<[i32; 3]>,
    /// When it may strike, or when its block gives way.
    ready: i64,
}

struct Job {
    player: u128,
    level: LevelRef,
    until: i64,
    blades: [Blade; 2],
    /// What the player last dug, for the blades to go on with.
    dig: Option<(String, [i32; 3])>,
}

static JOBS: Mutex<Vec<Job>> = Mutex::new(Vec::new());
/// Players who asked for their blades to go, until their level ticks.
static CALLS: Mutex<Vec<u128>> = Mutex::new(Vec::new());

fn jobs<T>(f: impl FnOnce(&mut Vec<Job>) -> T) -> T {
    f(&mut JOBS.lock().unwrap_or_else(|e| e.into_inner()))
}

pub fn forget_all() {
    jobs(Vec::clear);
}

/// The player dug a block themselves: their blades, if they're out, take that as the job.
pub fn dug(player: u128, block: &str, pos: [i32; 3]) {
    jobs(|jobs| {
        if let Some(job) = jobs.iter_mut().find(|j| j.player == player) {
            job.dig = Some((block.to_owned(), pos));
            for blade in &mut job.blades {
                blade.block = None;
            }
        }
    });
}

/// The player pressed the key. The blades are let go in their level's own tick: entities can only be made there.
pub fn start(player: PlayerRef) {
    CALLS.lock().unwrap_or_else(|e| e.into_inner()).push(player.uuid());
}

fn let_go(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(held) = held_of(&*host, player, Line::Switchblade) else {
        return;
    };
    if held.kind.v < 3 || !held.gear.has(gear::DETACHED) || held.gear.detached {
        return;
    }
    let now = gear_item::now();
    let ready = held.gear.detach_at + gear::DETACH_TICKS + gear::DETACH_COOLDOWN;
    if now < ready {
        return gear_item::say_wait(host, player, gear_item::patch_name(gear::DETACHED), ready - now);
    }
    if held.shut_down() || held.gear.charge < gear::DETACH_COST {
        return gear_item::say(host, player, "no_charge", vec![], "red");
    }
    let body = player.entity();
    let (Some(level), Some(eye), Some(look)) =
        (player.level(&*host), body.eye_position(&*host), body.view_vector(&*host))
    else {
        return;
    };
    let Some(dimension) = level.dimension().id(&*host) else {
        return;
    };
    let mut blades = Vec::new();
    for side in [1.0, -1.0] {
        let pos = beside(eye, look, side);
        let Some(entity) = host.summon(&dimension, DISPLAY, pos, display(side)) else {
            break;
        };
        blades.push(Blade { entity, pos, aim: aim(look), mob: None, block: None, ready: now });
    }
    let Ok(blades) = <[Blade; 2]>::try_from(blades).map_err(|some| {
        for blade in some {
            discard(host, blade.entity);
        }
    }) else {
        return;
    };
    jobs(|jobs| jobs.push(Job { player: player.uuid(), level, until: now + gear::DETACH_TICKS, blades, dig: None }));
    gear_item::change(host, player, Line::Switchblade, |g, _| {
        g.charge -= gear::DETACH_COST;
        g.detached = true;
        g.detach_at = now;
        true
    });
    gear_item::say(host, player, "detach", vec![], "green");
    gear_item::sound(host, player, "minecraft:item.trident.throw", 0.8, 1.6);
}

// --- the blades as entities ------------------------------------------------------------------------------

/// The item display for a blade (`side` 1 right, -1 left), its point forward.
fn display(side: f64) -> Compound {
    const SCALE: f32 = 1.6;
    /// Degrees its outer edge is raised, so it's seen from behind and from above.
    const ROLL: f32 = 50.0;
    let floats = |v: &[f32]| Tag::List(v.iter().map(|n| Tag::Float(n.to_bits())).collect());
    let table = |entries: Vec<(&str, Tag)>| {
        let mut c = Compound::new();
        for (key, tag) in entries {
            c.insert(key.into(), tag);
        }
        c
    };
    let model = format!("{MOD}:core_blade_{}", if side > 0.0 { "r" } else { "l" });
    // Lying down, point forward; then rolled. The blade's middle is off its model's middle, so it's moved back by
    // that much (pixels), turned the same way.
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let (s, c) = ((side as f32 * ROLL).to_radians() / 2.0).sin_cos();
    let turn = [-half * c, -half * s, half * s, half * c];
    let (s, c) = (side as f32 * ROLL).to_radians().sin_cos();
    let off = [2.5 * side as f32 * c, 2.5 * side as f32 * s, 1.0].map(|n| n * SCALE / 16.0);
    table(vec![
        ("Tags", Tag::List(vec![Tag::String(TAG.into())])),
        (
            "item",
            Tag::Compound(table(vec![
                ("id", Tag::String(format!("{MOD}:core_switchblade").as_str().into())),
                ("count", Tag::Int(1)),
                ("components", Tag::Compound(table(vec![("minecraft:item_model", Tag::String(model.as_str().into()))]))),
            ])),
        ),
        ("item_display", Tag::String("none".into())),
        ("teleport_duration", Tag::Int(2)),
        ("brightness", Tag::Compound(table(vec![("sky", Tag::Int(15)), ("block", Tag::Int(12))]))),
        (
            "transformation",
            Tag::Compound(table(vec![
                ("translation", floats(&off)),
                ("left_rotation", floats(&turn)),
                ("right_rotation", floats(&[0.0, 0.0, 0.0, 1.0])),
                ("scale", floats(&[SCALE; 3])),
            ])),
        ),
    ])
}

fn discard(host: &mut dyn ServerHost, entity: u32) {
    if let Some(e) = host.entity(entity).filter(|e| is_blade(&*host, *e)) {
        e.discard(host);
    }
}

fn is_blade(host: &dyn ServerHost, e: EntityRef) -> bool {
    e.kind(host).is_some_and(|k| k.id(host) == DISPLAY) && e.tags(host).is_some_and(|tags| tags.iter().any(|t| t == TAG))
}

// --- geometry --------------------------------------------------------------------------------------------

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [0, 1, 2].map(|i| a[i] - b[i])
}

fn length(v: [f64; 3]) -> f64 {
    v.iter().map(|n| n * n).sum::<f64>().sqrt()
}

/// Yaw and pitch, in degrees, of a direction.
fn aim([x, y, z]: [f64; 3]) -> [f32; 2] {
    let flat = (x * x + z * z).sqrt();
    [(-x).atan2(z).to_degrees() as f32, (-y).atan2(flat).to_degrees() as f32]
}

/// Where a blade waits: over the player's shoulder, a little ahead.
fn beside(eye: [f64; 3], look: [f64; 3], side: f64) -> [f64; 3] {
    let flat = (look[0] * look[0] + look[2] * look[2]).sqrt().max(1e-6);
    let (fx, fz) = (look[0] / flat, look[2] / flat);
    [eye[0] + fx * 0.5 - fz * side * 0.9, eye[1] + 0.1, eye[2] + fz * 0.5 + fx * side * 0.9]
}

/// A step from `at` towards `goal`, slowing as it gets there.
fn step(at: [f64; 3], goal: [f64; 3]) -> [f64; 3] {
    let way = sub(goal, at);
    let far = length(way);
    if far < 1e-6 {
        return goal;
    }
    let go = (far * 0.5).min(SPEED) / far;
    [0, 1, 2].map(|i| at[i] + way[i] * go)
}

// --- their ten seconds -----------------------------------------------------------------------------------

pub fn tick(host: &mut dyn ServerHost, level: LevelRef, now: i64) {
    if now % 40 == 0 {
        clear_strays(host, level);
    }
    let calls = std::mem::take(&mut *CALLS.lock().unwrap_or_else(|e| e.into_inner()));
    for uuid in calls {
        match host.player(uuid) {
            Some(p) if p.level(&*host) == Some(level) => let_go(host, p),
            Some(p) => start(p),
            None => {}
        }
    }
    let here: Vec<Job> = jobs(|jobs| {
        let (here, rest) = std::mem::take(jobs).into_iter().partition(|j| j.level == level);
        *jobs = rest;
        here
    });
    for mut job in here {
        // A clock set back ends it too.
        let left = job.until - now;
        let on = (1..=gear::DETACH_TICKS).contains(&left);
        let player = host.player(job.player).filter(|p| {
            p.level(&*host) == Some(level) && host.living(p.entity()).and_then(|l| l.alive(&*host)) == Some(true)
        });
        let Some(player) = player.filter(|_| on) else {
            for blade in &job.blades {
                discard(host, blade.entity);
            }
            if let Some(player) = player {
                gear_item::sound(host, player, "minecraft:item.trident.return", 0.8, 1.6);
            }
            continue;
        };
        if work(host, &mut job, player, left, now) {
            jobs(|jobs| {
                // The player dug something while the blades did: that's the newer job.
                jobs.push(job);
            });
        }
    }
}

/// Blades nobody is flying any more.
fn clear_strays(host: &mut dyn ServerHost, level: LevelRef) {
    let flying: Vec<u32> = jobs(|jobs| jobs.iter().flat_map(|j| j.blades.iter().map(|b| b.entity)).collect());
    let mut strays = Vec::new();
    for player in host.players().server_players() {
        if player.level(&*host) != Some(level) {
            continue;
        }
        let Some(at) = player.entity().position(&*host) else {
            continue;
        };
        let near = level.entities_in(&*host, at.map(|n| n - 48.0), at.map(|n| n + 48.0)).unwrap_or_default();
        strays.extend(near.into_iter().filter(|e| !flying.contains(&e.id()) && is_blade(&*host, *e)));
    }
    for e in strays {
        e.discard(host);
    }
}

/// A hostile mob the blades may go for: alive, near the player and in their sight.
fn foes(host: &dyn ServerHost, level: LevelRef, eye: [f64; 3]) -> Vec<(u32, f64)> {
    let near = level.entities_in(host, eye.map(|n| n - FIGHT_RANGE), eye.map(|n| n + FIGHT_RANGE)).unwrap_or_default();
    let mut found: Vec<(u32, f64)> = near
        .into_iter()
        .filter(|e| e.kind(host).is_some_and(|k| host.entity_type_is_enemy(&k.id(host))))
        .filter(|e| host.living(*e).and_then(|l| l.alive(host)) == Some(true))
        .filter_map(|e| {
            let at = gear_item::middle(e.bounding_box(host)?);
            let far = length(sub(at, eye));
            (far <= FIGHT_RANGE && level.line_of_sight(host, eye, at) == Some(true)).then_some((e.id(), far))
        })
        .collect();
    found.sort_by(|a, b| a.1.total_cmp(&b.1));
    found
}

/// The nearest block to `from` like the one being dug, that a blade can get at and nobody is standing on.
fn next_block(host: &dyn ServerHost, level: LevelRef, name: &str, from: [f64; 3], feet: [f64; 3], taken: Option<[i32; 3]>) -> Option<[i32; 3]> {
    let center = feet.map(|n| n.floor() as i32);
    let mut best: Option<([i32; 3], f64)> = None;
    for y in center[1] - 1..=center[1] + DIG_RANGE {
        for x in center[0] - DIG_RANGE..=center[0] + DIG_RANGE {
            for z in center[2] - DIG_RANGE..=center[2] + DIG_RANGE {
                let pos = [x, y, z];
                let under = y < center[1] && (x - center[0]).abs() <= 1 && (z - center[2]).abs() <= 1;
                let far = length(sub(pos.map(|n| f64::from(n) + 0.5), from));
                if under || Some(pos) == taken || best.is_some_and(|(_, d)| d <= far) {
                    continue;
                }
                if level.block(host, pos).is_some_and(|b| b.id(host) == name) && open_to_air(host, level, pos) {
                    best = Some((pos, far));
                }
            }
        }
    }
    best.map(|(pos, _)| pos)
}

fn open_to_air(host: &dyn ServerHost, level: LevelRef, [x, y, z]: [i32; 3]) -> bool {
    [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, -1, 0], [0, 0, 1], [0, 0, -1]].iter().any(|[a, b, c]| {
        level.block(host, [x + a, y + b, z + c]).is_some_and(|b| b.id(host).ends_with("air"))
    })
}

/// One tick of both blades. False when they've nothing to come back to.
fn work(host: &mut dyn ServerHost, job: &mut Job, player: PlayerRef, left: i64, now: i64) -> bool {
    let body = player.entity();
    let (Some(feet), Some(eye), Some(look)) =
        (body.position(&*host), body.eye_position(&*host), body.view_vector(&*host))
    else {
        return true;
    };
    // The gear they belong to; put away, they only fight.
    let hilt = held_of(&*host, player, Line::Switchblade).filter(|h| h.kind.v == 3 && h.gear.detached && !h.shut_down());
    let coming_home = left <= 8;
    let foes = if coming_home { Vec::new() } else { foes(&*host, job.level, eye) };
    for i in 0..2 {
        let side = if i == 0 { 1.0 } else { -1.0 };
        let other = &job.blades[1 - i];
        let (other_mob, other_block) = (other.mob, other.block);
        let blade = &mut job.blades[i];

        // One each while there are enough to go round.
        blade.mob = foes.iter().find(|(id, _)| Some(*id) != other_mob).or(foes.first()).map(|(id, _)| *id);
        let mut goal = beside(eye, look, side);
        let mut facing = look;
        if let Some((mob, at)) = blade.mob.and_then(|id| host.entity(id)).and_then(|e| {
            let [x, y, z] = gear_item::middle(e.bounding_box(&*host)?);
            Some((e, [x, y + 0.3, z]))
        }) {
            blade.block = None;
            let way = sub(at, blade.pos);
            facing = way;
            if now < blade.ready - HIT_TICKS / 2 {
                // Pulling back from the last thrust.
                let far = length(way).max(1e-6);
                goal = [0, 1, 2].map(|k| at[k] - way[k] / far * 2.2);
            } else {
                // Its point in, not the whole blade.
                let far = length(way).max(1e-6);
                goal = [0, 1, 2].map(|k| at[k] - way[k] / far * 0.8);
            }
            if now >= blade.ready && length(way) <= REACH + 0.6 {
                blade.ready = now + HIT_TICKS;
                let (power, kind) = (
                    hilt.as_ref().map_or_else(|| CORE.version().hits[0][0], |h| h.gear.damage(CORE)),
                    mob.kind(&*host).map(|k| k.id(&*host)).unwrap_or_default(),
                );
                let learned = hilt.as_ref().is_some_and(|h| h.gear.is_habit(&format!("mob:{kind}")));
                let amount = power as f32 * SHARE * if learned { gear::HABIT_BONUS } else { 1.0 };
                gear_item::as_ours(|| {
                    mob.set_damage_cooldown_time(host, 0);
                    mob.hurt(host, "minecraft:player_attack", amount, Some(body), Some(body));
                });
                gear_item::sound(host, player, "minecraft:entity.player.attack.strong", 0.5, 1.6);
            }
        } else if let Some((name, last)) = job.dig.as_ref().filter(|_| hilt.is_some() && !coming_home) {
            let there = |pos: [i32; 3]| job.level.block(&*host, pos).is_some_and(|b| b.id(&*host) == *name);
            if blade.block.is_none_or(|pos| !there(pos)) {
                let from = if blade.block.is_some() { blade.pos } else { last.map(|n| f64::from(n) + 0.5) };
                blade.block = next_block(&*host, job.level, name, from, feet, other_block);
                blade.ready = i64::MAX;
            }
            if let Some(pos) = blade.block {
                let at = pos.map(|n| f64::from(n) + 0.5);
                facing = sub(at, blade.pos);
                goal = at;
                let near = length(facing) <= REACH + 0.5;
                if near && blade.ready == i64::MAX {
                    blade.ready = now + dig_ticks(&*host, job.level, pos, hilt.as_ref().map_or(0.0, |h| h.gear.dig_factor(CORE, name, now)));
                }
                if near {
                    // Short jabs at its face.
                    let back = if now % 4 < 2 { 1.0 } else { 0.7 };
                    let far = length(facing).max(1e-6);
                    goal = [0, 1, 2].map(|k| at[k] - facing[k] / far * back);
                }
                if near && now >= blade.ready {
                    blade.ready = i64::MAX;
                    let direct = hilt.as_ref().is_some_and(|h| h.gear.has(gear::DIRECT_MEMORY));
                    gear_item::break_for(host, player, pos, direct);
                }
            }
        }
        if coming_home {
            goal = [eye[0] + look[0] * 0.4, eye[1] - 0.4, eye[2] + look[2] * 0.4];
            facing = sub(goal, blade.pos);
        }
        // Left far behind (a teleport): it's simply there.
        blade.pos = if length(sub(goal, blade.pos)) > 24.0 { goal } else { step(blade.pos, goal) };
        if length(facing) > 0.05 {
            blade.aim = aim(facing);
        }
        let (pos, turn) = (blade.pos, blade.aim);
        if let Some(e) = host.entity(blade.entity) {
            e.teleport_to(host, pos, Some(turn));
        }
    }
    true
}

/// How long one blade takes over a block: half as fast as the whole tool.
fn dig_ticks(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3], factor: f32) -> i64 {
    let hard = level.block_state(host, pos).and_then(|s| host.block_states().destroy_speed(s)).unwrap_or(1.0);
    let speed = (CORE.first().mining * factor).max(0.5);
    ticks_for(hard, speed)
}

fn ticks_for(hardness: f32, speed: f32) -> i64 {
    if hardness < 0.0 {
        return i64::MAX / 2;
    }
    ((hardness * 30.0 / (speed * SHARE)).ceil() as i64).max(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blades_point_where_they_go() {
        assert_eq!(aim([0.0, 0.0, 1.0]), [0.0, 0.0]);
        assert_eq!(aim([-1.0, 0.0, 0.0]), [90.0, 0.0]);
        assert_eq!(aim([0.0, -1.0, 0.0])[1], 90.0);
    }

    #[test]
    fn one_waits_at_each_shoulder() {
        // Facing south (+z), the right hand is to the west (-x).
        let eye = [0.0, 65.6, 0.0];
        let right = beside(eye, [0.0, 0.0, 1.0], 1.0);
        let left = beside(eye, [0.0, 0.0, 1.0], -1.0);
        assert!(right[0] < -0.8 && left[0] > 0.8, "{right:?} {left:?}");
    }

    #[test]
    fn they_fly_no_faster_than_they_should() {
        let mut at = [0.0; 3];
        for _ in 0..40 {
            let next = step(at, [10.0, 0.0, 0.0]);
            assert!(length(sub(next, at)) <= SPEED + 1e-9);
            at = next;
        }
        assert!((at[0] - 10.0).abs() < 0.01);
    }

    #[test]
    fn a_blade_digs_at_half_speed_and_never_bedrock() {
        assert_eq!(ticks_for(1.5, 10.0), 9);
        assert_eq!(ticks_for(0.0, 10.0), 3);
        assert!(ticks_for(-1.0, 10.0) > 1_000_000);
    }
}
