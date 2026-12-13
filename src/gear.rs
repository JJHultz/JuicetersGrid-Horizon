//! Gear that keeps growing (docs/GEAR.md): what a piece of gear remembers, and the numbers it works by.
//!
//! Everything is one component on the stack, `juicetersgrid:gear`, so it goes wherever the gear goes: into a chest,
//! to another player, back into a fabricator for its next version. The version itself is the item (Switchblade,
//! Managed Switchblade, Core Switchblade). Nothing here asks the game anything; [`crate::switchblade`] does that.

use std::collections::BTreeMap;

use mod_api::{Compound, ItemStack, Tag};

use crate::content::{self, PartType};
use crate::util::MOD;

pub const GEAR: &str = "juicetersgrid:gear";
const TOOL: &str = "minecraft:tool";

// --- the line --------------------------------------------------------------------------------------------

/// One version of a line: its item and the numbers it has while it's powered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Version {
    pub item: &'static str,
    pub durability: u32,
    /// Attack damage closed and open.
    pub closed: f64,
    pub open: f64,
    /// Mining speed open.
    pub mining: f32,
    /// How far the overclock dial turns.
    pub max_overclock: u8,
    /// FE it holds with no power part.
    pub capacity: i32,
    /// FE/t the Patch Bay charges it at.
    pub charge_rate: i32,
    /// The newest era of rack part that fits.
    pub era: u8,
}

pub const VERSIONS: [Version; 3] = [
    Version {
        item: "switchblade",
        durability: 500,
        closed: 6.5,
        open: 5.0,
        mining: 7.0,
        max_overclock: 0,
        capacity: 0,
        charge_rate: 0,
        era: 0,
    },
    Version {
        item: "managed_switchblade",
        durability: 1400,
        closed: 7.5,
        open: 6.0,
        mining: 8.5,
        max_overclock: 3,
        capacity: 20_000,
        charge_rate: 80,
        era: 1,
    },
    Version {
        item: "core_switchblade",
        durability: 2600,
        closed: 9.0,
        open: 7.5,
        mining: 10.0,
        max_overclock: 5,
        capacity: 60_000,
        charge_rate: 320,
        era: 2,
    },
];

/// 1 to 3 for a Switchblade's item id, whichever version it is.
pub fn version_of(item_id: &str) -> Option<u8> {
    let name = item_id.strip_prefix(MOD)?.strip_prefix(':')?;
    VERSIONS.iter().position(|v| v.item == name).map(|i| i as u8 + 1)
}

pub fn version(v: u8) -> &'static Version {
    &VERSIONS[usize::from(v.clamp(1, 3)) - 1]
}

/// Something fitted at the Patch Bay. Its id is its research node's.
#[derive(Clone, Copy, Debug)]
pub struct Patch {
    pub id: &'static str,
    /// The version it came out for: older gear can't take it, newer gear can.
    pub version: u8,
    pub cost: &'static [(&'static str, u32)],
}

pub const OILED_HINGES: usize = 0;
pub const WIDE_ARC: usize = 1;
pub const HARD_TIP: usize = 2;
pub const BATCH_JOB: usize = 3;
pub const BLADE_SERVER: usize = 4;
pub const TURBO_BUTTON: usize = 5;
pub const DIRECT_MEMORY: usize = 6;
pub const LOSSLESS_LOSSY: usize = 7;
pub const REGENERATIVE: usize = 8;
pub const DETACHED: usize = 9;

pub const PATCHES: [Patch; 10] = [
    Patch { id: "oiled_hinges", version: 1, cost: &[("juicetersgrid:microchip", 2), ("minecraft:slime_ball", 2)] },
    Patch { id: "wide_arc", version: 1, cost: &[("juicetersgrid:microchip", 4), ("minecraft:iron_ingot", 8)] },
    Patch { id: "hard_tip", version: 1, cost: &[("juicetersgrid:microchip", 4), ("minecraft:diamond", 3)] },
    Patch { id: "batch_job", version: 2, cost: &[("juicetersgrid:microchip", 8), ("minecraft:piston", 2)] },
    Patch { id: "blade_server", version: 2, cost: &[("juicetersgrid:microchip", 8), ("minecraft:quartz", 8)] },
    Patch {
        id: "turbo_button",
        version: 2,
        cost: &[("juicetersgrid:microchip", 8), ("minecraft:stone_button", 1), ("minecraft:redstone_block", 2)],
    },
    Patch {
        id: "direct_memory_access",
        version: 2,
        cost: &[("juicetersgrid:microchip", 8), ("juicetersgrid:ddr_dimm", 1), ("minecraft:hopper", 1)],
    },
    Patch {
        id: "lossless_lossy",
        version: 2,
        cost: &[("juicetersgrid:microchip", 8), ("juicetersgrid:hard_drive", 1), ("minecraft:lapis_lazuli", 16)],
    },
    Patch {
        id: "regenerative_hinges",
        version: 3,
        cost: &[("juicetersgrid:nano_chip", 4), ("minecraft:amethyst_shard", 8)],
    },
    Patch {
        id: "detached_process",
        version: 3,
        cost: &[("juicetersgrid:nano_chip", 8), ("minecraft:ender_pearl", 4)],
    },
];

pub fn is_fork(patch: usize) -> bool {
    patch == BATCH_JOB || patch == BLADE_SERVER
}

pub fn patch_by_id(id: &str) -> Option<usize> {
    PATCHES.iter().position(|p| p.id == id)
}

// --- numbers shared by the whole line --------------------------------------------------------------------

pub const FOLD_TICKS: i64 = 8;
pub const OILED_FOLD_TICKS: i64 = 4;
/// How long after a fold the first hit still does half again as much (Oiled Hinges).
pub const SNAP_TICKS: i64 = 40;
pub const SNAP_BONUS: f32 = 1.5;
pub const CLOSED_SPEED: f64 = 1.6;
pub const OPEN_SPEED: f64 = 1.3;
/// FE a block or a hit costs before overclocking.
pub const ACTION_COST: i32 = 20;
pub const LUNGE_COST: i32 = 200;
pub const LUNGE_COOLDOWN: i32 = 30;
/// How long after a lunge a hit still gets its bonus.
pub const LUNGE_TICKS: i64 = 20;
pub const LUNGE_BONUS: f32 = 1.25;
pub const TURBO_COST: i32 = 2_000;
pub const TURBO_TICKS: i64 = 100;
pub const TURBO_COOLDOWN: i64 = 900;
pub const TURBO_SPEED: f64 = 12.0;
pub const DETACH_COST: i32 = 5_000;
pub const DETACH_TICKS: i64 = 200;
pub const DETACH_COOLDOWN: i64 = 1_200;
/// FE that Regenerative Hinges put back: a fold (at most once a second), and a mob finished off.
pub const REGEN_FOLD: i32 = 50;
pub const REGEN_KILL: i32 = 500;
/// Each mob past the first caught in a Blade Server's sweep adds this much, up to [`SWEEP_GROWTH_MAX`].
pub const SWEEP_GROWTH: f32 = 0.10;
pub const SWEEP_GROWTH_MAX: f32 = 0.50;
pub const OVERCLOCK_MINING: f32 = 0.15;
pub const OVERCLOCK_COOLDOWN: f64 = 0.10;
pub const OVERHEAT: f32 = 100.0;
pub const COOL_ENOUGH: f32 = 40.0;
/// Heat per block or hit, by overclock step.
const HEAT: [f32; 6] = [0.0, 1.0, 2.5, 4.5, 7.0, 10.0];
pub const HABIT_BLOCKS: i32 = 500;
pub const HABIT_MOBS: i32 = 100;
pub const HABITS: usize = 3;
pub const HABIT_BONUS: f32 = 1.10;
/// Things it keeps count of at once. Past that, the least used is forgotten.
const TRACKED: usize = 16;

// What the Batch Job fork mines (`Gear::mode`).
// 0 is 3x3.
pub const MODE_VEIN: u8 = 1;
pub const MODE_SINGLE: u8 = 2;
// What Lossless / Lossy does to drops (`Gear::loot`).
pub const LOOT_LOSSLESS: u8 = 0;
// 1 is Lossy: whatever the other two aren't.
pub const LOOT_PLAIN: u8 = 2;

/// The three rack parts powered gear takes, in the Patch Bay's order.
pub const PART_KINDS: [PartType; 3] = [PartType::Cpu, PartType::Psu, PartType::Cooling];

// --- what one piece of gear remembers --------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gear {
    pub open: bool,
    /// Game time its last fold started.
    pub fold_at: i64,
    /// The next hit is the first since it folded.
    pub snap: bool,
    /// Bit per [`PATCHES`] entry.
    pub patches: u32,
    pub charge: i32,
    /// Heat when last used, at game time `heat_at`; it cools from there ([`Gear::heat_now`]).
    pub heat: f32,
    pub heat_at: i64,
    /// Overheated: half speed until it's cool enough.
    pub hot: bool,
    pub overclock: u8,
    /// Item paths of the CPU, power supply and cooler fitted ("" for none).
    pub parts: [String; 3],
    pub turbo: bool,
    pub turbo_at: i64,
    pub detached: bool,
    pub detach_at: i64,
    pub lunge_at: i64,
    pub mode: u8,
    pub loot: u8,
    /// Managed Switchblades fold by themselves unless this is set.
    pub manual: bool,
    /// How often each thing was mined or beaten (`block:<id>`, `mob:<id>`).
    pub counts: BTreeMap<String, i32>,
}

impl Gear {
    /// New gear of version `v`: its battery is full.
    pub fn fresh(v: u8) -> Gear {
        Gear { charge: version(v).capacity, fold_at: -1000, turbo_at: -10_000, detach_at: -10_000, lunge_at: -1000, ..Gear::default() }
    }

    pub fn has(&self, patch: usize) -> bool {
        self.patches & (1 << patch) != 0
    }

    pub fn fit(&mut self, patch: usize) {
        if is_fork(patch) {
            self.patches &= !(1 << BATCH_JOB | 1 << BLADE_SERVER);
        }
        self.patches |= 1 << patch;
    }

    /// A fork's ability: the one picked at version 2, both from version 3.
    pub fn forked(&self, v: u8, fork: usize) -> bool {
        v >= 3 || (v == 2 && self.has(fork))
    }

    /// Runs on power, and has some.
    pub fn powered(&self, v: u8) -> bool {
        v >= 2 && self.charge > 0
    }

    /// Whether it's a pickaxe now. With its blades away, the hilt stands in for both shapes.
    pub fn digs(&self) -> bool {
        self.open || self.detached
    }

    pub fn fold_ticks(&self) -> i64 {
        if self.has(OILED_HINGES) { OILED_FOLD_TICKS } else { FOLD_TICKS }
    }

    pub fn folding(&self, now: i64) -> bool {
        (0..self.fold_ticks()).contains(&(now - self.fold_at))
    }

    /// The hit now is the first after a fold that has just ended.
    pub fn snaps(&self, now: i64) -> bool {
        let since = now - self.fold_at - self.fold_ticks();
        self.has(OILED_HINGES) && self.snap && (0..=SNAP_TICKS).contains(&since)
    }

    fn part(&self, slot: usize) -> Option<content::PartStats> {
        let name = &self.parts[slot];
        if name.is_empty() { None } else { content::part(&format!("{MOD}:{name}")) }
    }

    /// FE it can hold: its own, and 300 for each FE/t its power supply gives.
    pub fn capacity(&self, v: u8) -> i32 {
        if v < 2 { 0 } else { version(v).capacity + self.part(1).map_or(0, |p| p.psu_fe_t * 300) }
    }

    /// Mining speed its CPU adds, as a fraction.
    pub fn cpu_bonus(&self) -> f32 {
        match self.part(0).map_or(0, |p| p.compute) {
            0 => 0.0,
            1..=8 => 0.03,
            9..=16 => 0.05,
            17..=32 => 0.08,
            33..=64 => 0.12,
            65..=256 => 0.18,
            _ => 0.25,
        }
    }

    /// Heat it loses in a second.
    pub fn cooling(&self) -> f32 {
        2.0 + 1.2 * self.part(2).map_or(0.0, |p| p.cooling)
    }

    pub fn heat_now(&self, now: i64) -> f32 {
        (self.heat - self.cooling() * (now - self.heat_at).max(0) as f32 / 20.0).max(0.0)
    }

    /// The dial's step that counts: none without power.
    pub fn step(&self, v: u8) -> u8 {
        if self.powered(v) { self.overclock.min(version(v).max_overclock) } else { 0 }
    }

    pub fn action_cost(&self, v: u8) -> i32 {
        ACTION_COST * (1 + i32::from(self.step(v)))
    }

    /// `n` blocks or hits: their power and heat. True when that overheated it.
    pub fn work(&mut self, v: u8, n: u32, now: i64) -> bool {
        if !self.powered(v) || n == 0 {
            return false;
        }
        let step = self.step(v);
        self.charge = (self.charge - self.action_cost(v).saturating_mul(n as i32)).max(0);
        let heat = HEAT[usize::from(step)];
        if heat == 0.0 {
            return false;
        }
        self.heat = (self.heat_now(now) + heat * n as f32).min(OVERHEAT);
        self.heat_at = now;
        let over = !self.hot && self.heat >= OVERHEAT;
        self.hot |= over;
        over
    }

    /// Damage with nothing but its version and shape.
    pub fn damage(&self, v: u8) -> f64 {
        let numbers = version(if self.powered(v) { v } else { 1 });
        if self.open { numbers.open } else { numbers.closed }
    }

    /// Attacks per second.
    pub fn attack_speed(&self, v: u8) -> f64 {
        if self.turbo && self.powered(v) {
            return TURBO_SPEED;
        }
        let base = if self.open { OPEN_SPEED } else { CLOSED_SPEED };
        let quick = base / (1.0 - OVERCLOCK_COOLDOWN * f64::from(self.step(v)));
        if self.hot { base * 0.5 } else { quick }
    }

    /// What its digging speed is multiplied by: the tool component always digs as version 1 does.
    pub fn dig_factor(&self, v: u8, block: &str, now: i64) -> f32 {
        let mut f = 1.0;
        if self.powered(v) {
            f *= version(v).mining / VERSIONS[0].mining;
            f *= 1.0 + self.cpu_bonus();
            f *= 1.0 + OVERCLOCK_MINING * f32::from(self.step(v));
        }
        if self.hot {
            f *= 0.5;
        }
        if self.folding(now) {
            f *= 0.25;
        }
        if self.is_habit(&format!("block:{block}")) {
            f *= HABIT_BONUS;
        }
        f
    }

    /// What a hit on a `kind` is multiplied by, from everything that isn't its version or shape.
    pub fn hit_factor(&self, kind: &str, now: i64) -> f32 {
        let mut f = 1.0;
        if self.folding(now) {
            f *= 0.5;
        }
        if self.snaps(now) {
            f *= SNAP_BONUS;
        }
        if (0..=LUNGE_TICKS).contains(&(now - self.lunge_at)) {
            f *= LUNGE_BONUS;
        }
        if self.detached {
            f *= 0.5;
        }
        if self.is_habit(&format!("mob:{kind}")) {
            f *= HABIT_BONUS;
        }
        f
    }

    // --- habits ---

    fn threshold(key: &str) -> i32 {
        if key.starts_with("mob:") { HABIT_MOBS } else { HABIT_BLOCKS }
    }

    /// The things it has learned, most used first: the three it has the most experience with, measured against
    /// what each takes to learn.
    pub fn habits(&self) -> Vec<(&str, i32)> {
        let mut done: Vec<(&str, i32)> =
            self.counts.iter().filter(|(k, n)| **n >= Self::threshold(k)).map(|(k, n)| (k.as_str(), *n)).collect();
        let worth = |k: &str, n: i32| i64::from(n) * i64::from(HABIT_BLOCKS / Self::threshold(k));
        done.sort_by(|a, b| worth(b.0, b.1).cmp(&worth(a.0, a.1)).then(a.0.cmp(b.0)));
        done.truncate(HABITS);
        done
    }

    pub fn is_habit(&self, key: &str) -> bool {
        self.counts.get(key).is_some_and(|n| *n >= Self::threshold(key)) && self.habits().iter().any(|(k, _)| *k == key)
    }

    /// Counts one more of `key`. True when that made it a habit.
    pub fn practise(&mut self, key: &str, n: i32) -> bool {
        let before = self.is_habit(key);
        let count = self.counts.entry(key.to_owned()).or_insert(0);
        *count = count.saturating_add(n).min(1_000_000);
        if self.counts.len() > TRACKED {
            let least = self.counts.iter().filter(|(k, _)| *k != key).min_by_key(|(k, n)| {
                i64::from(**n) * i64::from(HABIT_BLOCKS / Self::threshold(k))
            });
            if let Some(k) = least.map(|(k, _)| k.clone()) {
                self.counts.remove(&k);
            }
        }
        !before && self.is_habit(key)
    }

    // --- the name on its box ---

    /// "2.3": its version, and how many of that version's patches it has.
    pub fn version_text(&self, v: u8) -> String {
        let fitted = (0..PATCHES.len()).filter(|&i| !is_fork(i) && PATCHES[i].version == v && self.has(i)).count();
        format!("{v}.{fitted}")
    }
}

// --- the component ---------------------------------------------------------------------------------------

struct GearData;

impl mod_api::Component for GearData {
    type Value = Gear;

    fn id(&self) -> &str {
        GEAR
    }

    fn decode(&self, value: &Tag) -> Option<Gear> {
        matches!(value, Tag::Compound(_)).then(|| decode(value))
    }

    fn encode(&self, value: Gear) -> Tag {
        Tag::Compound(encode(&value))
    }
}

fn int(tag: &Tag, key: &str) -> i64 {
    match tag.get(key) {
        Some(Tag::Long(v)) => *v,
        Some(Tag::Int(v)) => i64::from(*v),
        Some(Tag::Short(v)) => i64::from(*v),
        Some(Tag::Byte(v)) => i64::from(*v),
        _ => 0,
    }
}

fn float(tag: &Tag, key: &str) -> f32 {
    let v = match tag.get(key) {
        Some(Tag::Float(bits)) => f32::from_bits(*bits),
        Some(Tag::Double(bits)) => f64::from_bits(*bits) as f32,
        _ => 0.0,
    };
    if v.is_finite() { v } else { 0.0 }
}

fn decode(tag: &Tag) -> Gear {
    let mut g = Gear {
        open: int(tag, "open") != 0,
        fold_at: int(tag, "fold_at"),
        snap: int(tag, "snap") != 0,
        charge: int(tag, "charge").clamp(0, i64::from(i32::MAX)) as i32,
        heat: float(tag, "heat").clamp(0.0, OVERHEAT),
        heat_at: int(tag, "heat_at"),
        hot: int(tag, "hot") != 0,
        overclock: int(tag, "overclock").clamp(0, 5) as u8,
        turbo: int(tag, "turbo") != 0,
        turbo_at: int(tag, "turbo_at"),
        detached: int(tag, "detached") != 0,
        detach_at: int(tag, "detach_at"),
        lunge_at: int(tag, "lunge_at"),
        mode: int(tag, "mode").clamp(0, 2) as u8,
        loot: int(tag, "loot").clamp(0, 2) as u8,
        manual: int(tag, "manual") != 0,
        ..Gear::default()
    };
    if let Some(Tag::List(list)) = tag.get("patches") {
        for item in list {
            if let Tag::String(id) = item
                && let Some(i) = patch_by_id(&id.to_string_lossy())
            {
                g.patches |= 1 << i;
            }
        }
    }
    for (i, key) in ["cpu", "power", "cooler"].iter().enumerate() {
        if let Some(Tag::String(name)) = tag.get(key) {
            g.parts[i] = name.to_string_lossy();
        }
    }
    if let Some(Tag::Compound(counts)) = tag.get("counts") {
        for (key, n) in counts {
            if let Tag::Int(n) = n {
                g.counts.insert(key.to_string_lossy(), *n);
            }
        }
    }
    g
}

fn encode(g: &Gear) -> Compound {
    let mut c = Compound::new();
    let mut put = |key: &str, value: Tag| {
        c.insert(key.into(), value);
    };
    for (key, on) in
        [("open", g.open), ("snap", g.snap), ("hot", g.hot), ("turbo", g.turbo), ("detached", g.detached), ("manual", g.manual)]
    {
        if on {
            put(key, Tag::Byte(1));
        }
    }
    for (key, at) in [
        ("fold_at", g.fold_at),
        ("heat_at", g.heat_at),
        ("turbo_at", g.turbo_at),
        ("detach_at", g.detach_at),
        ("lunge_at", g.lunge_at),
    ] {
        put(key, Tag::Long(at));
    }
    put("charge", Tag::Int(g.charge));
    put("heat", Tag::Float(g.heat.to_bits()));
    put("overclock", Tag::Byte(g.overclock as i8));
    put("mode", Tag::Byte(g.mode as i8));
    put("loot", Tag::Byte(g.loot as i8));
    let patches = (0..PATCHES.len()).filter(|&i| g.has(i)).map(|i| Tag::String(PATCHES[i].id.into())).collect();
    put("patches", Tag::List(patches));
    for (i, key) in ["cpu", "power", "cooler"].iter().enumerate() {
        if !g.parts[i].is_empty() {
            put(key, Tag::String(g.parts[i].as_str().into()));
        }
    }
    let mut counts = Compound::new();
    for (key, n) in &g.counts {
        counts.insert(key.as_str().into(), Tag::Int(*n));
    }
    put("counts", Tag::Compound(counts));
    c
}

/// What the gear in `stack` remembers; new gear of version `v` if it has nothing yet.
pub fn read(stack: &ItemStack, v: u8) -> Gear {
    stack.get(&GearData).unwrap_or_else(|| Gear::fresh(v))
}

/// Puts `gear` on its stack, with the digging rules that go with its shape.
pub fn write(stack: &mut ItemStack, gear: Gear, v: u8) {
    let mut patch = Compound::new();
    patch.insert(TOOL.into(), tool(&gear, v));
    let _ = stack.set(&GearData, gear);
    let _ = stack.apply_components(&patch);
}

/// Whether the stack has taken all the wear it can: gear shuts down there instead of breaking.
pub fn shut_down(stack: &ItemStack, v: u8) -> bool {
    stack.damage() + 1 >= version(v).durability
}

/// The `minecraft:tool` of its shape. Closed, it's a sword. Open, it's a pickaxe, of the tier its tip is.
fn tool(gear: &Gear, v: u8) -> Tag {
    let rule = |blocks: &str, speed: Option<f32>, drops: Option<bool>| {
        let mut r = Compound::new();
        r.insert("blocks".into(), Tag::String(blocks.into()));
        if let Some(speed) = speed {
            r.insert("speed".into(), Tag::Float(speed.to_bits()));
        }
        if let Some(drops) = drops {
            r.insert("correct_for_drops".into(), Tag::Byte(drops as i8));
        }
        Tag::Compound(r)
    };
    let mut c = Compound::new();
    let rules = if gear.digs() {
        let tier = match v {
            3 => "netherite",
            _ if gear.has(HARD_TIP) => "diamond",
            _ => "iron",
        };
        vec![
            rule(&format!("#minecraft:incorrect_for_{tier}_tool"), None, Some(false)),
            rule("#minecraft:mineable/pickaxe", Some(VERSIONS[0].mining), Some(true)),
        ]
    } else {
        vec![
            rule("minecraft:cobweb", Some(15.0), Some(true)),
            rule("#minecraft:sword_efficient", Some(1.5), None),
        ]
    };
    c.insert("rules".into(), Tag::List(rules));
    c.insert("damage_per_block".into(), Tag::Int(if gear.digs() { 1 } else { 2 }));
    c.insert("can_destroy_blocks_in_creative".into(), Tag::Byte(gear.digs() as i8));
    Tag::Compound(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn managed() -> Gear {
        Gear::fresh(2)
    }

    #[test]
    fn versions_have_the_plans_numbers() {
        assert_eq!(version_of("juicetersgrid:switchblade"), Some(1));
        assert_eq!(version_of("juicetersgrid:core_switchblade"), Some(3));
        assert_eq!(version_of("minecraft:iron_sword"), None);
        let mut g = Gear::fresh(1);
        assert_eq!((g.damage(1), g.attack_speed(1)), (6.5, 1.6));
        g.open = true;
        assert_eq!(g.damage(1), 5.0);
        assert_eq!(Gear::fresh(2).damage(2), 7.5);
        assert_eq!(Gear::fresh(3).damage(3), 9.0);
    }

    #[test]
    fn gear_without_charge_works_as_version_one() {
        let mut g = Gear { charge: 0, overclock: 5, ..Gear::fresh(3) };
        g.parts[0] = "cpu_chiplet".into();
        assert_eq!((g.damage(3), g.attack_speed(3)), (6.5, 1.6));
        assert_eq!(g.dig_factor(3, "minecraft:stone", 0), 1.0);
        assert!(!g.work(3, 100, 0));
    }

    #[test]
    fn overclocking_is_faster_costs_more_and_overheats() {
        let mut g = managed();
        let slow = g.dig_factor(2, "minecraft:stone", 0);
        g.overclock = 3;
        assert!((g.dig_factor(2, "minecraft:stone", 0) / slow - 1.45).abs() < 1e-4);
        assert!((1.6 / g.attack_speed(2) - 0.7).abs() < 1e-9);
        assert_eq!(g.action_cost(2), 80);
        // Version 2 stops at step 3, however far the dial was turned.
        g.overclock = 5;
        assert_eq!(g.step(2), 3);
        let mut hits = 0;
        while !g.work(2, 1, 0) {
            hits += 1;
            assert!(hits < 100);
        }
        assert!(g.hot);
        assert!((g.attack_speed(2) - 0.8).abs() < 1e-9);
        assert!(g.dig_factor(2, "minecraft:stone", 0) < slow);
        // 2 a second with no cooler: 30 seconds to come down from 100 to 40.
        assert!(g.heat_now(20 * 29) > COOL_ENOUGH);
        assert!(g.heat_now(20 * 30) <= COOL_ENOUGH);
        g.parts[2] = "heat_pipe_cooler".into();
        assert!(g.heat_now(20 * 6) <= COOL_ENOUGH);
    }

    #[test]
    fn a_better_power_supply_holds_more() {
        let mut g = managed();
        assert_eq!(g.capacity(2), 20_000);
        g.parts[1] = "server_psu".into();
        assert_eq!(g.capacity(2), 68_000);
        assert_eq!(g.capacity(1), 0);
    }

    #[test]
    fn forks_replace_each_other_until_version_three() {
        let mut g = managed();
        assert!(!g.forked(2, BATCH_JOB) && !g.forked(2, BLADE_SERVER));
        g.fit(BATCH_JOB);
        g.fit(BLADE_SERVER);
        assert!(!g.forked(2, BATCH_JOB) && g.forked(2, BLADE_SERVER));
        assert!(g.forked(3, BATCH_JOB) && g.forked(3, BLADE_SERVER));
        assert!(!g.forked(1, BLADE_SERVER));
    }

    #[test]
    fn the_version_counts_its_own_patches() {
        let mut g = managed();
        assert_eq!(g.version_text(2), "2.0");
        g.fit(OILED_HINGES);
        g.fit(BATCH_JOB);
        assert_eq!((g.version_text(1), g.version_text(2)), ("1.1".into(), "2.0".into()));
        g.fit(TURBO_BUTTON);
        assert_eq!(g.version_text(2), "2.1");
    }

    #[test]
    fn the_first_hit_after_a_fold_does_more() {
        let mut g = Gear { fold_at: 100, snap: true, ..Gear::fresh(1) };
        assert!(g.folding(107) && !g.folding(108));
        assert!(!g.snaps(110), "only with Oiled Hinges");
        g.fit(OILED_HINGES);
        assert!(g.folding(103) && !g.folding(104));
        assert!(!g.snaps(103) && g.snaps(104) && g.snaps(144) && !g.snaps(145));
        assert_eq!(g.hit_factor("minecraft:zombie", 104), SNAP_BONUS);
        g.snap = false;
        assert_eq!(g.hit_factor("minecraft:zombie", 104), 1.0);
    }

    #[test]
    fn it_learns_what_it_does_most() {
        let mut g = Gear::fresh(1);
        assert!(!g.practise("block:minecraft:stone", 499));
        assert!(g.practise("block:minecraft:stone", 1));
        assert!((g.dig_factor(1, "minecraft:stone", 0) - HABIT_BONUS).abs() < 1e-6);
        assert_eq!(g.dig_factor(1, "minecraft:dirt", 0), 1.0);
        for kind in ["zombie", "skeleton"] {
            assert!(g.practise(&format!("mob:minecraft:{kind}"), 150));
        }
        assert!(!g.practise("block:minecraft:stone", 100));
        assert_eq!(g.habits().len(), 3);
        // A fourth only counts once it's used more than one of the three.
        assert!(!g.practise("block:minecraft:granite", 500));
        assert!(g.practise("block:minecraft:granite", 300));
        assert!(!g.is_habit("block:minecraft:stone"));
        // It doesn't keep count of everything it ever touched.
        for i in 0..100 {
            g.practise(&format!("block:test:{i}"), 1);
        }
        assert!(g.counts.len() <= TRACKED);
        assert!(g.is_habit("block:minecraft:granite"));
    }

    #[test]
    fn gear_reads_back_as_it_was_written() {
        let mut g = Gear { open: true, snap: true, hot: true, heat: 55.5, heat_at: 9, overclock: 4, loot: 1, ..Gear::fresh(3) };
        g.fit(DETACHED);
        g.fit(BATCH_JOB);
        g.parts = ["cpu_multicore".into(), "titanium_psu".into(), String::new()];
        g.practise("mob:minecraft:creeper", 12);
        assert_eq!(decode(&Tag::Compound(encode(&g))), g);
        // Something that isn't gear, or came from a newer version, still reads.
        assert_eq!(decode(&Tag::Compound(Compound::new())).overclock, 0);
    }
}
