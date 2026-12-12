//! Rack networks: the racks and power blocks joined by PoE Cable (or touching), and the power they share.
//!
//! The NeoForge mod ticked each network from whichever member ticked first. On Horizon a block entity is
//! out of the world during its own tick, so the split is:
//!
//! 1. each member's tick applies what the last solve decided for it (FE taken out, FE put in, the share of
//!    its demand that was paid), does its own work, and reports a snapshot here;
//! 2. at the end of the level's tick, [`solve`] finds the networks (a walk over cable and network blocks,
//!    cached until a member appears or goes, and redone every second for cable edits), pays each network's
//!    demand out of its sources as `GridNetwork.tick` did, and leaves each member its outcome.
//!
//! So power moves one tick after it is asked for; nothing else changes. Nothing here is saved: networks are
//! rebuilt from the blocks, as they always were.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};

use mod_api::{BlockKey, Host, LevelRef, ServerHost};

/// FE per tick one generator can push into one battery.
pub const MAX_CHARGE_PER_TICK: i64 = 2_000;
/// Networks larger than this stop growing (a safety valve against runaway cable fields).
pub const MAX_NODES: usize = 8192;
/// How often (ticks) a network is walked again even when its members didn't change: cable edits.
const REWALK_TICKS: u32 = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A rack: it asks for power.
    Rack,
    /// A generator or a battery: it gives power.
    Source,
}

/// What a member tells the network each tick.
#[derive(Clone, Copy, Debug)]
pub struct Snapshot {
    pub role: Role,
    // Sources
    pub energy: i64,
    pub capacity: i64,
    /// A battery's FE in or out per tick (0: no limit).
    pub rate: i64,
    /// 0 free power (sun, lava, GE), 1 fuel, 2 batteries: the order the network draws in.
    pub draw_order: u8,
    /// A battery: it takes spare FE from the generators.
    pub buffer: bool,
    /// FE it made this tick (the network's generation figure).
    pub made: i64,
    // Racks
    pub demand: i64,
    /// Cycles per tick, in tenths.
    pub compute10: i64,
    pub job_slots: i64,
    pub placed: i64,
    /// When the rack was made the network's parent (0: never).
    pub claim: i64,
}

impl Snapshot {
    pub fn source(energy: i64, capacity: i64, rate: i64, draw_order: u8, buffer: bool, made: i64) -> Snapshot {
        Snapshot {
            role: Role::Source,
            energy,
            capacity,
            rate,
            draw_order,
            buffer,
            made,
            demand: 0,
            compute10: 0,
            job_slots: 0,
            placed: 0,
            claim: 0,
        }
    }

    pub fn rack(demand: i64, compute10: i64, job_slots: i64, placed: i64, claim: i64) -> Snapshot {
        Snapshot {
            role: Role::Rack,
            energy: 0,
            capacity: 0,
            rate: 0,
            draw_order: 0,
            buffer: false,
            made: 0,
            demand,
            compute10,
            job_slots,
            placed,
            claim,
        }
    }
}

/// The whole network, as every member's screen shows it.
#[derive(Clone, Copy, Debug, Default)]
pub struct NetInfo {
    pub racks: i64,
    pub sources: i64,
    pub machines: i64,
    pub generation: i64,
    pub demand: i64,
    pub stored: i64,
    pub compute10: i64,
    pub job_slots: i64,
}

/// What the last solve decided for one member.
#[derive(Clone, Copy, Debug, Default)]
pub struct Outcome {
    /// FE the network took out of this source.
    pub extracted: i64,
    /// FE this battery took in.
    pub received: i64,
    /// The share of its demand the network paid (racks), 0 to 1.
    pub fraction: f32,
    /// This rack is the network's parent.
    pub parent: bool,
    pub net: NetInfo,
}

/// The blocks a network walk passes through: cable, and every network block (its two halves, the machines
/// that don't work yet). Filled once at registration.
#[derive(Default)]
pub struct NetworkBlocks {
    pub cable: Option<BlockKey>,
    /// Blocks that join a network, with whether each counts as a machine on the screens.
    pub members: HashMap<BlockKey, bool>,
}

static BLOCKS: OnceLock<NetworkBlocks> = OnceLock::new();

pub fn set_network_blocks(blocks: NetworkBlocks) {
    let _ = BLOCKS.set(blocks);
}

#[derive(Default)]
struct LevelGrid {
    /// This tick's reports.
    reports: HashMap<[i32; 3], Snapshot>,
    /// The last solve's outcomes, waiting for their members' next ticks.
    outcomes: HashMap<[i32; 3], Outcome>,
    /// The networks the last walk found, as lists of reporting members, with each network's machines.
    networks: Vec<(Vec<[i32; 3]>, i64)>,
    walked_for: Vec<[i32; 3]>,
    age: u32,
}

static GRID: OnceLock<Mutex<HashMap<LevelRef, LevelGrid>>> = OnceLock::new();

fn grid() -> std::sync::MutexGuard<'static, HashMap<LevelRef, LevelGrid>> {
    GRID.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A member's tick: what the last solve decided for it (taken, so it is applied once).
pub fn take_outcome(level: LevelRef, pos: [i32; 3]) -> Option<Outcome> {
    grid().get_mut(&level)?.outcomes.remove(&pos)
}

/// A member's tick: its numbers for this tick's solve.
pub fn report(level: LevelRef, pos: [i32; 3], snapshot: Snapshot) {
    grid().entry(level).or_default().reports.insert(pos, snapshot);
}

/// A world opened or closed: forget everything.
pub fn clear() {
    grid().clear();
}

/// The end of a level's tick: find the networks and pay their demand.
pub fn solve(host: &dyn ServerHost, level: LevelRef) {
    let mut all = grid();
    let Some(state) = all.get_mut(&level) else {
        return;
    };
    let reports = std::mem::take(&mut state.reports);
    state.outcomes.clear();
    if reports.is_empty() {
        state.networks.clear();
        state.walked_for.clear();
        return;
    }
    let mut members: Vec<[i32; 3]> = reports.keys().copied().collect();
    members.sort_unstable();
    state.age += 1;
    if members != state.walked_for || state.age >= REWALK_TICKS {
        state.networks = walk(host, level, &reports, &members);
        state.walked_for = members;
        state.age = 0;
    }
    for (network, machines) in &state.networks {
        let present: Vec<[i32; 3]> = network.iter().copied().filter(|pos| reports.contains_key(pos)).collect();
        for (pos, outcome) in pay(&present, &reports, *machines) {
            state.outcomes.insert(pos, outcome);
        }
    }
}

/// The networks among this tick's reporting members: a walk from each through every network block and
/// cable (as `GridNetworks.discover` walked `GridNode` blocks).
fn walk(
    host: &dyn ServerHost,
    level: LevelRef,
    reports: &HashMap<[i32; 3], Snapshot>,
    members: &[[i32; 3]],
) -> Vec<(Vec<[i32; 3]>, i64)> {
    let blocks = BLOCKS.get();
    let host: &dyn Host = host;
    let mut assigned: HashSet<[i32; 3]> = HashSet::new();
    let mut networks = Vec::new();
    for &start in members {
        if assigned.contains(&start) {
            continue;
        }
        let mut seen: HashSet<[i32; 3]> = HashSet::from([start]);
        let mut queue = VecDeque::from([start]);
        let mut found = Vec::new();
        let mut machines = 0;
        while let Some(pos) = queue.pop_front() {
            if reports.contains_key(&pos) {
                found.push(pos);
            }
            for next in crate::util::neighbours(pos) {
                if seen.len() >= MAX_NODES || seen.contains(&next) {
                    continue;
                }
                let joins = if reports.contains_key(&next) {
                    true
                } else if let Some(blocks) = blocks
                    && let Some(block) = level.block(host, next)
                {
                    if Some(block) == blocks.cable {
                        true
                    } else if let Some(&machine) = blocks.members.get(&block) {
                        if machine {
                            machines += 1;
                        }
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if joins {
                    seen.insert(next);
                    queue.push_back(next);
                }
            }
        }
        assigned.extend(found.iter().copied());
        networks.push((found, machines));
    }
    networks
}

/// One network's tick (`GridNetwork.tick`): the racks' demand paid from the sources, free power first, then
/// fuel, then batteries, fullest first within each; short on power, every rack runs at the same fraction.
/// Then the generators' spare FE flows into the batteries.
fn pay(members: &[[i32; 3]], reports: &HashMap<[i32; 3], Snapshot>, machines: i64) -> Vec<([i32; 3], Outcome)> {
    let demand: i64 = members.iter().map(|p| reports[p]).filter(|s| s.role == Role::Rack).map(|s| s.demand).sum();
    // What each source can give this tick, and what each has left as the network draws.
    let mut sources: Vec<([i32; 3], Snapshot)> =
        members.iter().map(|p| (*p, reports[p])).filter(|(_, s)| s.role == Role::Source).collect();
    sources.sort_by(|(pa, a), (pb, b)| {
        a.draw_order.cmp(&b.draw_order).then(b.energy.cmp(&a.energy)).then(pa.cmp(pb))
    });
    let offer = |s: &Snapshot| if s.rate > 0 { s.energy.min(s.rate) } else { s.energy };
    let available: i64 = sources.iter().map(|(_, s)| offer(s)).sum();
    let supplied = demand.min(available);
    let fraction = if demand > 0 { supplied as f32 / demand as f32 } else { 1.0 };

    let mut extracted: HashMap<[i32; 3], i64> = HashMap::new();
    let mut received: HashMap<[i32; 3], i64> = HashMap::new();
    let mut owed = supplied;
    for (pos, source) in &sources {
        if owed <= 0 {
            break;
        }
        let took = owed.min(offer(source));
        if took > 0 {
            *extracted.entry(*pos).or_default() += took;
            owed -= took;
        }
    }
    // Spare FE from the generators (not the batteries) charges the batteries, so solar can carry a
    // datacenter through the night.
    let buffers: Vec<([i32; 3], Snapshot)> = sources.iter().copied().filter(|(_, s)| s.buffer).collect();
    if !buffers.is_empty() {
        for (gen_pos, generator) in sources.iter().filter(|(_, s)| !s.buffer) {
            for (buf_pos, buffer) in &buffers {
                let left = generator.energy - extracted.get(gen_pos).copied().unwrap_or(0);
                if left <= 0 {
                    break;
                }
                let held = buffer.energy - extracted.get(buf_pos).copied().unwrap_or(0)
                    + received.get(buf_pos).copied().unwrap_or(0);
                let in_already = received.get(buf_pos).copied().unwrap_or(0);
                let rate_left = if buffer.rate > 0 { buffer.rate - in_already } else { i64::MAX };
                let took = left.min(MAX_CHARGE_PER_TICK).min(rate_left).min(buffer.capacity - held);
                if took > 0 {
                    *received.entry(*buf_pos).or_default() += took;
                    *extracted.entry(*gen_pos).or_default() += took;
                }
            }
        }
    }

    // The parent: the rack most recently made parent, else the earliest placed.
    let racks: Vec<([i32; 3], Snapshot)> =
        members.iter().map(|p| (*p, reports[p])).filter(|(_, s)| s.role == Role::Rack).collect();
    let parent = racks
        .iter()
        .filter(|(_, s)| s.claim > 0)
        .max_by(|(pa, a), (pb, b)| a.claim.cmp(&b.claim).then(pb.cmp(pa)))
        .or_else(|| racks.iter().min_by(|(pa, a), (pb, b)| a.placed.cmp(&b.placed).then(pa.cmp(pb))))
        .map(|(pos, _)| *pos);

    let compute10: i64 = racks.iter().map(|(_, s)| s.compute10).sum();
    let job_slots: i64 = racks.iter().map(|(_, s)| s.job_slots).sum();
    let generation: i64 = sources.iter().map(|(_, s)| s.made).sum();
    let stored: i64 = sources
        .iter()
        .map(|(p, s)| s.energy - extracted.get(p).copied().unwrap_or(0) + received.get(p).copied().unwrap_or(0))
        .sum();
    let net = NetInfo {
        racks: racks.len() as i64,
        sources: sources.len() as i64,
        machines,
        generation,
        demand,
        stored,
        compute10,
        job_slots,
    };
    members
        .iter()
        .map(|pos| {
            let outcome = Outcome {
                extracted: extracted.get(pos).copied().unwrap_or(0),
                received: received.get(pos).copied().unwrap_or(0),
                fraction,
                parent: parent == Some(*pos),
                net,
            };
            (*pos, outcome)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reports(list: &[([i32; 3], Snapshot)]) -> HashMap<[i32; 3], Snapshot> {
        list.iter().copied().collect()
    }

    #[test]
    fn a_short_network_pays_every_rack_the_same_fraction_and_drains_free_power_first() {
        let solar = [0, 0, 0];
        let battery = [1, 0, 0];
        let rack_a = [2, 0, 0];
        let rack_b = [3, 0, 0];
        let r = reports(&[
            (solar, Snapshot::source(10, 1000, 0, 0, false, 10)),
            (battery, Snapshot::source(20, 500_000, 2000, 2, true, 0)),
            (rack_a, Snapshot::rack(30, 0, 1, 1, 0)),
            (rack_b, Snapshot::rack(30, 0, 1, 2, 0)),
        ]);
        let out: HashMap<_, _> = pay(&[solar, battery, rack_a, rack_b], &r, 0).into_iter().collect();
        assert_eq!(out[&solar].extracted, 10);
        assert_eq!(out[&battery].extracted, 20);
        assert!((out[&rack_a].fraction - 0.5).abs() < 1e-6);
        assert!(out[&rack_a].parent && !out[&rack_b].parent);
        assert_eq!(out[&rack_a].net.demand, 60);
    }

    #[test]
    fn spare_generation_charges_batteries_up_to_the_limit() {
        let generator = [0, 0, 0];
        let battery = [1, 0, 0];
        let r = reports(&[
            (generator, Snapshot::source(20_000, 20_000, 0, 1, false, 40)),
            (battery, Snapshot::source(0, 500_000, 2000, 2, true, 0)),
        ]);
        let out: HashMap<_, _> = pay(&[generator, battery], &r, 0).into_iter().collect();
        assert_eq!(out[&battery].received, 2000);
        assert_eq!(out[&generator].extracted, 2000);
    }

    #[test]
    fn the_newest_claim_is_the_parent() {
        let a = [0, 0, 0];
        let b = [1, 0, 0];
        let r = reports(&[(a, Snapshot::rack(0, 0, 0, 1, 5)), (b, Snapshot::rack(0, 0, 0, 2, 9))]);
        let out: HashMap<_, _> = pay(&[a, b], &r, 0).into_iter().collect();
        assert!(out[&b].parent && !out[&a].parent);
    }
}
