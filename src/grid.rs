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
    /// A machine (a fabricator): it asks for power as a rack does, and has no compute.
    Machine,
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

    pub fn machine(demand: i64) -> Snapshot {
        Snapshot { role: Role::Machine, ..Snapshot::rack(demand, 0, 0, 0, 0) }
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
    /// Research data on the racks' drives and tapes, and what they hold, KB.
    pub data_kb: i64,
    pub capacity_kb: i64,
    /// Jobs that ran last tick, and jobs waiting for a unit.
    pub jobs_running: i64,
    pub jobs_waiting: i64,
    /// The network's research job, if it has one.
    pub research: Option<NetResearch>,
}

/// A network's research job, as its racks' screens show it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NetResearch {
    /// The rack it runs on.
    pub pos: [i32; 3],
    /// Its node's index in the tree.
    pub node: usize,
    pub owner: u128,
    pub permille: i32,
    /// Seconds left at last tick's rate; -1 while it waits for a unit (or, done, for its owner).
    pub eta: i32,
}

/// Something that wants the network's compute this tick (`JobHost`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JobRequest {
    /// Research (training), else machine work.
    pub research: bool,
    /// Runs after every other job, on a unit with nothing else (a Sim Card).
    pub background: bool,
    pub queued_at: i64,
    /// Wants compute now (a research job that is done waits for its owner instead).
    pub wants: bool,
    /// A research job: its node, owner, progress and cycles left.
    pub node: Option<usize>,
    pub owner: u128,
    pub permille: i32,
    pub left: f64,
}

/// One case of a Server Rack, as a compute unit sees it (`RackBlockEntity.CaseUnit`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CaseUnit {
    pub base: usize,
    pub compute: f32,
    pub gpu: f32,
    pub jobs: i64,
    pub role: u8,
}

/// What a rack tells the network beyond its power: its compute, its cases, its switch and its UPS.
#[derive(Clone, Debug, Default)]
pub struct RackReport {
    /// A Server Rack (false: a Terminal Cabinet).
    pub server: bool,
    pub compute: f32,
    pub gpu: f32,
    pub jobs: i64,
    pub cases: Vec<CaseUnit>,
    pub has_switch: bool,
    pub has_kvm: bool,
    pub link_as_one: bool,
    pub ports: usize,
    pub picks_ports: bool,
    pub picks: Vec<[i32; 3]>,
    pub rack_role: u8,
    pub placed: i64,
    /// FE its UPS modules can take this tick.
    pub ups_wants: i64,
    /// Research data on its drives and tapes, and what they hold, KB.
    pub stored_kb: i64,
    pub capacity_kb: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnitKind {
    /// Every Terminal Cabinet on the network.
    Terminals,
    /// One case of an unswitched Server Rack.
    Case,
    /// A switched Server Rack.
    Rack,
    /// Switched racks a KVM Drawer runs as one.
    Cluster,
}

/// A compute unit (`ComputeUnit`): what runs jobs together.
#[derive(Clone, Debug, PartialEq)]
pub struct UnitInfo {
    pub kind: UnitKind,
    pub racks: Vec<[i32; 3]>,
    pub base: i32,
    pub role: u8,
    pub compute: f32,
    pub gpu: f32,
    pub slots: i64,
}

/// Another rack, as a KVM Drawer's rows show it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinkedRack {
    pub pos: [i32; 3],
    pub compute: f32,
    pub gpu: f32,
    pub slots: i64,
    pub role: u8,
}

/// What the last solve worked out for one rack's switch and units.
#[derive(Clone, Debug, Default)]
pub struct RackNet {
    /// The other switched racks on the network, nearest by cable first, with the distance.
    pub candidates: Vec<([i32; 3], i32)>,
    /// What this rack's ports reach.
    pub links: Vec<[i32; 3]>,
    /// This rack's own unit when it is switched (a rack or a cluster).
    pub unit: Option<UnitInfo>,
    /// Every rack on the network, as the KVM rows show one.
    pub racks: Vec<LinkedRack>,
}

/// What the last solve decided for one member.
#[derive(Clone, Copy, Debug, Default)]
pub struct Outcome {
    /// FE the network took out of this source.
    pub extracted: i64,
    /// FE this battery took in.
    pub received: i64,
    /// FE this rack's UPS modules took in.
    pub ups_in: i64,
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

/// One network the walk found: its reporting members, its machines and every block it passes through.
#[derive(Default)]
struct Walked {
    members: Vec<[i32; 3]>,
    machines: i64,
    nodes: HashSet<[i32; 3]>,
    /// Cable distances from a rack, worked out when first asked, until the next walk.
    distances: HashMap<[i32; 3], HashMap<[i32; 3], i32>>,
}

#[derive(Default)]
struct LevelGrid {
    /// This tick's reports.
    reports: HashMap<[i32; 3], Snapshot>,
    racks: HashMap<[i32; 3], RackReport>,
    jobs: HashMap<[i32; 3], JobRequest>,
    /// Cycles each job got from its unit in the last solve, waiting for its next tick.
    job_cycles: HashMap<[i32; 3], f64>,
    /// The racks of each network of the last solve, parent first (`byParentFirst`).
    net_racks: Vec<Vec<[i32; 3]>>,
    /// The last solve's outcomes, waiting for their members' next ticks.
    outcomes: HashMap<[i32; 3], Outcome>,
    /// Each member's network as the last solve found it, kept for reads between solves.
    nets: HashMap<[i32; 3], NetInfo>,
    rack_outcomes: HashMap<[i32; 3], RackNet>,
    /// The networks the last walk found.
    networks: Vec<Walked>,
    /// The last solve's compute units, by network, and which network each member is in.
    units: Vec<Vec<UnitInfo>>,
    unit_net: HashMap<[i32; 3], usize>,
    walked_for: Vec<[i32; 3]>,
    age: u32,
}

static GRID: OnceLock<Mutex<HashMap<LevelRef, LevelGrid>>> = OnceLock::new();

fn grid() -> std::sync::MutexGuard<'static, HashMap<LevelRef, LevelGrid>> {
    GRID.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A member's tick: what the last solve decided for it (taken, so it is applied once).
/// The network of a member as the last solve found it (not taken: a screen's read).
pub fn net_at(level: LevelRef, pos: [i32; 3]) -> Option<NetInfo> {
    grid().get(&level)?.nets.get(&pos).copied()
}

pub fn take_outcome(level: LevelRef, pos: [i32; 3]) -> Option<Outcome> {
    grid().get_mut(&level)?.outcomes.remove(&pos)
}

/// A member's tick: its numbers for this tick's solve.
pub fn report(level: LevelRef, pos: [i32; 3], snapshot: Snapshot) {
    grid().entry(level).or_default().reports.insert(pos, snapshot);
}

/// A rack's tick: its compute, cases and switch for this tick's solve.
pub fn report_rack(level: LevelRef, pos: [i32; 3], rack: RackReport) {
    grid().entry(level).or_default().racks.insert(pos, rack);
}

/// A job's tick: it wants compute (`JobHost.wantsCompute`), or shows a job that waits.
pub fn report_job(level: LevelRef, pos: [i32; 3], job: JobRequest) {
    grid().entry(level).or_default().jobs.insert(pos, job);
}

/// A job's tick: the cycles its unit gave it in the last solve (taken, so they count once).
pub fn take_job_cycles(level: LevelRef, pos: [i32; 3]) -> f64 {
    grid().get_mut(&level).and_then(|g| g.job_cycles.remove(&pos)).unwrap_or(0.0)
}

/// The racks of the network a member is in, parent first, as the last solve found them.
pub fn network_racks(level: LevelRef, pos: [i32; 3]) -> Option<Vec<[i32; 3]>> {
    let all = grid();
    let state = all.get(&level)?;
    let net = *state.unit_net.get(&pos)?;
    state.net_racks.get(net).cloned()
}

/// A rack's tick: what the last solve worked out for its switch and units.
pub fn take_rack_outcome(level: LevelRef, pos: [i32; 3]) -> Option<RackNet> {
    grid().get_mut(&level)?.rack_outcomes.remove(&pos)
}

/// The compute units of the network a member is in (`/jg network units`).
pub fn units_at(level: LevelRef, pos: [i32; 3]) -> Option<Vec<UnitInfo>> {
    let all = grid();
    let state = all.get(&level)?;
    let net = *state.unit_net.get(&pos)?;
    state.units.get(net).cloned()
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
    let racks = std::mem::take(&mut state.racks);
    let jobs = std::mem::take(&mut state.jobs);
    state.outcomes.clear();
    state.nets.clear();
    state.rack_outcomes.clear();
    state.units.clear();
    state.unit_net.clear();
    state.net_racks.clear();
    state.job_cycles.clear();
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
    for network in &mut state.networks {
        let present: Vec<[i32; 3]> =
            network.members.iter().copied().filter(|pos| reports.contains_key(pos)).collect();
        let ups_wants: HashMap<[i32; 3], i64> =
            present.iter().filter_map(|p| racks.get(p).map(|r| (*p, r.ups_wants))).collect();
        let mut paid = pay(&present, &reports, network.machines, &ups_wants);

        // Compute units, switch links and what each rack's screens show of them.
        let net_racks: Vec<([i32; 3], &RackReport)> =
            present.iter().filter_map(|p| racks.get(p).map(|r| (*p, r))).collect();
        let mut candidates: HashMap<[i32; 3], Vec<([i32; 3], i32)>> = HashMap::new();
        for (pos, rack) in &net_racks {
            if rack.server && rack.has_switch {
                candidates.insert(*pos, switch_candidates(network, *pos, &net_racks));
            }
        }
        let links: HashMap<[i32; 3], Vec<[i32; 3]>> = net_racks
            .iter()
            .map(|(pos, rack)| (*pos, links_of(rack, candidates.get(pos).map_or(&[][..], |c| c.as_slice()))))
            .collect();
        let units = build_units(&net_racks, &links);
        let job_slots: i64 = units.iter().map(|u| u.slots).sum();
        let rows: Vec<LinkedRack> = net_racks
            .iter()
            .map(|(pos, rack)| {
                let unit = units.iter().find(|u| u.kind != UnitKind::Case && u.racks.contains(pos));
                LinkedRack {
                    pos: *pos,
                    compute: rack.compute + rack.gpu,
                    gpu: rack.gpu,
                    slots: unit.map_or(rack.jobs.max(1), |u| u.slots),
                    role: rack.rack_role,
                }
            })
            .collect();
        for (pos, rack) in &net_racks {
            let unit = if rack.server && rack.has_switch {
                units.iter().find(|u| matches!(u.kind, UnitKind::Rack | UnitKind::Cluster) && u.racks.contains(pos)).cloned()
            } else {
                None
            };
            state.rack_outcomes.insert(
                *pos,
                RackNet {
                    candidates: candidates.remove(pos).unwrap_or_default(),
                    links: links.get(pos).cloned().unwrap_or_default(),
                    unit,
                    racks: rows.clone(),
                },
            );
        }
        // Jobs: each to the unit where it runs fastest (`GridNetwork.runJobs`).
        let net_jobs: Vec<([i32; 3], JobRequest)> = jobs
            .iter()
            .filter(|(pos, _)| network.nodes.contains(*pos) || present.contains(*pos))
            .map(|(pos, job)| (*pos, *job))
            .collect();
        let ran = run_jobs(&units, &net_jobs);
        let research = net_jobs.iter().find_map(|(pos, job)| {
            let node = job.node?;
            let rate = ran.cycles.get(pos).copied().unwrap_or(0.0);
            let eta = if rate > 0.0 { (job.left / rate / 20.0).ceil().min(32767.0) as i32 } else { -1 };
            Some(NetResearch { pos: *pos, node, owner: job.owner, permille: job.permille, eta })
        });
        state.job_cycles.extend(ran.cycles.iter().map(|(p, c)| (*p, *c)));

        // Racks parent first, then by position (`byParentFirst`), and the data their drives hold.
        let parent = paid.iter().find(|(_, o)| o.parent).map(|(p, _)| *p);
        let mut order: Vec<[i32; 3]> = net_racks.iter().map(|(p, _)| *p).collect();
        order.sort_by_key(|p| (Some(*p) != parent, as_long(*p)));
        let data_kb: i64 = net_racks.iter().map(|(_, r)| r.stored_kb).sum();
        let capacity_kb: i64 = net_racks.iter().map(|(_, r)| r.capacity_kb).sum();

        let index = state.units.len();
        for pos in &present {
            state.unit_net.insert(*pos, index);
        }
        for (pos, _) in &net_jobs {
            state.unit_net.entry(*pos).or_insert(index);
        }
        state.units.push(units);
        state.net_racks.push(order);
        for (pos, outcome) in &mut paid {
            outcome.net.job_slots = job_slots;
            outcome.net.data_kb = data_kb;
            outcome.net.capacity_kb = capacity_kb;
            outcome.net.jobs_running = ran.running;
            outcome.net.jobs_waiting = ran.waiting;
            outcome.net.research = research;
            state.nets.insert(*pos, outcome.net);
            state.outcomes.insert(*pos, *outcome);
        }
    }
}

/// What the jobs got this tick.
#[derive(Default)]
pub struct JobRun {
    pub cycles: HashMap<[i32; 3], f64>,
    pub running: i64,
    pub waiting: i64,
}

/// `GridNetwork.runJobs`: background jobs last, then oldest first; each to the unit with a free slot that takes
/// its kind and where it would run fastest with one more job. A unit's CPU is shared equally by its jobs, its
/// GPU by its research jobs.
pub fn run_jobs(units: &[UnitInfo], jobs: &[([i32; 3], JobRequest)]) -> JobRun {
    let mut order: Vec<&([i32; 3], JobRequest)> = jobs.iter().filter(|(_, j)| j.wants).collect();
    order.sort_by_key(|(pos, j)| (j.background, j.queued_at, as_long(*pos)));
    // Per unit: (jobs, training jobs).
    let mut load: Vec<(i64, i64)> = vec![(0, 0); units.len()];
    let mut placed: Vec<([i32; 3], bool, usize)> = Vec::new();
    let mut run = JobRun::default();
    for (pos, job) in order {
        let takes = |u: &UnitInfo, (n, _): (i64, i64)| {
            let role_ok = match u.role {
                1 => job.research,
                2 => !job.research,
                _ => true,
            };
            n < u.slots.max(1) && role_ok && (job.research || u.compute > 0.0) && (!job.background || n == 0)
        };
        let share = |u: &UnitInfo, (n, t): (i64, i64)| {
            let cpu = u.compute as f64 / (n + 1) as f64;
            if job.research { cpu + u.gpu as f64 / (t + 1) as f64 } else { cpu }
        };
        let best = (0..units.len())
            .filter(|&i| takes(&units[i], load[i]))
            .fold(None::<usize>, |best, i| match best {
                Some(b) if share(&units[b], load[b]) >= share(&units[i], load[i]) => Some(b),
                _ => Some(i),
            });
        match best {
            Some(i) => {
                load[i].0 += 1;
                if job.research {
                    load[i].1 += 1;
                }
                placed.push((*pos, job.research, i));
                run.running += 1;
            }
            None => run.waiting += 1,
        }
    }
    for (pos, research, i) in placed {
        let (u, (n, t)) = (&units[i], load[i]);
        if u.compute + u.gpu <= 0.0 || n == 0 {
            continue;
        }
        let cpu = u.compute as f64 / n as f64;
        let rate = if research && t > 0 { cpu + u.gpu as f64 / t as f64 } else { cpu };
        if rate > 0.0 {
            run.cycles.insert(pos, rate);
        }
    }
    run
}

/// `BlockPos.asLong`, the order Java breaks ties in.
pub fn as_long(pos: [i32; 3]) -> i64 {
    ((pos[0] as i64 & 0x3FF_FFFF) << 38) | ((pos[2] as i64 & 0x3FF_FFFF) << 12) | (pos[1] as i64 & 0xFFF)
}

/// Blocks of cable from either half of rack `from` to either half of every other rack (`cableDistance`),
/// a walk over the network's blocks.
fn distances_from(network: &mut Walked, from: [i32; 3]) -> &HashMap<[i32; 3], i32> {
    if !network.distances.contains_key(&from) {
        let mut dist: HashMap<[i32; 3], i32> = HashMap::new();
        let mut queue = VecDeque::new();
        for start in [from, crate::util::above(from)] {
            if network.nodes.contains(&start) || start == from {
                dist.insert(start, 0);
                queue.push_back(start);
            }
        }
        while let Some(pos) = queue.pop_front() {
            let d = dist[&pos];
            for next in crate::util::neighbours(pos) {
                if network.nodes.contains(&next) && !dist.contains_key(&next) {
                    dist.insert(next, d + 1);
                    queue.push_back(next);
                }
            }
        }
        network.distances.insert(from, dist);
    }
    &network.distances[&from]
}

/// The other switched Server Racks a rack's switch could reach, nearest by cable first
/// (`GridNetwork.switchCandidates`).
fn switch_candidates(network: &mut Walked, from: [i32; 3], racks: &[([i32; 3], &RackReport)]) -> Vec<([i32; 3], i32)> {
    let dist = distances_from(network, from);
    let mut out: Vec<([i32; 3], i32)> = racks
        .iter()
        .filter(|(pos, rack)| *pos != from && rack.server && rack.has_switch)
        .filter_map(|(pos, _)| {
            let d = [*pos, crate::util::above(*pos)].iter().filter_map(|p| dist.get(p).copied()).min()?;
            Some((*pos, d))
        })
        .collect();
    out.sort_by(|(pa, da), (pb, db)| da.cmp(db).then(as_long(*pa).cmp(&as_long(*pb))));
    out
}

/// What a rack's ports reach (`GridNetwork.linksOf`): the racks picked, in pick order, with a Managed
/// Switch and picks; else the nearest; as many as it has ports.
pub fn links_of(rack: &RackReport, candidates: &[([i32; 3], i32)]) -> Vec<[i32; 3]> {
    if !rack.server || !rack.has_switch {
        return Vec::new();
    }
    let mut links: Vec<[i32; 3]> = if rack.picks_ports && !rack.picks.is_empty() {
        let mut picked = Vec::new();
        for pick in &rack.picks {
            if candidates.iter().any(|(pos, _)| pos == pick) && !picked.contains(pick) {
                picked.push(*pick);
            }
        }
        picked
    } else {
        candidates.iter().map(|(pos, _)| *pos).collect()
    };
    links.truncate(rack.ports);
    links
}

/// The network's compute units (`GridNetwork.buildUnits`).
pub fn build_units(racks: &[([i32; 3], &RackReport)], links: &HashMap<[i32; 3], Vec<[i32; 3]>>) -> Vec<UnitInfo> {
    let mut units = Vec::new();
    // Every Terminal Cabinet together.
    let cabinets: Vec<&([i32; 3], &RackReport)> = racks.iter().filter(|(_, r)| !r.server).collect();
    let (c, g, j) = cabinets.iter().fold((0.0, 0.0, 0), |(c, g, j), (_, r)| (c + r.compute, g + r.gpu, j + r.jobs));
    if c + g > 0.0 {
        units.push(UnitInfo {
            kind: UnitKind::Terminals,
            racks: cabinets.iter().map(|(p, _)| *p).collect(),
            base: -1,
            role: 0,
            compute: c,
            gpu: g,
            slots: j.max(1),
        });
    }
    // Unswitched Server Racks: a unit per case.
    for (pos, rack) in racks.iter().filter(|(_, r)| r.server && !r.has_switch) {
        for case in rack.cases.iter().filter(|c| c.compute + c.gpu > 0.0) {
            units.push(UnitInfo {
                kind: UnitKind::Case,
                racks: vec![*pos],
                base: case.base as i32,
                role: case.role,
                compute: case.compute,
                gpu: case.gpu,
                slots: case.jobs.max(1),
            });
        }
    }
    // Switched racks: one unit each, or clusters joined by their heads' links.
    let switched: Vec<([i32; 3], &RackReport)> =
        racks.iter().filter(|(_, r)| r.server && r.has_switch).map(|(p, r)| (*p, *r)).collect();
    let mut parent: Vec<usize> = (0..switched.len()).collect();
    fn find(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    let is_head = |r: &RackReport| r.link_as_one && r.has_kvm && r.has_switch;
    for (i, (pos, rack)) in switched.iter().enumerate() {
        if !is_head(rack) {
            continue;
        }
        for link in links.get(pos).map_or(&[][..], |l| l.as_slice()) {
            if let Some(j) = switched.iter().position(|(p, _)| p == link) {
                let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                if a != b {
                    parent[a] = b;
                }
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut roots: Vec<usize> = Vec::new();
    for i in 0..switched.len() {
        let root = find(&mut parent, i);
        match roots.iter().position(|r| *r == root) {
            Some(g) => groups[g].push(i),
            None => {
                roots.push(root);
                groups.push(vec![i]);
            }
        }
    }
    for group in groups {
        let (c, g, j) =
            group.iter().fold((0.0, 0.0, 0), |(c, g, j), i| (c + switched[*i].1.compute, g + switched[*i].1.gpu, j + switched[*i].1.jobs));
        if c + g <= 0.0 {
            continue;
        }
        if group.len() == 1 {
            let (pos, rack) = switched[group[0]];
            units.push(UnitInfo {
                kind: UnitKind::Rack,
                racks: vec![pos],
                base: -1,
                role: rack.rack_role,
                compute: c,
                gpu: g,
                slots: j.max(1),
            });
            continue;
        }
        let head = group
            .iter()
            .copied()
            .filter(|i| is_head(switched[*i].1))
            .min_by(|a, b| {
                let (pa, ra) = switched[*a];
                let (pb, rb) = switched[*b];
                ra.placed.cmp(&rb.placed).then(as_long(pa).cmp(&as_long(pb)))
            })
            .unwrap_or(group[0]);
        let mut members = vec![switched[head].0];
        members.extend(group.iter().filter(|i| **i != head).map(|i| switched[*i].0));
        units.push(UnitInfo {
            kind: UnitKind::Cluster,
            racks: members,
            base: -1,
            role: switched[head].1.rack_role,
            compute: c,
            gpu: g,
            slots: j.max(1),
        });
    }
    units
}

/// The networks among this tick's reporting members: a walk from each through every network block and
/// cable (as `GridNetworks.discover` walked `GridNode` blocks).
fn walk(
    host: &dyn ServerHost,
    level: LevelRef,
    reports: &HashMap<[i32; 3], Snapshot>,
    members: &[[i32; 3]],
) -> Vec<Walked> {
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
        networks.push(Walked { members: found, machines, nodes: seen, distances: HashMap::new() });
    }
    networks
}

/// One network's tick (`GridNetwork.tick`): the racks' demand paid from the sources, free power first, then
/// fuel, then batteries, fullest first within each; short on power, every rack runs at the same fraction.
/// Then the racks' UPS modules charge from the generators' spare FE (`chargeUps`), then the batteries do.
fn pay(
    members: &[[i32; 3]],
    reports: &HashMap<[i32; 3], Snapshot>,
    machines: i64,
    ups_wants: &HashMap<[i32; 3], i64>,
) -> Vec<([i32; 3], Outcome)> {
    // The racks' and the machines' demand, paid alike (`GridNetwork.tick`).
    let demand: i64 = members.iter().map(|p| reports[p]).filter(|s| s.role != Role::Source).map(|s| s.demand).sum();
    let working_machines = members.iter().filter(|p| reports[*p].role == Role::Machine).count() as i64;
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
    // UPS modules charge first, from the generators only (`chargeUps`).
    let mut ups_in: HashMap<[i32; 3], i64> = HashMap::new();
    let mut wanting: Vec<([i32; 3], i64)> =
        members.iter().filter_map(|p| ups_wants.get(p).filter(|w| **w > 0).map(|w| (*p, *w))).collect();
    wanting.sort_unstable();
    for (rack, mut want) in wanting {
        for (pos, source) in sources.iter().filter(|(_, s)| !s.buffer) {
            if want <= 0 {
                break;
            }
            let left = source.energy - extracted.get(pos).copied().unwrap_or(0);
            let took = left.min(want);
            if took > 0 {
                *extracted.entry(*pos).or_default() += took;
                *ups_in.entry(rack).or_default() += took;
                want -= took;
            }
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
        machines: machines + working_machines,
        generation,
        demand,
        stored,
        compute10,
        job_slots,
        ..Default::default()
    };
    members
        .iter()
        .map(|pos| {
            let outcome = Outcome {
                extracted: extracted.get(pos).copied().unwrap_or(0),
                received: received.get(pos).copied().unwrap_or(0),
                ups_in: ups_in.get(pos).copied().unwrap_or(0),
                fraction,
                parent: parent == Some(*pos),
                net,
            };
            (*pos, outcome)
        })
        .collect()
}

#[cfg(test)]
mod job_tests {
    use super::*;

    fn unit(role: u8, compute: f32, gpu: f32, slots: i64) -> UnitInfo {
        UnitInfo { kind: UnitKind::Case, racks: vec![], base: 0, role, compute, gpu, slots }
    }

    fn job(research: bool, queued_at: i64) -> JobRequest {
        JobRequest { research, background: false, queued_at, wants: true, node: None, owner: 0, permille: 0, left: 0.0 }
    }

    #[test]
    fn jobs_go_where_they_run_fastest() {
        // A CPU unit and a GPU unit; research gets CPU and GPU, machine work only CPU.
        let units = [unit(0, 10.0, 0.0, 2), unit(0, 2.0, 30.0, 1)];
        let run = run_jobs(&units, &[([0, 0, 0], job(true, 1)), ([1, 0, 0], job(false, 2)), ([2, 0, 0], job(false, 3))]);
        assert_eq!(run.cycles[&[0, 0, 0]], 32.0);
        assert_eq!(run.cycles[&[1, 0, 0]], 5.0);
        assert_eq!(run.cycles[&[2, 0, 0]], 5.0);
        assert_eq!((run.running, run.waiting), (3, 0));
    }

    #[test]
    fn roles_slots_and_waiting() {
        let units = [unit(2, 10.0, 0.0, 1)];
        // A machines-only unit won't train; the oldest machine job takes its one slot.
        let run = run_jobs(&units, &[([0, 0, 0], job(true, 1)), ([1, 0, 0], job(false, 3)), ([2, 0, 0], job(false, 2))]);
        assert_eq!(run.cycles.len(), 1);
        assert_eq!(run.cycles[&[2, 0, 0]], 10.0);
        assert_eq!((run.running, run.waiting), (1, 2));
        // A job that is done waits without asking.
        let done = JobRequest { wants: false, ..job(true, 0) };
        assert_eq!(run_jobs(&[unit(0, 5.0, 0.0, 1)], &[([0, 0, 0], done)]).running, 0);
    }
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
        let out: HashMap<_, _> = pay(&[solar, battery, rack_a, rack_b], &r, 0, &HashMap::new()).into_iter().collect();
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
        let out: HashMap<_, _> = pay(&[generator, battery], &r, 0, &HashMap::new()).into_iter().collect();
        assert_eq!(out[&battery].received, 2000);
        assert_eq!(out[&generator].extracted, 2000);
    }

    #[test]
    fn the_newest_claim_is_the_parent() {
        let a = [0, 0, 0];
        let b = [1, 0, 0];
        let r = reports(&[(a, Snapshot::rack(0, 0, 0, 1, 5)), (b, Snapshot::rack(0, 0, 0, 2, 9))]);
        let out: HashMap<_, _> = pay(&[a, b], &r, 0, &HashMap::new()).into_iter().collect();
        assert!(out[&b].parent && !out[&a].parent);
    }
}
