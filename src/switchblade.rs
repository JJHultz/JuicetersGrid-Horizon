//! What only the Switchblade line does (docs/GEAR.md): the closed form's lunge, the open form's sweep and its Batch
//! Job, and which of the two it folds itself into. The rest is every line's, in [`crate::gear_item`].

use std::sync::OnceLock;

use mod_api::{
    ClientHost, CrosshairTarget, Flow, GetEnchantmentLevelEvent, Host, HostSide, Identifier,
    InteractionResult, LevelRef, ParticleKey, ParticleOptions, PlayerRef, Registrar, ServerHost, SweepAttackEvent,
};

use crate::gear::{self, Kind, Line};
use crate::gear_item::{self, Held, What, change, happened, held_of, middle, now, sound};

pub const PICKAXE: &str = "minecraft:mineable/pickaxe";

static SWEEP_PARTICLE: OnceLock<ParticleKey> = OnceLock::new();

pub fn register(registrar: &mut dyn Registrar) {
    let _ = SWEEP_PARTICLE.set(registrar.particle_key("minecraft:sweep_attack"));
}

// --- closed: the lunge -----------------------------------------------------------------------------------

/// Blade Server, closed: a step and a thrust.
fn lunge(host: &mut dyn ServerHost, player: PlayerRef, held: &Held) -> bool {
    let body = player.entity();
    let Some(look) = body.view_vector(&*host) else {
        return false;
    };
    let now = now();
    let paid = change(host, player, Line::Switchblade, |g, _| {
        g.charge = (g.charge - gear::LUNGE_COST).max(0);
        g.lunge_at = now;
        true
    });
    if !paid {
        return false;
    }
    let flat = (look[0] * look[0] + look[2] * look[2]).sqrt().max(0.2);
    let push = [look[0] / flat * 1.15, (look[1] * 0.6).clamp(-0.3, 0.45) + 0.18, look[2] / flat * 1.15];
    player.set_velocity(host, push);
    body.reset_fall_distance(host);
    let group = host.item_cooldown_group(&held.stack);
    player.set_item_cooldown(host, &group, gear::LUNGE_COOLDOWN);
    sound(host, player, "minecraft:item.trident.riptide_1", 0.5, 1.6);
    true
}

pub fn can_lunge(held: &Held, now: i64) -> bool {
    !held.gear.open() && held.forked(gear::BLADE_SERVER) && !held.gear.folding(now)
}

/// A right click: a closed Blade Server lunges.
pub fn used(host: &mut dyn ServerHost, player: PlayerRef, held: &Held) -> Option<InteractionResult> {
    // Not a swing: that would start the attack's cooldown over, and the thrust is meant to land hard.
    (can_lunge(held, now()) && lunge(host, player, held)).then_some(InteractionResult::Consume)
}

// --- open: the sweep -------------------------------------------------------------------------------------

/// A hit with it: open and fully charged, it sweeps once the tick is over.
pub fn attacked(host: &mut dyn ServerHost, player: PlayerRef, held: &Held, target: u32) {
    let charged = player.attack_strength_scale(&*host, 0.5).unwrap_or(0.0) > 0.9;
    if held.gear.open() && charged && !held.shut_down() && !held.gear.folding(now()) && !held.gear.detached {
        happened(player, Line::Switchblade, What::Sweep { target });
    }
}

/// The game's own sweep is off: closed it hits one thing, and open it does its own, wider one.
pub fn sweep_attack(host: HostSide, event: &mut SweepAttackEvent<'_>) {
    let ours = match host {
        HostSide::Server(host) => host.players().acting_player().is_some_and(|p| held_of(&*host, p, Line::Switchblade).is_some()),
        HostSide::Client(host) => host.local_player().is_some_and(|p| held_of(&*host, p, Line::Switchblade).is_some()),
    };
    if ours {
        event.sweeping = false;
    }
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

/// How far around the target an open Switchblade sweeps, and how far from the player it still reaches.
fn sweep_reach(wide: bool) -> (f64, f64) {
    if wide { (2.75, 4.5) } else { (1.75, 3.5) }
}

/// The open form's sweep: everything near the target and in front of the player.
pub fn sweep(host: &mut dyn ServerHost, level: LevelRef, player: PlayerRef, target: u32) {
    let Some(held) = held_of(&*host, player, Line::Switchblade) else {
        return;
    };
    let body = player.entity();
    let (Some(target), Some(eye), Some(look)) =
        (host.entity(target), body.position(&*host), body.view_vector(&*host))
    else {
        return;
    };
    let Some(around) = target.bounding_box(&*host).map(middle) else {
        return;
    };
    let wide = held.gear.has(gear::WIDE_ARC);
    let (radius, reach) = sweep_reach(wide);
    let min = [around[0] - radius, around[1] - 1.25, around[2] - radius];
    let max = [around[0] + radius, around[1] + 1.25, around[2] + radius];
    let mut caught = Vec::new();
    for e in level.entities_in(&*host, min, max).unwrap_or_default() {
        let Some(kind) = gear_item::fair_game(&*host, player, e).filter(|_| e != target) else {
            continue;
        };
        let Some(at) = e.position(&*host) else {
            continue;
        };
        let way = [at[0] - eye[0], at[2] - eye[2]];
        if dist2(at, eye) <= reach * reach && way[0] * look[0] + way[1] * look[2] > -0.2 {
            caught.push((e, kind));
        }
    }
    let grows = held.forked(gear::BLADE_SERVER);
    let growth = if grows { (gear::SWEEP_GROWTH * caught.len() as f32).min(gear::SWEEP_GROWTH_MAX) } else { 0.0 };
    let base = gear_item::attack_damage(&*host, player);
    let share = if wide { 1.0 } else { 0.5 };
    let now = now();
    gear_item::as_ours(|| {
        for (e, kind) in &caught {
            let amount = base * share * (1.0 + growth) * held.gear.hit_factor(kind, now);
            e.hurt(host, "minecraft:player_attack", amount, Some(body), Some(body));
        }
        // The one that was aimed at has had its hit; the crowd makes that one harder too.
        if growth > 0.0 {
            target.set_damage_cooldown_time(host, 0);
            target.hurt(host, "minecraft:player_attack", base * growth, Some(body), Some(body));
        }
    });
    let turn = if wide { 0.8 } else { 1.0 };
    sound(host, player, "minecraft:entity.player.attack.sweep", 1.0, turn);
    if let Some(key) = SWEEP_PARTICLE.get() {
        let options = ParticleOptions::simple(*key);
        let flat = (look[0] * look[0] + look[2] * look[2]).sqrt().max(1e-6);
        let ahead = [look[0] / flat, look[2] / flat];
        let sides: &[f64] = if wide { &[-1.0, 0.0, 1.0] } else { &[0.0] };
        for side in sides {
            let at = [
                eye[0] + ahead[0] * 1.2 - ahead[1] * side * 1.1,
                eye[1] + 1.0,
                eye[2] + ahead[1] * 1.2 + ahead[0] * side * 1.1,
            ];
            level.send_particles(host, &options, None, at, [0.0; 3], 0.0, 1);
        }
    }
}

// --- open: the Batch Job ----------------------------------------------------------------------------------

fn is_ore(host: &dyn Host, block: mod_api::BlockKey, id: &str) -> bool {
    host.block_in_tag(block, "c:ores") == Some(true) || id.ends_with("_ore") || id == "minecraft:ancient_debris"
}

/// A vein is one ore, in stone or in deepslate.
fn vein_name(id: &str) -> String {
    id.replace("deepslate_", "")
}

const VEIN_MAX: usize = 48;

/// The other blocks a Batch Job takes along with the one at `pos`, nearest first.
fn job(host: &dyn ServerHost, level: LevelRef, player: PlayerRef, pos: [i32; 3], mode: u8) -> Vec<[i32; 3]> {
    let Some(block) = level.block(host, pos) else {
        return Vec::new();
    };
    let id = block.id(host);
    if host.block_in_tag(block, PICKAXE) != Some(true) {
        return Vec::new();
    }
    if mode == gear::MODE_VEIN {
        if !is_ore(host, block, &id) {
            return Vec::new();
        }
        let name = vein_name(&id);
        let mut found = vec![pos];
        let mut next = 0;
        while next < found.len() && found.len() < VEIN_MAX {
            let [x, y, z] = found[next];
            next += 1;
            for (dx, dy, dz) in (-1..=1).flat_map(|a| (-1..=1).flat_map(move |b| (-1..=1).map(move |c| (a, b, c)))) {
                let p = [x + dx, y + dy, z + dz];
                if found.len() < VEIN_MAX
                    && !found.contains(&p)
                    && level.block(host, p).is_some_and(|b| vein_name(&b.id(host)) == name)
                {
                    found.push(p);
                }
            }
        }
        found.remove(0);
        return found;
    }
    gear_item::area(host, level, player, pos, PICKAXE)
}

/// A block is about to break: a Batch Job brings its neighbours, and Direct Memory Access sends what drops
/// straight to the player.
pub fn break_block(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, held: &Held, pos: [i32; 3]) -> Flow {
    let g = &held.gear;
    if g.detached {
        if let Some(block) = level.block(&*host, pos).filter(|b| host.block_in_tag(*b, PICKAXE) == Some(true)) {
            crate::detached::dug(player.uuid(), &block.id(&*host), pos);
        }
        return Flow::Continue;
    }
    if !g.open() || !held.powered() {
        return Flow::Continue;
    }
    let direct = g.has(gear::DIRECT_MEMORY);
    let alone = !held.forked(gear::BATCH_JOB)
        || g.mode == gear::MODE_SINGLE
        || player.entity().is_shift_key_down(&*host) == Some(true);
    let blocks = if alone { Vec::new() } else { job(&*host, level, player, pos, g.mode) };
    if blocks.is_empty() && !direct {
        return Flow::Continue;
    }
    gear_item::break_all(host, player, held, pos, blocks, direct);
    Flow::Cancel
}

/// Lossless / Lossy: Silk Touch or Fortune while it digs, without an enchantment.
pub fn enchantments(event: &mut GetEnchantmentLevelEvent<'_>, kind: Kind) {
    let gear = gear::read(event.stack, kind);
    if !gear.has(gear::LOSSLESS_LOSSY) || gear.loot == gear::LOOT_PLAIN || !gear.open() || !gear.powered(kind.v) {
        return;
    }
    let (Ok(silk), Ok(fortune)) = (Identifier::parse("minecraft:silk_touch"), Identifier::parse("minecraft:fortune")) else {
        return;
    };
    if gear.loot == gear::LOOT_LOSSLESS {
        event.enchantments.set(silk, 1);
        event.enchantments.set(fortune, 0);
    } else {
        let level = event.enchantments.level(&fortune).max(3);
        event.enchantments.set(silk, 0);
        event.enchantments.set(fortune, level);
    }
}

// --- which of the two ------------------------------------------------------------------------------------

/// The shape for what its player is looking at: open for rock being dug and for a crowd, closed for one enemy.
pub fn wanted(host: &dyn ClientHost, me: PlayerRef, target: &CrosshairTarget, attacking: bool) -> Option<u8> {
    match target {
        CrosshairTarget::Block { state, .. } => {
            (attacking && host.block_in_tag(state.block(), PICKAXE) == Some(true)).then_some(gear::OPEN)
        }
        CrosshairTarget::Entity { entity, .. } => gear_item::hostile(host, *entity).then(|| {
            let Some(at) = entity.position(host) else {
                return 0;
            };
            let (lo, hi) = (at.map(|v| v - 2.5), at.map(|v| v + 2.5));
            let near = me.level(host).and_then(|l| l.entities_in(host, lo, hi)).unwrap_or_default();
            u8::from(near.into_iter().filter(|e| gear_item::hostile(host, *e)).count() >= 3)
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ores_in_stone_and_deepslate_are_one_vein() {
        assert_eq!(vein_name("minecraft:deepslate_iron_ore"), vein_name("minecraft:iron_ore"));
        assert_ne!(vein_name("minecraft:gold_ore"), vein_name("minecraft:iron_ore"));
    }

    #[test]
    fn a_wide_arc_reaches_a_block_further() {
        let (near, far) = (sweep_reach(false), sweep_reach(true));
        assert_eq!((far.0 - near.0, far.1 - near.1), (1.0, 1.0));
    }
}
