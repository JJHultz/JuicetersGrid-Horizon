//! The Server Rack (NeoForge `RackBlockEntity` for `RackKind.SERVER` and `ServerRackRenderer`): ten U of rack
//! modules slid in from the front, each running its own CPUs on its own RAM, all sharing the rack's PSUs, its
//! temperature and the network's power.
//!
//! What a rack holds is saved in its block entity as a list of modules, each with its parts (item NBT, one per
//! slot), its priority, unit role and UPS charge. Clients get only which module starts at each U and which are
//! lit (`shown_sync`, `lit_sync`), for drawing them; the screens get the rest from the menu's data
//! ([`crate::rack_screen`]).

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};

use mod_api::{
    BlockEntityEvent, BlockEntityPart, BlockEntitySubmitEvent, BlockEntityTickEvent, BlockEntityTickReply,
    BlockEntityTicksEvent, BlockEntityUpdateTagEvent, BlockKey, BlockPart, BlockState, ClientHost, Compound,
    CrosshairTarget, Hand, Host, HostBlockStates, InteractionResult, ItemKey, ItemPart, ItemStack, LevelRandomHost,
    LevelRef, LevelSide, MenuButtonEvent, ModContainer, PreRemoveSideEffectsEvent, Screen, ScreenClickEvent,
    ScreenDrawEvent, ScreenEvent, ScreenTooltipEvent, ServerHost, SoundSource, StatefulBlockEntityEvent, Tag, Text,
    TooltipEvent, UseItemOnEvent, UseWithoutItemEvent, text::TextStyle,
};

use crate::content::{self, PartStats, PartType};
use crate::grid::{self, CaseUnit, RackNet, RackReport, Snapshot, UnitKind};
use crate::modules::{self, KINDS, ModuleKind, RACK_U, Role, UPS_CAPACITY, UPS_CHARGE, UPS_RATE};
use crate::rack::{self, heat};
use crate::rack_screen;
use crate::util;

pub const BLOCK: &str = "server_rack";
pub const MENU: &str = "juicetersgrid:server_rack";

// Case priorities under a Managed PSU (`RackBlockEntity.OFF..HIGH`).
pub const OFF: i32 = 0;
pub const LOW: i32 = 1;
pub const NORMAL: i32 = 2;
pub const HIGH: i32 = 3;
pub const PRIORITY_WORDS: [&str; 4] = ["off", "low", "normal", "high"];
/// Unit roles (`UnitRole`): what jobs a unit takes.
pub const ROLES: [&str; 3] = ["any", "research", "machines"];

// Saved keys.
const KEY_MODULES: &str = "modules";
const KEY_TEMPERATURE: &str = "temperature";
const KEY_PLACED: &str = "placed_at";
const KEY_CLAIM: &str = "parent_claim";
const KEY_LINK: &str = "link_as_one";
const KEY_PICKS: &str = "switch_picks";
const KEY_ROLE: &str = "unit_role";
const KEY_LIT: &str = "lit";
/// Set once the rack has relit its blocks: racks placed by milestone 1, when the block still occluded, kept a
/// stored light of 0 inside them and drew their modules black.
const KEY_RELIT: &str = "relit";
// What clients get.
const SYNC_SHOWN: &str = "shown_sync";
const SYNC_LIT: &str = "lit_sync";

pub fn container() -> ModContainer {
    // One hidden slot (a menu needs one); the parts live in the modules, not here.
    ModContainer {
        slots: 1,
        faces: std::array::from_fn(|_| Vec::new()),
        inputs: Vec::new(),
        outputs: Vec::new(),
        menu: Some(MENU.to_owned()),
    }
}

// --- registry keys -----------------------------------------------------------------------------------

/// Items and blocks the rack names at run time, looked up once at registration.
pub struct Keys {
    /// The rack parts, in [`content::PARTS`] order.
    pub parts: Vec<ItemKey>,
    /// The module items, in [`KINDS`] order.
    pub modules: Vec<ItemKey>,
    /// `juicetersgrid:rack_module`, the never-placed block a module is drawn as.
    pub display: BlockKey,
    /// `juicetersgrid:rack_highlight`, the aiming outline.
    pub highlight: BlockKey,
}

static KEYS: OnceLock<Keys> = OnceLock::new();

pub fn set_keys(keys: Keys) {
    let _ = KEYS.set(keys);
}

pub fn keys() -> Option<&'static Keys> {
    KEYS.get()
}

// --- NBT ---------------------------------------------------------------------------------------------

pub fn get<'a>(c: &'a Compound, key: &str) -> Option<&'a Tag> {
    c.iter().find(|(k, _)| k.to_string_lossy() == key).map(|(_, v)| v)
}

pub fn int(c: &Compound, key: &str) -> Option<i32> {
    match get(c, key)? {
        Tag::Int(v) => Some(*v),
        Tag::Short(v) => Some(*v as i32),
        Tag::Byte(v) => Some(*v as i32),
        Tag::Long(v) => Some(*v as i32),
        _ => None,
    }
}

fn long(c: &Compound, key: &str) -> i64 {
    match get(c, key) {
        Some(Tag::Long(v)) => *v,
        Some(Tag::Int(v)) => *v as i64,
        _ => 0,
    }
}

fn float(c: &Compound, key: &str) -> Option<f32> {
    match get(c, key)? {
        Tag::Float(bits) => Some(f32::from_bits(*bits)).filter(|v| v.is_finite()),
        _ => None,
    }
}

pub fn string(c: &Compound, key: &str) -> Option<String> {
    match get(c, key)? {
        Tag::String(s) => Some(s.to_string_lossy()),
        _ => None,
    }
}

pub fn put(c: &mut Compound, key: &str, tag: Tag) {
    c.insert(key.into(), tag);
}

pub fn take(c: &mut Compound, key: &str) -> Option<Tag> {
    let k = c.keys().find(|k| k.to_string_lossy() == key)?.clone();
    c.remove(&k)
}

fn compound(entries: Vec<(&str, Tag)>) -> Compound {
    let mut c = Compound::new();
    for (k, v) in entries {
        put(&mut c, k, v);
    }
    c
}

// --- modules in the rack -----------------------------------------------------------------------------

/// One racked module (`modules[base]`, `contents[base]`, `priority[base]`, `caseRole[base]`, `upsCharge[base]`).
#[derive(Clone, Debug, PartialEq)]
pub struct Racked {
    /// The U it starts at, from 0 at the bottom.
    pub base: usize,
    /// Its index in [`KINDS`].
    pub kind: usize,
    /// The item's other components (a custom name), kept for when it comes out.
    pub components: Compound,
    /// One part's item NBT per slot.
    pub parts: Vec<Option<Compound>>,
    pub priority: i32,
    pub role: i32,
    /// A UPS's charge, FE.
    pub ups: i32,
}

impl Racked {
    pub fn new(base: usize, kind: usize) -> Racked {
        Racked {
            base,
            kind,
            components: Compound::new(),
            parts: vec![None; KINDS[kind].slots.len()],
            priority: NORMAL,
            role: 0,
            ups: 0,
        }
    }

    pub fn kind(&self) -> &'static ModuleKind {
        &KINDS[self.kind]
    }

    pub fn part_ids(&self) -> Vec<Option<String>> {
        self.parts.iter().map(|p| p.as_ref().and_then(|c| string(c, "id"))).collect()
    }

    pub fn stats(&self) -> Vec<Option<PartStats>> {
        self.part_ids().iter().map(|id| id.as_deref().and_then(content::part)).collect()
    }

    pub fn filled(&self) -> usize {
        self.parts.iter().filter(|p| p.is_some()).count()
    }
}

/// A part's item NBT, one of it.
pub fn part_nbt(id: &str) -> Compound {
    compound(vec![("id", Tag::String(id.into())), ("count", Tag::Int(1))])
}

pub fn load_modules(nbt: &Compound) -> Vec<Racked> {
    let Some(Tag::List(list)) = get(nbt, KEY_MODULES) else {
        return Vec::new();
    };
    let mut out: Vec<Racked> = Vec::new();
    let mut covered = [false; RACK_U];
    for entry in list {
        let Tag::Compound(e) = entry else {
            continue;
        };
        let Some(kind) = string(e, "kind").and_then(|k| modules::kind(&k)) else {
            continue;
        };
        let height = KINDS[kind].height;
        let Some(base) = int(e, "u").filter(|u| *u >= 0).map(|u| u as usize) else {
            continue;
        };
        if base + height > RACK_U || covered[base..base + height].iter().any(|c| *c) {
            continue;
        }
        covered[base..base + height].iter_mut().for_each(|c| *c = true);
        let mut m = Racked::new(base, kind);
        if let Some(Tag::Compound(components)) = get(e, "components") {
            m.components = components.clone();
        }
        if let Some(Tag::List(parts)) = get(e, "parts") {
            for (i, part) in parts.iter().enumerate().take(m.parts.len()) {
                if let Tag::Compound(p) = part
                    && !p.is_empty()
                {
                    m.parts[i] = Some(p.clone());
                }
            }
        }
        m.priority = int(e, "priority").unwrap_or(NORMAL).clamp(OFF, HIGH);
        m.role = int(e, "role").filter(|r| (0..3).contains(r)).unwrap_or(0);
        m.ups = if KINDS[kind].role == Role::Ups { int(e, "ups").unwrap_or(0).clamp(0, UPS_CAPACITY) } else { 0 };
        out.push(m);
    }
    out.sort_by_key(|m| m.base);
    out
}

pub fn modules_tag(modules: &[Racked]) -> Tag {
    Tag::List(
        modules
            .iter()
            .map(|m| {
                let parts = m.parts.iter().map(|p| Tag::Compound(p.clone().unwrap_or_default())).collect();
                let mut e = compound(vec![
                    ("u", Tag::Int(m.base as i32)),
                    ("kind", Tag::String(m.kind().id.into())),
                    ("parts", Tag::List(parts)),
                    ("priority", Tag::Int(m.priority)),
                    ("role", Tag::Int(m.role)),
                ]);
                if m.ups > 0 {
                    put(&mut e, "ups", Tag::Int(m.ups));
                }
                if !m.components.is_empty() {
                    put(&mut e, "components", Tag::Compound(m.components.clone()));
                }
                Tag::Compound(e)
            })
            .collect(),
    )
}

/// The module kind starting at each U, plus one (0: none): `shown[]`.
pub fn shown(modules: &[Racked]) -> [i32; RACK_U] {
    let mut shown = [0; RACK_U];
    for m in modules {
        shown[m.base] = m.kind as i32 + 1;
    }
    shown
}

fn height_of(shown: &[i32; RACK_U], base: usize) -> usize {
    KINDS[(shown[base] - 1) as usize].height
}

/// The U a hit `h` blocks above the lower block's bottom aims at (`aimedU`): 1 px of frame, then 3 px a U.
pub fn aimed_u(h: f64) -> usize {
    let px = (h * 16.0).floor() as i32;
    ((px - 1) / 3).clamp(0, RACK_U as i32 - 1) as usize
}

/// The base of the module covering U `u` (`baseOf`).
pub fn base_of(shown: &[i32; RACK_U], u: usize) -> Option<usize> {
    for b in (0..=u.min(RACK_U - 1)).rev() {
        if shown[b] > 0 {
            return (b + height_of(shown, b) > u).then_some(b);
        }
    }
    None
}

pub fn can_install(shown: &[i32; RACK_U], kind: usize, base: usize) -> bool {
    let h = KINDS[kind].height;
    base + h <= RACK_U && (base..base + h).all(|u| base_of(shown, u).is_none())
}

/// The lowest start that still covers the aimed U and fits (`targetBase`).
pub fn target_base(shown: &[i32; RACK_U], kind: usize, aimed: usize) -> Option<usize> {
    let h = KINDS[kind].height;
    ((aimed + 1).saturating_sub(h)..=aimed).find(|b| can_install(shown, kind, *b))
}

// --- what a module computes (`groupSpec`) ------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GroupSpec {
    pub cpus: i32,
    pub running_cpus: i32,
    pub compute: f32,
    pub gpus: i32,
    pub running_gpus: i32,
    pub gpu_compute: f32,
    pub memory: i32,
    pub jobs: i32,
    pub storage_kb: i64,
    pub psu_fe_t: i32,
    pub cooling: f32,
    pub cpu_draw: f32,
    pub cpu_heat: f32,
    pub other_draw: f32,
    pub other_heat: f32,
}

/// One module's numbers: CPUs run as far as its RAM reaches, in slot order; GPUs need one running CPU; RAM's
/// jobs count without any. The module's own draw and cooling are added.
pub fn group_spec(kind: &ModuleKind, parts: &[Option<PartStats>]) -> GroupSpec {
    let mut s = GroupSpec::default();
    let fitting = |i: usize| parts.get(i).copied().flatten().filter(|p| modules::fits(kind, i, p));
    for i in 0..parts.len() {
        let Some(p) = fitting(i) else {
            continue;
        };
        match p.kind {
            PartType::Cpu => s.cpus += 1,
            PartType::Gpu => s.gpus += 1,
            _ => {
                s.memory += p.memory;
                s.jobs += p.jobs;
                s.storage_kb += p.storage_kb;
                s.psu_fe_t += p.psu_fe_t;
                s.cooling += p.cooling;
                s.other_draw += p.draw_fe_t as f32;
                s.other_heat += p.heat;
            }
        }
    }
    s.other_draw += kind.own_draw as f32;
    s.cooling += kind.active_cooling;
    for i in 0..parts.len() {
        if s.running_cpus >= s.memory {
            break;
        }
        let Some(p) = fitting(i).filter(|p| p.kind == PartType::Cpu) else {
            continue;
        };
        s.running_cpus += 1;
        s.compute += p.compute as f32;
        s.cpu_draw += p.draw_fe_t as f32;
        s.cpu_heat += p.heat;
    }
    if s.running_cpus > 0 {
        for i in 0..parts.len() {
            let Some(p) = fitting(i).filter(|p| p.kind == PartType::Gpu) else {
                continue;
            };
            s.running_gpus += 1;
            s.gpu_compute += p.compute as f32;
            s.cpu_draw += p.draw_fe_t as f32;
            s.cpu_heat += p.heat;
        }
    }
    s
}

/// One module as the tick sees it.
#[derive(Clone, Copy, Debug)]
pub struct Group {
    pub kind: usize,
    pub base: usize,
    pub spec: GroupSpec,
    pub priority: i32,
    pub role: i32,
}

pub fn groups(modules: &[Racked]) -> Vec<Group> {
    modules
        .iter()
        .map(|m| Group {
            kind: m.kind,
            base: m.base,
            spec: group_spec(m.kind(), &m.stats()),
            priority: m.priority,
            role: m.role,
        })
        .collect()
}

/// One tick of a rack (`prepareTick` and `finishTick`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RackRun {
    pub throttle: f32,
    pub managed: bool,
    pub demand: i64,
    pub psu: i32,
    pub power_fraction: f32,
    /// Each module's share of its power, bottom-up.
    pub pf: Vec<f32>,
    pub compute: f32,
    pub gpu: f32,
    pub jobs: i64,
    pub heat: f32,
    pub cooling: f32,
    pub ups_out: i64,
    pub cases: Vec<CaseUnit>,
    /// Bit `base`: that module's LEDs are lit.
    pub lit: i32,
    pub cpus: i32,
    pub running_cpus: i32,
    pub gpus: i32,
    pub running_gpus: i32,
    pub storage_kb: i64,
}

/// A rack's tick at `temperature`, paid `fraction` of its last demand by the network, with its UPS charges
/// `ups` (one per module, bottom-up) covering a shortfall. `passive` is the Blanking Panels' cooling.
pub fn run(groups: &[Group], passive: f32, temperature: f32, fraction: f32, ups: &mut [i32]) -> RackRun {
    let managed = groups.iter().any(|g| KINDS[g.kind].managed());
    let throttle = heat::throttle(temperature);
    let is_case = |g: &Group| KINDS[g.kind].is_case();
    let off = |g: &Group| managed && is_case(g) && g.priority == OFF;
    let raw: Vec<f32> = groups
        .iter()
        .map(|g| if off(g) { 0.0 } else { g.spec.cpu_draw * throttle + g.spec.other_draw })
        .collect();
    let raw_total: f32 = raw.iter().sum();
    let psu: i32 = groups.iter().map(|g| g.spec.psu_fe_t).sum();
    let demand = if psu <= 0 || raw_total <= 0.0 { 0 } else { raw_total.min(psu as f32).ceil() as i64 };

    let mut pf = vec![0.0f32; groups.len()];
    let mut power_fraction = 0.0;
    let mut ups_out = 0;
    if psu <= 0 {
        // No PSU: dark.
    } else if raw_total <= 0.0 {
        for (i, g) in groups.iter().enumerate() {
            pf[i] = if off(g) { 0.0 } else { 1.0 };
        }
        power_fraction = 1.0;
    } else {
        let cap = raw_total.min(psu as f32);
        let mut budget = cap * if demand > 0 { fraction } else { 1.0 };
        if demand > 0 && budget < cap - 0.001 {
            ups_out = discharge(groups, ups, (cap - budget).ceil() as i64);
            budget = cap.min(budget + ups_out as f32);
        }
        if managed {
            // Infrastructure first, then cases High, Normal, Low.
            let share = |budget: f32, raw: f32| {
                if raw > 0.0 {
                    (budget / raw).min(1.0)
                } else if budget > 0.0 {
                    1.0
                } else {
                    0.0
                }
            };
            let infra: f32 = groups.iter().zip(&raw).filter(|(g, _)| !is_case(g)).map(|(_, r)| r).sum();
            let f0 = share(budget, infra);
            for (i, g) in groups.iter().enumerate() {
                if !is_case(g) {
                    pf[i] = f0;
                }
            }
            budget = (budget - f0 * infra).max(0.0);
            for tier in [HIGH, NORMAL, LOW] {
                let in_tier = |g: &Group| is_case(g) && g.priority == tier;
                let tier_raw: f32 = groups.iter().zip(&raw).filter(|(g, _)| in_tier(g)).map(|(_, r)| r).sum();
                let f = share(budget, tier_raw);
                for (i, g) in groups.iter().enumerate() {
                    if in_tier(g) {
                        pf[i] = f;
                    }
                }
                budget = (budget - f * tier_raw).max(0.0);
            }
        } else {
            let f = (budget / raw_total).min(1.0);
            pf.iter_mut().for_each(|p| *p = f);
        }
        power_fraction = pf.iter().zip(&raw).map(|(p, r)| p * r).sum::<f32>() / raw_total;
    }

    let mut r = RackRun {
        throttle,
        managed,
        demand,
        psu,
        power_fraction,
        cooling: passive,
        ups_out,
        ..Default::default()
    };
    for (i, g) in groups.iter().enumerate() {
        let s = &g.spec;
        let gc = s.compute * throttle * pf[i];
        let gg = s.gpu_compute * throttle * pf[i];
        let gj = if pf[i] > 0.0 { s.jobs as i64 } else { 0 };
        r.compute += gc;
        r.gpu += gg;
        r.jobs += gj;
        r.heat += (s.cpu_heat * throttle + s.other_heat) * pf[i];
        r.cooling += s.cooling * pf[i];
        if is_case(g) {
            r.cases.push(CaseUnit { base: g.base, compute: gc, gpu: gg, jobs: gj, role: g.role as u8 });
        }
        if pf[i] > 0.0 && power_fraction > 0.0 && KINDS[g.kind].role != Role::Filler {
            r.lit |= 1 << g.base;
        }
        r.cpus += s.cpus;
        r.running_cpus += s.running_cpus;
        r.gpus += s.gpus;
        r.running_gpus += s.running_gpus;
        r.storage_kb += s.storage_kb;
    }
    r.pf = pf;
    r
}

/// The UPS modules cover `need` FE, bottom first, each up to 400 FE/t (`dischargeUps`).
fn discharge(groups: &[Group], ups: &mut [i32], need: i64) -> i64 {
    let mut left = need;
    for (i, g) in groups.iter().enumerate() {
        if left <= 0 {
            break;
        }
        if KINDS[g.kind].role != Role::Ups || i >= ups.len() {
            continue;
        }
        let give = left.min(ups[i].min(UPS_RATE) as i64);
        ups[i] -= give as i32;
        left -= give;
    }
    need - left
}

/// The network's spare generation into the UPS modules, bottom first, each up to 100 FE/t (`upsReceive`).
pub fn receive(modules: &mut [Racked], fe: i64) {
    let mut left = fe;
    for m in modules.iter_mut().filter(|m| m.kind().role == Role::Ups) {
        let take = left.min(UPS_CHARGE.min(UPS_CAPACITY - m.ups) as i64).max(0);
        m.ups += take as i32;
        left -= take;
    }
}

pub fn ups_wants(modules: &[Racked]) -> i64 {
    modules.iter().filter(|m| m.kind().role == Role::Ups).map(|m| UPS_CHARGE.min(UPS_CAPACITY - m.ups) as i64).sum()
}

pub fn has_switch(modules: &[Racked]) -> bool {
    modules.iter().any(|m| m.kind().ports > 0)
}

// --- building module items ---------------------------------------------------------------------------

/// The module as an item, its parts and charge on it (`withParts`).
pub fn module_stack(m: &Racked) -> Option<ItemStack> {
    let key = *keys()?.modules.get(m.kind)?;
    let mut stack = ItemStack::new(key, 1)?;
    let mut patch = m.components.clone();
    if m.filled() > 0 {
        let slots = m
            .parts
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let p = p.as_ref()?;
                Some(Tag::Compound(compound(vec![("slot", Tag::Int(i as i32)), ("item", Tag::Compound(p.clone()))])))
            })
            .collect();
        put(&mut patch, "minecraft:container", Tag::List(slots));
    }
    if m.kind().role == Role::Ups && m.ups > 0 {
        let mut data = match take(&mut patch, "minecraft:custom_data") {
            Some(Tag::Compound(c)) => c,
            _ => Compound::new(),
        };
        put(&mut data, "ups_fe", Tag::Int(m.ups));
        put(&mut patch, "minecraft:custom_data", Tag::Compound(data));
    }
    if !patch.is_empty() && stack.set_components(patch).is_err() {
        return ItemStack::new(key, 1);
    }
    Some(stack)
}

/// A module item going into the rack at `base` (`install`): its parts come off the item and its charge into
/// the rack. Priority and role start at Normal and Any.
pub fn racked_from_stack(stack: &ItemStack, kind: usize, base: usize) -> Racked {
    let mut m = Racked::new(base, kind);
    let mut patch = stack.components().map(|c| c.as_nbt().clone()).unwrap_or_default();
    if let Some(Tag::List(slots)) = take(&mut patch, "minecraft:container") {
        for entry in &slots {
            let Tag::Compound(e) = entry else {
                continue;
            };
            let (Some(slot), Some(Tag::Compound(item))) = (int(e, "slot"), get(e, "item")) else {
                continue;
            };
            if let Some(cell) = m.parts.get_mut(slot.max(0) as usize) {
                let mut item = item.clone();
                put(&mut item, "count", Tag::Int(1));
                *cell = Some(item);
            }
        }
    }
    if let Some(Tag::Compound(mut data)) = take(&mut patch, "minecraft:custom_data") {
        let fe = match take(&mut data, "ups_fe") {
            Some(Tag::Int(v)) => v,
            Some(Tag::Long(v)) => v as i32,
            _ => 0,
        };
        if KINDS[kind].role == Role::Ups {
            m.ups = fe.clamp(0, UPS_CAPACITY);
        }
        if !data.is_empty() {
            put(&mut patch, "minecraft:custom_data", Tag::Compound(data));
        }
    }
    m.components = patch;
    m
}

/// A module of `kind` with parts `ids` in slot order (`RackModuleItem.filled`, for kits).
pub fn filled(kind: &str, ids: &[&str]) -> Option<Racked> {
    let kind = modules::kind(kind)?;
    let mut m = Racked::new(0, kind);
    for (cell, id) in m.parts.iter_mut().zip(ids) {
        *cell = Some(part_nbt(&format!("juicetersgrid:{id}")));
    }
    Some(m)
}

// --- the world ---------------------------------------------------------------------------------------

pub fn prop(host: &dyn Host, state: BlockState, name: &str) -> Option<String> {
    let states = host.block_states();
    state.property(&states, name).ok().flatten().map(str::to_owned)
}

pub fn facing_vec(facing: &str) -> [i32; 3] {
    match facing {
        "south" => [0, 0, 1],
        "east" => [1, 0, 0],
        "west" => [-1, 0, 0],
        _ => [0, 0, -1],
    }
}

fn yaw(facing: &str) -> f32 {
    match facing {
        "east" => 90.0,
        "south" => 180.0,
        "west" => 270.0,
        _ => 0.0,
    }
}

/// A rack's lower half from either half.
pub fn lower_of(host: &dyn Host, state: BlockState, pos: [i32; 3]) -> [i32; 3] {
    if prop(host, state, "half").as_deref() == Some("upper") { util::below(pos) } else { pos }
}

/// The rack at `pos` (either half), its lower position and saved data.
pub fn rack_data(host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<([i32; 3], Compound)> {
    let level = util::level_now(host)?;
    let block = level.block(&*host, pos)?.id(&*host);
    if block != format!("juicetersgrid:{BLOCK}") {
        return None;
    }
    let lower = if level.block_property(&*host, pos, "half").as_deref() == Some("upper") { util::below(pos) } else { pos };
    let entity = host.block_entity(level, lower)?;
    Some((lower, entity.data(&*host)?))
}

/// Writes keys of a rack's saved data and sends clients the change.
pub fn write_rack(host: &mut dyn ServerHost, lower: [i32; 3], data: Compound) -> bool {
    let Some(level) = util::level_now(host) else {
        return false;
    };
    let Some(entity) = host.block_entity(level, lower) else {
        return false;
    };
    entity.merge_data(host, data).unwrap_or(false)
}

fn play(host: &mut dyn ServerHost, at: [i32; 3], sound: &str, pitch: f32) {
    if let Some(level) = util::level_now(host) {
        let center = [at[0] as f64 + 0.5, at[1] as f64 + 0.5, at[2] as f64 + 0.5];
        level.play_sound(host, sound, center, SoundSource::Blocks, 0.7, pitch);
    }
}

/// The view each rack was last opened on: `seq * 16 + code` (see [`rack_screen::D_VIEW`]).
static VIEWS: LazyLock<Mutex<HashMap<(LevelRef, [i32; 3]), i32>>> = LazyLock::new(Default::default);

fn views() -> MutexGuard<'static, HashMap<(LevelRef, [i32; 3]), i32>> {
    VIEWS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Opens the rack's screen at view `code` (0: the rack, `base + 1`: that module), as the client will find in
/// the menu's data when it opens.
pub fn open_rack(host: &mut dyn ServerHost, player: u128, lower: [i32; 3], code: usize) -> Option<InteractionResult> {
    let level = util::level_now(host)?;
    let entity = host.block_entity(level, lower)?;
    // Kept in memory, not saved: `merge_data` reloads the block entity, and a menu opened right after it shows the
    // player's inventory out of place.
    let request = {
        let mut views = views();
        let old = views.get(&(level, lower)).copied().unwrap_or(0);
        let request = ((old / 16) % 2000 + 1) * 16 + code as i32;
        views.insert((level, lower), request);
        request
    };
    let _ = entity.set_data_slot(host, rack_screen::D_VIEW as u32, request);
    let player = host.player(player)?;
    match player.open_menu(host, entity) {
        Ok(true) => Some(InteractionResult::Success),
        _ => None,
    }
}

/// The Server Rack's own block behaviour: modules slide in from the front, empty hands open them or pull them.
pub struct ServerRackBlock;

#[mod_api::horizon_part]
impl BlockPart for ServerRackBlock {
    /// A module used on the front slides into the U aimed at (`RackBlock.useItemOn`).
    fn use_item_on(&self, host: &mut dyn ServerHost, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let click = event.click;
        let stack = click.stack?;
        let kind = modules::kind(&stack.item().id(&*host))?;
        let facing = prop(&*host, event.state, "facing").unwrap_or_default();
        if click.hit.face != facing_vec(&facing) {
            return None;
        }
        let lower = lower_of(&*host, event.state, click.pos);
        let (_, mut data) = rack_data(host, lower)?;
        let mut list = load_modules(&data);
        let aimed = aimed_u(click.hit.point[1] - lower[1] as f64);
        let player = host.player(click.player)?;
        let Some(base) = target_base(&shown(&list), kind, aimed) else {
            let mut style = TextStyle::default();
            style.color = Some("red".to_owned());
            let line = Text::translate(
                "juicetersgrid.rack.no_room",
                vec![Text::literal(KINDS[kind].height.to_string())],
            )
            .with_style(style);
            let _ = player.action_bar(host, line);
            return Some(InteractionResult::Fail);
        };
        list.push(racked_from_stack(stack, kind, base));
        list.sort_by_key(|m| m.base);
        data = compound(vec![(KEY_MODULES, modules_tag(&list))]);
        if !write_rack(host, lower, data) {
            return Some(InteractionResult::Fail);
        }
        if player.is_creative(&*host) != Some(true) {
            if let Some(living) = host.living(player.entity()) {
                let _ = living.set_hand_item(host, click.hand, stack.clone().shrink(1));
            }
        }
        play(host, lower, "minecraft:block.iron_trapdoor.close", 1.3);
        Some(InteractionResult::Success)
    }

    /// An empty hand on a module opens it, or pulls it out sneaking; anywhere else opens the rack.
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let click = event.click;
        let lower = lower_of(&*host, event.state, click.pos);
        let facing = prop(&*host, event.state, "facing").unwrap_or_default();
        let (_, data) = rack_data(host, lower)?;
        let mut list = load_modules(&data);
        let base = if click.hit.face == facing_vec(&facing) {
            base_of(&shown(&list), aimed_u(click.hit.point[1] - lower[1] as f64))
        } else {
            None
        };
        let Some(base) = base else {
            return open_rack(host, click.player, lower, 0);
        };
        let player = host.player(click.player)?;
        if player.entity().is_shift_key_down(&*host) == Some(true) {
            let index = list.iter().position(|m| m.base == base)?;
            let module = list.remove(index);
            if !write_rack(host, lower, compound(vec![(KEY_MODULES, modules_tag(&list))])) {
                return Some(InteractionResult::Fail);
            }
            if let Some(stack) = module_stack(&module) {
                let living = host.living(player.entity());
                let empty = living.is_some_and(|l| l.hand_item(&*host, Hand::Main).is_none());
                let held = empty
                    && living.is_some_and(|l| l.set_hand_item(host, Hand::Main, Some(stack.clone())).unwrap_or(false));
                if !held {
                    let _ = player.give_stack(host, stack);
                }
            }
            play(host, lower, "minecraft:block.iron_trapdoor.open", 1.1);
            return Some(InteractionResult::Success);
        }
        let module = list.iter().find(|m| m.base == base)?;
        let code = if module.kind().opens() { base + 1 } else { 0 };
        open_rack(host, click.player, lower, code)
    }
}

// --- the block entity --------------------------------------------------------------------------------

pub struct ServerRackPart;

#[mod_api::horizon_part]
impl BlockPart for ServerRackPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for ServerRackPart {
    fn stateful_block_entity(&self, _host: &dyn Host, event: &mut StatefulBlockEntityEvent<'_>) {
        event.stateful = true;
    }

    /// Only the lower half holds the rack.
    fn block_entity(&self, level: LevelSide, event: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        let level = match level {
            LevelSide::Server(level) | LevelSide::Client(level) => level,
        };
        (level.state_property(event.state, "half") != Some("upper")).then(Compound::new)
    }

    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let Some(level) = util::level_now(host) else {
            *event.reply = BlockEntityTickReply::Unchanged;
            return;
        };
        tick(host, level, event);
    }

    /// Clients see which module starts at each U and which are lit.
    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        let list = load_modules(&event.entity.nbt);
        Some(compound(vec![
            (SYNC_SHOWN, Tag::IntArray(shown(&list).to_vec())),
            (SYNC_LIT, Tag::Int(int(&event.entity.nbt, KEY_LIT).unwrap_or(0))),
        ]))
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        submit(host, event);
    }

    /// Breaking the rack drops every module with its parts in it, in creative too (`preRemoveSideEffects`).
    fn pre_remove_side_effects(&self, _level: &mut dyn LevelRandomHost, event: &mut PreRemoveSideEffectsEvent<'_>) {
        for m in load_modules(&event.entity.nbt) {
            if let Some(stack) = module_stack(&m) {
                event.drops.push(stack);
            }
        }
    }

    fn menu_button(&self, host: &mut dyn ServerHost, event: &mut MenuButtonEvent<'_>) {
        rack_screen::button(host, event);
    }

    fn screen(&self, _host: &dyn Host, _event: &mut ScreenEvent<'_>) -> Option<Screen> {
        Some(rack_screen::screen())
    }

    fn screen_draw(&self, host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
        rack_screen::draw(host, event);
    }

    fn screen_click(&self, host: &dyn ClientHost, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
        rack_screen::click(host, event)
    }

    fn screen_tooltip(&self, host: &dyn ClientHost, event: &mut ScreenTooltipEvent<'_>) {
        rack_screen::tooltip(host, event);
    }
}

/// What a rack's screens show besides its own numbers: its network, units and switch.
pub struct Extras<'a> {
    pub pos: [i32; 3],
    pub run: &'a RackRun,
    pub modules: &'a [Racked],
    pub temperature: f32,
    pub outcome: Option<grid::Outcome>,
    pub net: &'a RackNet,
    pub link_as_one: bool,
    pub picks: &'a [[i32; 3]],
    pub unit_role: i32,
    pub ups_in: i64,
    pub view: i32,
    /// Research data on its drives and tapes, KB.
    pub stored_kb: i64,
    /// Its research job's permille, or -1.
    pub job_permille: i32,
}

fn tick(host: &mut dyn ServerHost, level: LevelRef, event: &mut BlockEntityTickEvent<'_>) {
    let pos = event.pos;
    let nbt = &mut event.entity.nbt;
    let mut list = load_modules(nbt);
    let game_time = level.game_time(&*host).unwrap_or(0);
    let mut temperature = float(nbt, KEY_TEMPERATURE).unwrap_or_else(|| rack::ambient(&*host, level, pos));
    let mut placed = long(nbt, KEY_PLACED);
    if placed == 0 {
        placed = game_time.max(1);
        put(nbt, KEY_PLACED, Tag::Long(placed));
    }
    if int(nbt, KEY_RELIT).is_none() {
        level.check_light(host, pos);
        level.check_light(host, util::above(pos));
        put(nbt, KEY_RELIT, Tag::Byte(1));
    }
    let claim = long(nbt, KEY_CLAIM);
    let link_as_one = int(nbt, KEY_LINK).unwrap_or(0) != 0;
    let unit_role = int(nbt, KEY_ROLE).unwrap_or(0).clamp(0, 2);
    let picks = read_picks(nbt);
    let lit_before = int(nbt, KEY_LIT).unwrap_or(0);
    let view = views().get(&(level, pos)).copied().unwrap_or(16);

    let outcome = grid::take_outcome(level, pos);
    let net = grid::take_rack_outcome(level, pos).unwrap_or_default();
    let ups_in = outcome.map_or(0, |o| o.ups_in);
    let job_permille = crate::research::tick_job(host, level, pos, nbt);
    let (stored_kb, capacity_kb) = crate::data::totals(crate::data::rack_parts(&list).into_iter());
    receive(&mut list, ups_in);

    let groups = groups(&list);
    let passive: f32 = list.iter().map(|m| m.kind().passive_cooling).sum();
    let mut charges: Vec<i32> = list.iter().map(|m| m.ups).collect();
    let fraction = outcome.map_or(0.0, |o| o.fraction);
    let run = run(&groups, passive, temperature, fraction, &mut charges);
    for (m, charge) in list.iter_mut().zip(&charges) {
        m.ups = *charge;
    }
    if game_time % 20 == 0 {
        temperature = heat::step(temperature, run.heat, run.cooling, rack::ambient(&*host, level, pos));
    }
    put(nbt, KEY_TEMPERATURE, Tag::Float(temperature.to_bits()));
    put(nbt, KEY_MODULES, modules_tag(&list));
    if run.lit != lit_before {
        put(nbt, KEY_LIT, Tag::Int(run.lit));
        host.block_entity_sync(pos);
    }

    // The front: dark, running, or running hot. A rack of only infrastructure stays dark.
    let status = if run.compute + run.gpu <= 0.0 {
        "off"
    } else if temperature > heat::THROTTLE_START {
        "hot"
    } else {
        "on"
    };
    if level.block_property(&*host, pos, "status").as_deref() != Some(status) {
        host.set_block_property(pos, "status", status);
        host.set_block_property(util::above(pos), "status", status);
    }

    let compute10 = ((run.compute + run.gpu) * 10.0).round() as i64;
    grid::report(level, pos, Snapshot::rack(run.demand, compute10, run.jobs, placed, claim));
    grid::report_rack(
        level,
        pos,
        RackReport {
            server: true,
            compute: run.compute,
            gpu: run.gpu,
            jobs: run.jobs,
            cases: run.cases.clone(),
            has_switch: has_switch(&list),
            has_kvm: list.iter().any(|m| m.kind().role == Role::Kvm),
            link_as_one,
            ports: list.iter().map(|m| m.kind().ports.max(0) as usize).sum(),
            picks_ports: list.iter().any(|m| m.kind().picks_ports()),
            picks: picks.clone(),
            rack_role: unit_role as u8,
            placed,
            ups_wants: ups_wants(&list),
            stored_kb,
            capacity_kb,
        },
    );

    let extras = Extras {
        pos,
        run: &run,
        modules: &list,
        temperature,
        outcome,
        net: &net,
        link_as_one,
        picks: &picks,
        unit_role,
        ups_in,
        view,
        stored_kb,
        job_permille,
    };
    rack_screen::fill_data(&mut event.entity.data, &extras);
}

pub fn read_picks(nbt: &Compound) -> Vec<[i32; 3]> {
    match get(nbt, KEY_PICKS) {
        Some(Tag::List(list)) => list
            .iter()
            .filter_map(|t| match t {
                Tag::IntArray(v) if v.len() == 3 => Some([v[0], v[1], v[2]]),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub fn picks_tag(picks: &[[i32; 3]]) -> Tag {
    Tag::List(picks.iter().map(|p| Tag::IntArray(p.to_vec())).collect())
}

pub fn keys_link() -> &'static str {
    KEY_LINK
}
pub fn keys_picks() -> &'static str {
    KEY_PICKS
}
pub fn keys_role() -> &'static str {
    KEY_ROLE
}
pub fn keys_claim() -> &'static str {
    KEY_CLAIM
}
pub fn keys_modules() -> &'static str {
    KEY_MODULES
}
pub fn keys_temperature() -> &'static str {
    KEY_TEMPERATURE
}

// --- drawing it in the world (`ServerRackRenderer`) --------------------------------------------------

const FULL_BRIGHT: u32 = 0xF000F0;

fn submit(host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
    let Some(keys) = keys() else {
        return;
    };
    let nbt = &event.entity.nbt;
    let mut shown = [0; RACK_U];
    if let Some(Tag::IntArray(v)) = get(nbt, SYNC_SHOWN) {
        for (s, k) in shown.iter_mut().zip(v) {
            *s = (*k).clamp(0, KINDS.len() as i32);
        }
    }
    let lit = int(nbt, SYNC_LIT).unwrap_or(0);
    let facing = prop(host, event.state, "facing").unwrap_or_default();
    let aim = highlight(host, event.pos, &facing, &shown);
    if shown.iter().all(|k| *k == 0) && aim.is_none() {
        return;
    }
    let draw = &mut *event.draw;
    draw.push();
    draw.rotate_about([0.0, 1.0, 0.0], -yaw(&facing), [0.5, 0.5, 0.5]);
    let light = draw.light();
    for (u, k) in shown.iter().enumerate() {
        if *k <= 0 {
            continue;
        }
        let id = KINDS[(*k - 1) as usize].id;
        draw.push();
        draw.translate([0.0, (1.0 + 3.0 * u as f32) / 16.0, 0.0]);
        draw.block(keys.display, &[("module", id), ("lit", "false")]);
        if lit & (1 << u) != 0 {
            draw.set_light(FULL_BRIGHT);
            draw.block(keys.display, &[("module", id), ("lit", "true")]);
            draw.set_light(light);
        }
        draw.pop();
    }
    if let Some((kind, base, ok)) = aim {
        let size = KINDS[kind].height.to_string();
        draw.push();
        draw.translate([0.0, (1.0 + 3.0 * base as f32) / 16.0, 0.0]);
        draw.set_light(FULL_BRIGHT);
        draw.block(keys.highlight, &[("size", &size), ("ok", if ok { "true" } else { "false" })]);
        draw.set_light(light);
        draw.pop();
    }
    draw.pop();
}

/// Where a module in the main hand would go, while the crosshair is on this rack's front: its kind, base and
/// whether it fits. A misfit shows red from the aimed U.
fn highlight(host: &dyn ClientHost, lower: [i32; 3], facing: &str, shown: &[i32; RACK_U]) -> Option<(usize, usize, bool)> {
    let Some(CrosshairTarget::Block { pos, hit, .. }) = host.crosshair_target() else {
        return None;
    };
    let pos = [pos.x, pos.y, pos.z];
    if (pos != lower && pos != util::above(lower)) || hit.face != facing_vec(facing) {
        return None;
    }
    let h: &dyn Host = host;
    let stack = h.living(host.local_player()?.entity())?.hand_item(h, Hand::Main)?;
    let kind = modules::kind(&stack.item().id(h))?;
    let aimed = aimed_u(hit.point[1] - lower[1] as f64);
    Some(match target_base(shown, kind, aimed) {
        Some(base) => (kind, base, true),
        None => (kind, aimed.min(RACK_U - KINDS[kind].height), false),
    })
}

// --- the module items' tooltips (`RackModuleItem.appendHoverText`) ----------------------------------

pub struct ModuleTooltip;

const GRAY: u32 = util::tooltip_color(0xFFAAAAAA);
const DARK_GRAY: u32 = util::tooltip_color(0xFF555555);
const DARK_AQUA: u32 = util::tooltip_color(0xFF00AAAA);
const DARK_GREEN: u32 = util::tooltip_color(0xFF00AA00);

/// A translation with its `%s` filled in, on the client.
pub fn tr(host: &dyn ClientHost, key: &str, args: &[String]) -> String {
    let Some(text) = host.translate(key) else {
        return key.to_owned();
    };
    let mut out = String::new();
    let mut args = args.iter();
    let mut rest = text.as_str();
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let after = &rest[i + 1..];
        if let Some(stripped) = after.strip_prefix('s') {
            out.push_str(args.next().map(String::as_str).unwrap_or(""));
            rest = stripped;
        } else if let Some(stripped) = after.strip_prefix('%') {
            out.push('%');
            rest = stripped;
        } else if after.len() >= 3 && after.as_bytes()[0].is_ascii_digit() && &after[1..3] == "$s" {
            let n = (after.as_bytes()[0] - b'1') as usize;
            out.push_str(args.clone().nth(n).map(String::as_str).unwrap_or(""));
            rest = &after[3..];
        } else {
            out.push('%');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

#[mod_api::horizon_part]
impl ItemPart for ModuleTooltip {
    fn tooltip(&self, host: &dyn ClientHost, event: &mut TooltipEvent<'_>) {
        let h: &dyn Host = host;
        let Some(kind) = modules::kind(&event.stack.item().id(h)) else {
            return;
        };
        let k = &KINDS[kind];
        let m = racked_from_stack(event.stack, kind, 0);
        let mut lines: Vec<(String, u32)> = Vec::new();
        lines.push((tr(host, "juicetersgrid.module.size", &[k.height.to_string()]), GRAY));
        lines.push((tr(host, &format!("juicetersgrid.module.{}.tooltip", k.id), &[]), DARK_AQUA));
        for id in m.part_ids().into_iter().flatten() {
            let name = id.split_once(':').map_or(id.clone(), |(ns, path)| tr(host, &format!("item.{ns}.{path}"), &[]));
            lines.push((format!(" - {name}"), DARK_GRAY));
        }
        if !k.slots.is_empty() {
            lines.push((
                tr(host, "juicetersgrid.module.slots", &[m.filled().to_string(), k.slots.len().to_string()]),
                GRAY,
            ));
            lines.push((tr(host, "juicetersgrid.module.use", &[]), DARK_GRAY));
        }
        if k.ports > 0 {
            lines.push((tr(host, "juicetersgrid.module.ports", &[k.ports.to_string()]), GRAY));
        }
        if k.role == Role::Ups {
            lines.push((
                tr(host, "juicetersgrid.module.ups_charge", &[m.ups.to_string(), UPS_CAPACITY.to_string()]),
                GRAY,
            ));
        }
        if k.role == Role::Firewall {
            lines.push((tr(host, "juicetersgrid.module.fw_draw", &["8".to_owned(), "64".to_owned()]), GRAY));
        } else if k.own_draw > 0 {
            lines.push((tr(host, "juicetersgrid.module.draw", &[k.own_draw.to_string()]), GRAY));
        }
        if k.has_panel() {
            lines.push((tr(host, "juicetersgrid.module.panel_hint", &[]), DARK_GRAY));
        }
        if k.later {
            lines.push((tr(host, "juicetersgrid.milestone.later", &[]), DARK_GRAY));
        }
        let era = ["terminal", "rackmount", "modern"][k.shown_era.min(2) as usize];
        lines.push((tr(host, &format!("juicetersgrid.era.{era}"), &[]), DARK_GREEN));
        event.lines.extend(lines.into_iter().map(|(text, color)| (Text::literal(text), color)));
    }
}

/// A unit as `/jg network units` describes it.
pub fn unit_line(index: usize, unit: &grid::UnitInfo) -> String {
    let what = match unit.kind {
        UnitKind::Terminals => format!("{} Terminal Cabinet(s)", unit.racks.len()),
        UnitKind::Case => {
            let p = unit.racks[0];
            format!("case U{} of rack {}, {}, {}", unit.base + 1, p[0], p[1], p[2])
        }
        UnitKind::Rack => {
            let p = unit.racks[0];
            format!("switched rack {}, {}, {}", p[0], p[1], p[2])
        }
        UnitKind::Cluster => {
            let p = unit.racks[0];
            format!("cluster of {} racks, head {}, {}, {}", unit.racks.len(), p[0], p[1], p[2])
        }
    };
    let gpu = if unit.gpu > 0.0 { format!(" + {:.1} GPU (training)", unit.gpu) } else { String::new() };
    format!(
        " #{} {what}: {:.1} cyc/t{gpu}, 0/{} jobs, takes {}",
        index + 1,
        unit.compute,
        unit.slots,
        ROLES[(unit.role as usize).min(2)]
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(kind: &str, parts: &[&str]) -> Racked {
        filled(kind, parts).unwrap()
    }

    fn rack(list: Vec<Racked>) -> Vec<Racked> {
        let mut base = 0;
        list.into_iter()
            .map(|mut m| {
                m.base = base;
                base += m.kind().height;
                m
            })
            .collect()
    }

    fn pizza_box() -> Racked {
        module("pizza_box", &["cpu_32bit", "cpu_32bit", "ddr_dimm", "ddr_dimm", "hard_drive", "fan_tray"])
    }

    fn full(list: &[Racked]) -> RackRun {
        let passive = list.iter().map(|m| m.kind().passive_cooling).sum();
        let mut ups: Vec<i32> = list.iter().map(|m| m.ups).collect();
        run(&groups(list), passive, 20.0, 1.0, &mut ups)
    }

    #[test]
    fn a_rackmount_rack_computes_as_the_neoforge_one() {
        let list = rack(vec![
            module("rack_psu", &["server_psu", "server_psu"]),
            pizza_box(),
            pizza_box(),
            pizza_box(),
            pizza_box(),
        ]);
        let r = full(&list);
        assert_eq!((r.psu, r.demand), (320, 216));
        assert!((r.compute - 256.0).abs() < 1e-3);
        assert_eq!(r.jobs, 8);
        assert!((r.heat - 15.8).abs() < 0.05, "heat {}", r.heat);
        assert!((r.cooling - 20.0).abs() < 1e-3);
        assert!((heat::equilibrium(r.heat, r.cooling, 20.0) - 43.1).abs() < 0.1);
        assert_eq!(r.cases.len(), 4);
        // Every module lit; the status would be on.
        assert_eq!(r.lit, 0b1_0101_0101 | 1);
    }

    #[test]
    fn one_psu_short_shares_the_cap_evenly() {
        let list = rack(vec![module("rack_psu", &["server_psu"]), pizza_box(), pizza_box(), pizza_box(), pizza_box()]);
        let r = full(&list);
        assert_eq!(r.demand, 160);
        assert!((r.compute - 189.6).abs() < 0.1, "compute {}", r.compute);
        assert!((r.pf[1] - 0.7407).abs() < 1e-3);
    }

    #[test]
    fn a_full_mainframe_trains_on_its_gpus() {
        let list = rack(vec![module(
            "mainframe",
            &[
                "cpu_multicore", "cpu_multicore", "cpu_multicore", "cpu_multicore", "cpu_multicore", "cpu_multicore",
                "cpu_multicore", "cpu_multicore", "gpu_tensor", "gpu_tensor", "gpu_tensor", "gpu_tensor", "hbm_stack",
                "hbm_stack", "hbm_stack", "hbm_stack", "nvme_drive", "nvme_drive", "liquid_cooling_loop",
                "liquid_cooling_loop", "liquid_cooling_loop", "liquid_cooling_loop", "titanium_psu", "titanium_psu",
            ],
        )]);
        let r = full(&list);
        assert_eq!((r.psu, r.demand), (1280, 1204));
        assert!((r.compute - 2048.0).abs() < 1e-3);
        assert!((r.gpu - 4096.0).abs() < 1e-3);
        assert_eq!(r.jobs, 12);
        assert!((r.cooling - 56.0).abs() < 1e-3);
    }

    #[test]
    fn a_managed_psu_powers_high_cases_first() {
        let mut list = rack(vec![module("managed_psu", &["server_psu"]), pizza_box(), pizza_box(), pizza_box()]);
        list[1].priority = LOW;
        list[2].priority = HIGH;
        list[3].priority = OFF;
        let r = full(&list);
        // 160 FE/t: the PSU shelf (none), the High box in full (54), the Low box the rest; the Off box nothing.
        assert_eq!(r.pf[2], 1.0);
        assert!(r.pf[1] > 0.0 && r.pf[1] <= 1.0);
        assert_eq!(r.pf[3], 0.0);
        assert_eq!(r.demand, 108);
    }

    #[test]
    fn the_ups_covers_a_short_network() {
        let mut list = rack(vec![module("rack_psu", &["server_psu", "server_psu"]), pizza_box(), Racked::new(0, 8)]);
        list[2].ups = 1000;
        let passive = 0.0;
        let mut ups: Vec<i32> = list.iter().map(|m| m.ups).collect();
        let r = run(&groups(&list), passive, 20.0, 0.0, &mut ups);
        assert_eq!(r.ups_out, 54);
        assert_eq!(ups[2], 946);
        assert!((r.pf[1] - 1.0).abs() < 1e-6);
        receive(&mut list, 500);
        assert_eq!(list[2].ups, 1100);
    }

    #[test]
    fn modules_slide_down_to_fit_where_aimed() {
        let mut shown = [0; RACK_U];
        let psu = modules::kind("rack_psu").unwrap();
        assert_eq!(aimed_u(0.0), 0);
        assert_eq!(aimed_u(5.0 / 16.0), 1);
        assert_eq!(aimed_u(1.99), 9);
        assert_eq!(target_base(&shown, psu, 9), Some(8));
        assert_eq!(target_base(&shown, psu, 0), Some(0));
        shown[3] = psu as i32 + 1;
        assert_eq!(base_of(&shown, 4), Some(3));
        assert_eq!(base_of(&shown, 5), None);
        assert_eq!(target_base(&shown, psu, 4), None);
        assert_eq!(target_base(&shown, psu, 5), Some(5));
        let mainframe = modules::kind("mainframe").unwrap();
        assert_eq!(target_base(&[0; RACK_U], mainframe, 6), Some(0));
        assert_eq!(target_base(&shown, mainframe, 6), None);
    }

    #[test]
    fn saved_modules_load_back() {
        let mut list = rack(vec![pizza_box(), Racked::new(0, 8)]);
        list[1].ups = 1234;
        list[0].priority = HIGH;
        let mut nbt = Compound::new();
        put(&mut nbt, KEY_MODULES, modules_tag(&list));
        assert_eq!(load_modules(&nbt), list);
    }
}
