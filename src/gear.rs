//! Gear that keeps growing (docs/GEAR.md): what a piece of gear remembers, and the numbers it works by.
//!
//! Everything is one component on the stack, `juicetersgrid:gear`, so it goes wherever the gear goes: into a chest,
//! to another player, back into a fabricator for its next version. Which line it is and which version is the item
//! itself ([`Kind`]). Nothing here asks the game anything; [`crate::gear_item`] and each line's own module do that.

use std::collections::{BTreeMap, BTreeSet};

use mod_api::{Compound, ItemStack, Tag};

use crate::content::{self, PartType};
use crate::util::MOD;

pub const GEAR: &str = "juicetersgrid:gear";
const TOOL: &str = "minecraft:tool";

// --- the lines -------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Line {
    Switchblade,
    Microkernel,
    PatchCable,
    SafeBoots,
    NumPad,
}

/// One version of a line: its item and the numbers it has while it's powered.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Version {
    pub item: &'static str,
    pub durability: u32,
    /// Each of its shapes' attack damage and attacks per second. None for what isn't held to hit with.
    pub hits: &'static [[f64; 2]],
    /// Mining speed of the shapes that dig.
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

/// The numbers every line shares: wear, dial, battery and charging, by version.
const fn version_1(item: &'static str, hits: &'static [[f64; 2]], mining: f32) -> Version {
    Version { item, durability: 500, hits, mining, max_overclock: 0, capacity: 0, charge_rate: 0, era: 0 }
}

const fn version_2(item: &'static str, hits: &'static [[f64; 2]], mining: f32) -> Version {
    Version { item, durability: 1400, hits, mining, max_overclock: 3, capacity: 20_000, charge_rate: 80, era: 1 }
}

const fn version_3(item: &'static str, hits: &'static [[f64; 2]], mining: f32) -> Version {
    Version { item, durability: 2600, hits, mining, max_overclock: 5, capacity: 60_000, charge_rate: 320, era: 2 }
}

const SWITCHBLADE: [Version; 3] = [
    // Closed, open.
    version_1("switchblade", &[[6.5, 1.6], [5.0, 1.3]], 7.0),
    version_2("managed_switchblade", &[[7.5, 1.6], [6.0, 1.3]], 8.5),
    version_3("core_switchblade", &[[9.0, 1.6], [7.5, 1.3]], 10.0),
];

const MICROKERNEL: [Version; 3] = [
    // Axe, shovel, hoe, shears, lighter, bucket.
    version_1("microkernel", &[[9.0, 0.9], [4.5, 1.0], [2.0, 3.0], [2.0, 2.0], [2.0, 2.0], [2.0, 2.0]], 7.0),
    version_2("swiss_army_kernel", &[[10.0, 1.0], [5.5, 1.1], [2.5, 3.0], [2.5, 2.0], [2.5, 2.0], [2.5, 2.0]], 8.5),
    version_3("monolithic_kernel", &[[11.0, 1.1], [6.5, 1.2], [3.0, 3.0], [3.0, 2.0], [3.0, 2.0], [3.0, 2.0]], 10.0),
];

const PATCH_CABLE: [Version; 3] = [
    version_1("patch_cable", &[[5.0, 1.2]], 1.0),
    version_2("cat_6_o_nine_tails", &[[6.5, 1.3]], 1.0),
    version_3("fiber_optic", &[[8.0, 2.2]], 1.0),
];

const SAFE_BOOTS: [Version; 3] =
    [version_1("safe_boots", &[], 1.0), version_2("dual_boots", &[], 1.0), version_3("reboots", &[], 1.0)];

const NUM_PAD: [Version; 3] =
    [version_1("num_pad", &[], 1.0), version_2("macro_pad", &[], 1.0), version_3("mechanical_keyboard", &[], 1.0)];

impl Line {
    pub const ALL: [Line; 5] = [Line::Switchblade, Line::Microkernel, Line::PatchCable, Line::SafeBoots, Line::NumPad];

    pub const fn versions(self) -> &'static [Version; 3] {
        match self {
            Line::Switchblade => &SWITCHBLADE,
            Line::Microkernel => &MICROKERNEL,
            Line::PatchCable => &PATCH_CABLE,
            Line::SafeBoots => &SAFE_BOOTS,
            Line::NumPad => &NUM_PAD,
        }
    }

    /// Its patches' places in [`PATCHES`].
    pub const fn patches(self) -> std::ops::Range<usize> {
        match self {
            Line::Switchblade => OILED_HINGES..DETACHED + 1,
            Line::Microkernel => CROP_TOOL..KERNEL_PANIC + 1,
            Line::PatchCable => EXTENSION_CORD..DARK_FIBER + 1,
            Line::SafeBoots => SOFT_RESET..SAFE_MODE + 1,
            Line::NumPad => DOUBLE_SHOT..KEY_REPEAT + 1,
        }
    }

    /// The two patches version 2 chooses between.
    pub const fn forks(self) -> [usize; 2] {
        match self {
            Line::Switchblade => [BATCH_JOB, BLADE_SERVER],
            Line::Microkernel => [TREE_TRAVERSAL, SERVER_FARM],
            Line::PatchCable => [DAISY_CHAIN, UPLINK],
            Line::SafeBoots => [STICKY_KEYS, FLOAT],
            Line::NumPad => [SHORTCUT, KEY_COMBO],
        }
    }

    /// The ability on the Turbo key, for the lines that have one.
    pub const fn burst(self) -> Option<Burst> {
        match self {
            Line::Switchblade => Some(Burst { patch: TURBO_BUTTON, cost: 2_000, ticks: 100, cooldown: 900 }),
            Line::Microkernel => Some(Burst { patch: KERNEL_PANIC, cost: 5_000, ticks: 200, cooldown: 1_200 }),
            Line::PatchCable => Some(Burst { patch: BROADCAST_STORM, cost: 2_000, ticks: 100, cooldown: 900 }),
            _ => None,
        }
    }

    /// What its words in the language file are filed under.
    pub const fn id(self) -> &'static str {
        self.versions()[0].item
    }
}

/// A patch that's switched on for a few seconds, and then has to wait.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Burst {
    pub patch: usize,
    pub cost: i32,
    pub ticks: i64,
    pub cooldown: i64,
}

/// Lines whose items exist so far.
const BUILT: usize = 5;

/// Which gear an item is: its line, and 1 to 3 for its version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Kind {
    pub line: Line,
    pub v: u8,
}

impl Kind {
    pub const fn new(line: Line, v: u8) -> Kind {
        Kind { line, v }
    }

    /// Every kind, line by line.
    pub fn all() -> impl Iterator<Item = Kind> {
        Line::ALL.into_iter().take(BUILT).flat_map(|line| (1..=3).map(move |v| Kind { line, v }))
    }

    #[cfg(test)]
    pub fn of(item_id: &str) -> Option<Kind> {
        let name = item_id.strip_prefix(MOD)?.strip_prefix(':')?;
        Kind::all().find(|k| k.version().item == name)
    }

    pub fn version(self) -> &'static Version {
        &self.line.versions()[usize::from(self.v.clamp(1, 3)) - 1]
    }

    /// The version it works as when it has no charge.
    pub fn first(self) -> &'static Version {
        &self.line.versions()[0]
    }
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

pub const CROP_TOOL: usize = 10;
pub const CTRL_X: usize = 11;
pub const CD_BURNER: usize = 12;
pub const BIT_BUCKET: usize = 13;
pub const TREE_TRAVERSAL: usize = 14;
pub const SERVER_FARM: usize = 15;
pub const FLAT_FILE: usize = 16;
pub const GROWTH_HACK: usize = 17;
pub const SPAM_FILTER: usize = 18;
pub const KERNEL_PANIC: usize = 19;

pub const EXTENSION_CORD: usize = 20;
pub const CRIMPED_ENDS: usize = 21;
pub const CABLE_TIES: usize = 22;
pub const DAISY_CHAIN: usize = 23;
pub const UPLINK: usize = 24;
pub const UNPLUGGED: usize = 25;
pub const LOOPBACK: usize = 26;
pub const BROADCAST_STORM: usize = 27;
pub const TOTAL_REFLECTION: usize = 28;
pub const DARK_FIBER: usize = 29;

pub const SOFT_RESET: usize = 30;
pub const BOOTSTRAPS: usize = 31;
pub const COLD_BOOT: usize = 32;
pub const STICKY_KEYS: usize = 33;
pub const FLOAT: usize = 34;
pub const BOOT_LOOP: usize = 35;
pub const FAST_BOOT: usize = 36;
pub const JUMP_TABLE: usize = 37;
pub const RESTORE_POINT: usize = 38;
pub const SAFE_MODE: usize = 39;

pub const DOUBLE_SHOT: usize = 40;
pub const SHORTCUT: usize = 41;
pub const KEY_COMBO: usize = 42;
pub const ANTI_GHOSTING: usize = 43;
pub const KEY_ROLLOVER: usize = 44;
pub const KEY_REPEAT: usize = 45;

const CHIP: &str = "juicetersgrid:microchip";
const NANO: &str = "juicetersgrid:nano_chip";

const fn patch(id: &'static str, version: u8, cost: &'static [(&'static str, u32)]) -> Patch {
    Patch { id, version, cost }
}

pub const PATCHES: [Patch; 46] = [
    // The Switchblade.
    patch("oiled_hinges", 1, &[(CHIP, 2), ("minecraft:slime_ball", 2)]),
    patch("wide_arc", 1, &[(CHIP, 4), ("minecraft:iron_ingot", 8)]),
    patch("hard_tip", 1, &[(CHIP, 4), ("minecraft:diamond", 3)]),
    patch("batch_job", 2, &[(CHIP, 8), ("minecraft:piston", 2)]),
    patch("blade_server", 2, &[(CHIP, 8), ("minecraft:quartz", 8)]),
    patch("turbo_button", 2, &[(CHIP, 8), ("minecraft:stone_button", 1), ("minecraft:redstone_block", 2)]),
    patch("direct_memory_access", 2, &[(CHIP, 8), ("juicetersgrid:ddr_dimm", 1), ("minecraft:hopper", 1)]),
    patch("lossless_lossy", 2, &[(CHIP, 8), ("juicetersgrid:hard_drive", 1), ("minecraft:lapis_lazuli", 16)]),
    patch("regenerative_hinges", 3, &[(NANO, 4), ("minecraft:amethyst_shard", 8)]),
    patch("detached_process", 3, &[(NANO, 8), ("minecraft:ender_pearl", 4)]),
    // The Microkernel.
    patch("crop_tool", 1, &[(CHIP, 2), ("minecraft:iron_hoe", 1)]),
    patch("ctrl_x", 1, &[(CHIP, 2), ("minecraft:shears", 1)]),
    patch("cd_burner", 1, &[(CHIP, 2), ("minecraft:flint_and_steel", 1)]),
    patch("bit_bucket", 1, &[(CHIP, 4), ("minecraft:bucket", 2)]),
    patch("tree_traversal", 2, &[(CHIP, 8), ("minecraft:iron_axe", 1)]),
    patch("server_farm", 2, &[(CHIP, 8), ("minecraft:hay_block", 4)]),
    patch("flat_file", 2, &[(CHIP, 8), ("minecraft:iron_shovel", 3)]),
    patch("growth_hack", 2, &[(CHIP, 8), ("minecraft:bone_block", 4)]),
    patch("spam_filter", 3, &[(NANO, 4), ("minecraft:cactus", 8)]),
    patch("kernel_panic", 3, &[(NANO, 8), ("minecraft:tnt", 4)]),
    // The Patch Cable.
    patch("extension_cord", 1, &[(CHIP, 4), ("juicetersgrid:poe_cable", 8)]),
    patch("crimped_ends", 1, &[(CHIP, 4), ("minecraft:iron_ingot", 4)]),
    patch("cable_ties", 1, &[(CHIP, 2), ("minecraft:string", 8)]),
    patch("daisy_chain", 2, &[(CHIP, 8), ("minecraft:lightning_rod", 2)]),
    patch("uplink", 2, &[(CHIP, 8), ("minecraft:tripwire_hook", 2)]),
    patch("unplugged", 2, &[(CHIP, 8), ("minecraft:fishing_rod", 1)]),
    patch("loopback", 2, &[(CHIP, 8), ("minecraft:hopper", 1)]),
    patch("broadcast_storm", 2, &[(CHIP, 8), ("minecraft:feather", 8), ("minecraft:redstone_block", 2)]),
    patch("total_reflection", 3, &[(NANO, 4), ("minecraft:amethyst_shard", 8)]),
    patch("dark_fiber", 3, &[(NANO, 8), ("minecraft:ink_sac", 8)]),
    // The Safe Boots.
    patch("soft_reset", 1, &[(CHIP, 2), ("minecraft:hay_block", 2)]),
    patch("bootstraps", 1, &[(CHIP, 4), ("minecraft:leather", 4)]),
    patch("cold_boot", 1, &[(CHIP, 4), ("minecraft:packed_ice", 4)]),
    patch("sticky_keys", 2, &[(CHIP, 8), ("minecraft:slime_ball", 8)]),
    patch("float", 2, &[(CHIP, 8), ("minecraft:feather", 8)]),
    patch("boot_loop", 2, &[(CHIP, 8), ("minecraft:slime_block", 1)]),
    patch("fast_boot", 2, &[(CHIP, 8), ("minecraft:sugar", 16)]),
    patch("jump_table", 2, &[(CHIP, 8), ("minecraft:piston", 2)]),
    patch("restore_point", 3, &[(NANO, 4), ("minecraft:ender_pearl", 4)]),
    patch("safe_mode", 3, &[(NANO, 8), ("minecraft:golden_apple", 1)]),
    // The Num Pad.
    patch("double_shot", 1, &[(CHIP, 4), ("minecraft:lapis_lazuli", 16)]),
    patch("shortcut", 2, &[(CHIP, 8), ("minecraft:clock", 1)]),
    patch("key_combo", 2, &[(CHIP, 8), ("minecraft:comparator", 2)]),
    patch("anti_ghosting", 2, &[(CHIP, 8), ("minecraft:shield", 1)]),
    patch("n_key_rollover", 2, &[(CHIP, 8), ("minecraft:bone", 16)]),
    patch("key_repeat", 3, &[(NANO, 8), ("minecraft:repeater", 4)]),
];

pub fn line_of(patch: usize) -> Line {
    Line::ALL.into_iter().find(|l| l.patches().contains(&patch)).unwrap_or(Line::Switchblade)
}

pub fn is_fork(patch: usize) -> bool {
    line_of(patch).forks().contains(&patch)
}

pub fn patch_by_id(id: &str) -> Option<usize> {
    PATCHES.iter().position(|p| p.id == id)
}

/// An open Switchblade (closed is 0).
pub const OPEN: u8 = 1;
// The Microkernel's heads.
pub const AXE: u8 = 0;
pub const SHOVEL: u8 = 1;
pub const HOE: u8 = 2;
pub const SHEARS: u8 = 3;
pub const LIGHTER: u8 = 4;
pub const BUCKET: u8 = 5;
pub const HEADS: [&str; 6] = ["axe", "shovel", "hoe", "shears", "lighter", "bucket"];

// --- numbers shared by the lines -------------------------------------------------------------------------

pub const FOLD_TICKS: i64 = 8;
pub const OILED_FOLD_TICKS: i64 = 4;
/// How long after a fold the first hit still does half again as much (Oiled Hinges).
pub const SNAP_TICKS: i64 = 40;
pub const SNAP_BONUS: f32 = 1.5;
/// FE a block or a hit costs before overclocking.
pub const ACTION_COST: i32 = 20;
pub const LUNGE_COST: i32 = 200;
pub const LUNGE_COOLDOWN: i32 = 30;
/// How long after a lunge a hit still gets its bonus.
pub const LUNGE_TICKS: i64 = 20;
pub const LUNGE_BONUS: f32 = 1.25;
pub const TURBO_SPEED: f64 = 12.0;
/// A hit with the last quarter of a cable (Crimped Ends).
pub const TIP_BONUS: f32 = 1.5;
/// How far an Extension Cord makes a cable reach further.
const CORD: f64 = 3.0;
/// How long a thrown cable is out of the hand.
const THROWN_TICKS: i64 = 7;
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
    /// Which of its shapes it's in, and which it was in before its last fold.
    pub form: u8,
    pub was: u8,
    /// Game time its last fold started.
    pub fold_at: i64,
    /// The next hit is the first since it folded.
    pub snap: bool,
    /// Bit per [`PATCHES`] entry.
    pub patches: u64,
    pub charge: i32,
    /// Heat when last used, at game time `heat_at`; it cools from there ([`Gear::heat_now`]).
    pub heat: f32,
    pub heat_at: i64,
    /// Overheated: half speed until it's cool enough.
    pub hot: bool,
    pub overclock: u8,
    /// Item paths of the CPU, power supply and cooler fitted ("" for none).
    pub parts: [String; 3],
    /// Its [`Burst`] is on, and when it was last switched on.
    pub turbo: bool,
    pub turbo_at: i64,
    pub detached: bool,
    pub detach_at: i64,
    pub lunge_at: i64,
    pub mode: u8,
    pub loot: u8,
    /// Gear that folds does it by itself from version 2, unless this is set.
    pub manual: bool,
    /// How often each thing was mined, walked on or beaten (`block:<id>`, `mob:<id>`).
    pub counts: BTreeMap<String, i32>,
    /// Items that are thrown away before they drop (Spam Filter).
    pub junk: BTreeSet<String>,
    /// Where Reboots bring their wearer back.
    pub spot: Option<Spot>,
    /// Nothing hurts the wearer until then (Safe Mode).
    pub safe_until: i64,
    /// A Num Pad's keycaps, by slot.
    pub caps: [Option<Cap>; CAPS],
    /// The keycap a use of the pad in hand fires.
    pub picked: u8,
    /// The keycap that fires along with every other: its slot + 1, or 0.
    pub combo: u8,
}

/// The most keycaps a pad holds.
pub const CAPS: usize = 10;

/// A keycap in a pad.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cap {
    /// Its item's path.
    pub id: String,
    /// How often it did something.
    pub uses: i32,
    /// When each of its charges is ready again: the second counts with Key Repeat only.
    pub ready: [i64; 2],
}

/// A saved place to come back to.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spot {
    pub dimension: String,
    pub pos: [f64; 3],
    pub yaw: f32,
}

impl Gear {
    /// New gear: its battery is full.
    pub fn fresh(k: Kind) -> Gear {
        Gear {
            charge: k.version().capacity,
            fold_at: -1000,
            turbo_at: -10_000,
            detach_at: -10_000,
            lunge_at: -1000,
            ..Gear::default()
        }
    }

    pub fn has(&self, patch: usize) -> bool {
        self.patches & (1 << patch) != 0
    }

    pub fn fit(&mut self, patch: usize) {
        let forks = line_of(patch).forks();
        if forks.contains(&patch) {
            self.patches &= !(1 << forks[0] | 1 << forks[1]);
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

    /// A Switchblade that's folded open.
    pub fn open(&self) -> bool {
        self.form == OPEN
    }

    /// Whether a Switchblade is a pickaxe now. With its blades away, the hilt stands in for both shapes.
    pub fn digs(&self) -> bool {
        self.open() || self.detached
    }

    /// The heads a Microkernel has, in the order it turns through them.
    pub fn heads(&self) -> impl Iterator<Item = u8> + '_ {
        (AXE..=BUCKET).filter(|head| match *head {
            HOE => self.has(CROP_TOOL),
            SHEARS => self.has(CTRL_X),
            LIGHTER => self.has(CD_BURNER),
            BUCKET => self.has(BIT_BUCKET),
            _ => true,
        })
    }

    /// The shape after this one.
    pub fn next_form(&self, line: Line) -> u8 {
        match line {
            Line::Switchblade => 1 - self.form.min(1),
            Line::Microkernel => self.heads().find(|h| *h > self.form).unwrap_or(AXE),
            _ => 0,
        }
    }

    /// Whether it can take this shape.
    pub fn can_be(&self, line: Line, form: u8) -> bool {
        match line {
            Line::Switchblade => form <= OPEN,
            Line::Microkernel => self.heads().any(|h| h == form),
            _ => form == 0,
        }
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
    pub fn capacity(&self, k: Kind) -> i32 {
        if k.v < 2 { 0 } else { k.version().capacity + self.part(1).map_or(0, |p| p.psu_fe_t * 300) }
    }

    /// How much faster its CPU makes it, as a fraction: mining, lashing, walking or cooling down, by line.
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

    /// What the CPU does for a line: digging, striking or firing that much faster, or a little of it for walking.
    pub fn cpu_effect(&self, line: Line) -> f32 {
        self.cpu_bonus() * if line == Line::SafeBoots { 0.3 } else { 1.0 }
    }

    /// Heat it loses in a second.
    pub fn cooling(&self) -> f32 {
        2.0 + 1.2 * self.part(2).map_or(0.0, |p| p.cooling)
    }

    pub fn heat_now(&self, now: i64) -> f32 {
        (self.heat - self.cooling() * (now - self.heat_at).max(0) as f32 / 20.0).max(0.0)
    }

    /// The dial's step that counts: none without power.
    pub fn step(&self, k: Kind) -> u8 {
        if self.powered(k.v) { self.overclock.min(k.version().max_overclock) } else { 0 }
    }

    pub fn action_cost(&self, k: Kind) -> i32 {
        ACTION_COST * (1 + i32::from(self.step(k)))
    }

    /// `n` blocks or hits: their power and heat. True when that overheated it.
    pub fn work(&mut self, k: Kind, n: u32, now: i64) -> bool {
        if !self.powered(k.v) || n == 0 {
            return false;
        }
        let step = self.step(k);
        self.charge = (self.charge - self.action_cost(k).saturating_mul(n as i32)).max(0);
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

    /// Damage and attacks per second with nothing but its version and shape.
    fn hits(&self, k: Kind) -> [f64; 2] {
        let hits = if self.powered(k.v) { k.version().hits } else { k.first().hits };
        hits.get(usize::from(self.form)).or(hits.first()).copied().unwrap_or([1.0, 4.0])
    }

    pub fn damage(&self, k: Kind) -> f64 {
        self.hits(k)[0]
    }

    /// Attacks per second.
    pub fn attack_speed(&self, k: Kind) -> f64 {
        if self.turbo && self.powered(k.v) && k.line == Line::Switchblade {
            return TURBO_SPEED;
        }
        let [_, base] = self.hits(k);
        if self.hot {
            return base * 0.5;
        }
        let cpu = if k.line == Line::PatchCable && self.powered(k.v) { self.cpu_bonus() } else { 0.0 };
        base * (1.0 + f64::from(cpu)) / (1.0 - OVERCLOCK_COOLDOWN * f64::from(self.step(k)))
    }

    /// How far a Patch Cable reaches, in blocks.
    pub fn reach(&self, k: Kind) -> f64 {
        let reach = match k.v {
            3 if self.powered(k.v) => 16.0,
            2 if self.powered(k.v) => 8.0,
            _ => 7.0,
        };
        reach + if self.has(EXTENSION_CORD) { CORD } else { 0.0 }
    }

    /// A Patch Cable that's out (it keeps when it was thrown where a Switchblade keeps its blades' flight).
    pub fn thrown(&self, now: i64) -> bool {
        (0..THROWN_TICKS).contains(&(now - self.detach_at))
    }

    /// What its digging speed is multiplied by: the tool component always digs as version 1 does.
    pub fn dig_factor(&self, k: Kind, block: &str, now: i64) -> f32 {
        let mut f = 1.0;
        if self.powered(k.v) {
            f *= k.version().mining / k.first().mining;
            f *= 1.0 + self.cpu_bonus();
            f *= 1.0 + OVERCLOCK_MINING * f32::from(self.step(k));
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
    pub fn version_text(&self, k: Kind) -> String {
        let fitted = k.line.patches().filter(|&i| !is_fork(i) && PATCHES[i].version == k.v && self.has(i)).count();
        format!("{}.{fitted}", k.v)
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
        // 0.4.0 only had the Switchblade, and wrote its shape as "open".
        form: if int(tag, "open") != 0 { OPEN } else { int(tag, "form").clamp(0, 15) as u8 },
        was: int(tag, "was").clamp(0, 15) as u8,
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
        safe_until: int(tag, "safe_until"),
        picked: int(tag, "picked").clamp(0, CAPS as i64 - 1) as u8,
        combo: int(tag, "combo").clamp(0, CAPS as i64) as u8,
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
    if let Some(Tag::List(list)) = tag.get("junk") {
        for item in list {
            if let Tag::String(id) = item {
                g.junk.insert(id.to_string_lossy());
            }
        }
    }
    if let Some(spot) = tag.get("spot") {
        let axis = |key: &str| int(spot, key) as f64 / 16.0;
        g.spot = Some(Spot { dimension: text(spot, "in"), pos: [axis("x"), axis("y"), axis("z")], yaw: float(spot, "yaw") });
    }
    if let Some(Tag::List(list)) = tag.get("caps") {
        for cap in list {
            if let Some(slot) = g.caps.get_mut(int(cap, "slot").clamp(0, 99) as usize) {
                *slot = Some(Cap {
                    id: text(cap, "id"),
                    uses: int(cap, "uses").clamp(0, i64::from(i32::MAX)) as i32,
                    ready: [int(cap, "ready"), int(cap, "ready2")],
                });
            }
        }
    }
    g
}

fn text(tag: &Tag, key: &str) -> String {
    match tag.get(key) {
        Some(Tag::String(s)) => s.to_string_lossy(),
        _ => String::new(),
    }
}

fn encode(g: &Gear) -> Compound {
    let mut c = Compound::new();
    let mut put = |key: &str, value: Tag| {
        c.insert(key.into(), value);
    };
    for (key, on) in
        [("snap", g.snap), ("hot", g.hot), ("turbo", g.turbo), ("detached", g.detached), ("manual", g.manual)]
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
    for (key, n) in [("form", g.form), ("was", g.was), ("picked", g.picked), ("combo", g.combo)] {
        if n != 0 {
            put(key, Tag::Byte(n as i8));
        }
    }
    if g.safe_until != 0 {
        put("safe_until", Tag::Long(g.safe_until));
    }
    if !g.junk.is_empty() {
        put("junk", Tag::List(g.junk.iter().map(|id| Tag::String(id.as_str().into())).collect()));
    }
    if let Some(spot) = &g.spot {
        let mut s = Compound::new();
        s.insert("in".into(), Tag::String(spot.dimension.as_str().into()));
        // Sixteenths of a block: exact enough, and the same on both ends.
        for (key, n) in ["x", "y", "z"].iter().zip(spot.pos) {
            s.insert((*key).into(), Tag::Int((n * 16.0).round() as i32));
        }
        s.insert("yaw".into(), Tag::Float(spot.yaw.to_bits()));
        put("spot", Tag::Compound(s));
    }
    if g.caps.iter().any(Option::is_some) {
        let caps = g.caps.iter().enumerate().filter_map(|(i, cap)| {
            let cap = cap.as_ref()?;
            let mut c = Compound::new();
            c.insert("slot".into(), Tag::Byte(i as i8));
            c.insert("id".into(), Tag::String(cap.id.as_str().into()));
            c.insert("uses".into(), Tag::Int(cap.uses));
            c.insert("ready".into(), Tag::Long(cap.ready[0]));
            c.insert("ready2".into(), Tag::Long(cap.ready[1]));
            Some(Tag::Compound(c))
        });
        put("caps", Tag::List(caps.collect()));
    }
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

/// What the gear in `stack` remembers; new gear if it has nothing yet.
pub fn read(stack: &ItemStack, k: Kind) -> Gear {
    stack.get(&GearData).unwrap_or_else(|| Gear::fresh(k))
}

/// Puts `gear` on its stack, with the digging rules that go with its shape.
pub fn write(stack: &mut ItemStack, gear: Gear, k: Kind) {
    let tool = tool(&gear, k);
    let _ = stack.set(&GearData, gear);
    if let Some(tool) = tool {
        let mut patch = Compound::new();
        patch.insert(TOOL.into(), tool);
        let _ = stack.apply_components(&patch);
    }
}

/// Whether the stack has taken all the wear it can: gear shuts down there instead of breaking.
pub fn shut_down(stack: &ItemStack, k: Kind) -> bool {
    stack.damage() + 1 >= k.version().durability
}

/// A rule of a `minecraft:tool`: blocks, speed, whether they drop.
type Rule = (String, Option<f32>, Option<bool>);

/// What a shape digs: its rules, the wear a block costs it, and whether it breaks blocks in creative.
fn digging(gear: &Gear, k: Kind) -> Option<(Vec<Rule>, i32, bool)> {
    let speed = Some(k.first().mining);
    let of = |tool: &str, tier: &str| {
        vec![
            (format!("#minecraft:incorrect_for_{tier}_tool"), None, Some(false)),
            (format!("#minecraft:mineable/{tool}"), speed, Some(true)),
        ]
    };
    match k.line {
        // Open, it's a pickaxe, of the tier its tip is. Closed, it's a sword.
        Line::Switchblade if gear.digs() => {
            let tier = match k.v {
                3 => "netherite",
                _ if gear.has(HARD_TIP) => "diamond",
                _ => "iron",
            };
            Some((of("pickaxe", tier), 1, true))
        }
        Line::Switchblade => Some((
            vec![
                ("minecraft:cobweb".into(), Some(15.0), Some(true)),
                ("#minecraft:sword_efficient".into(), Some(1.5), None),
            ],
            2,
            false,
        )),
        Line::Microkernel => {
            let tier = if k.v >= 3 { "netherite" } else { "iron" };
            Some(match gear.form {
                AXE | SHOVEL | HOE => (of(HEADS[usize::from(gear.form)], tier), 1, true),
                SHEARS => (
                    vec![
                        ("minecraft:cobweb".into(), Some(15.0), Some(true)),
                        ("#minecraft:leaves".into(), Some(15.0), None),
                        ("#minecraft:wool".into(), Some(5.0), None),
                        ("minecraft:vine".into(), Some(2.0), None),
                        ("minecraft:glow_lichen".into(), Some(2.0), None),
                    ],
                    1,
                    true,
                ),
                _ => (Vec::new(), 0, true),
            })
        }
        _ => None,
    }
}

fn tool(gear: &Gear, k: Kind) -> Option<Tag> {
    let (rules, wear, creative) = digging(gear, k)?;
    let rules = rules.into_iter().map(|(blocks, speed, drops)| {
        let mut r = Compound::new();
        r.insert("blocks".into(), Tag::String(blocks.as_str().into()));
        if let Some(speed) = speed {
            r.insert("speed".into(), Tag::Float(speed.to_bits()));
        }
        if let Some(drops) = drops {
            r.insert("correct_for_drops".into(), Tag::Byte(drops as i8));
        }
        Tag::Compound(r)
    });
    let mut c = Compound::new();
    c.insert("rules".into(), Tag::List(rules.collect()));
    c.insert("damage_per_block".into(), Tag::Int(wear));
    c.insert("can_destroy_blocks_in_creative".into(), Tag::Byte(creative as i8));
    Some(Tag::Compound(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1: Kind = Kind::new(Line::Switchblade, 1);
    const V2: Kind = Kind::new(Line::Switchblade, 2);
    const V3: Kind = Kind::new(Line::Switchblade, 3);

    fn managed() -> Gear {
        Gear::fresh(V2)
    }

    #[test]
    fn versions_have_the_plans_numbers() {
        assert_eq!(Kind::of("juicetersgrid:switchblade"), Some(V1));
        assert_eq!(Kind::of("juicetersgrid:core_switchblade"), Some(V3));
        assert_eq!(Kind::of("minecraft:iron_sword"), None);
        let mut g = Gear::fresh(V1);
        assert_eq!((g.damage(V1), g.attack_speed(V1)), (6.5, 1.6));
        g.form = OPEN;
        assert_eq!(g.damage(V1), 5.0);
        assert_eq!(Gear::fresh(V2).damage(V2), 7.5);
        assert_eq!(Gear::fresh(V3).damage(V3), 9.0);
    }

    #[test]
    fn gear_without_charge_works_as_version_one() {
        let mut g = Gear { charge: 0, overclock: 5, ..Gear::fresh(V3) };
        g.parts[0] = "cpu_chiplet".into();
        assert_eq!((g.damage(V3), g.attack_speed(V3)), (6.5, 1.6));
        assert_eq!(g.dig_factor(V3, "minecraft:stone", 0), 1.0);
        assert!(!g.work(V3, 100, 0));
    }

    #[test]
    fn overclocking_is_faster_costs_more_and_overheats() {
        let mut g = managed();
        let slow = g.dig_factor(V2, "minecraft:stone", 0);
        g.overclock = 3;
        assert!((g.dig_factor(V2, "minecraft:stone", 0) / slow - 1.45).abs() < 1e-4);
        assert!((1.6 / g.attack_speed(V2) - 0.7).abs() < 1e-9);
        assert_eq!(g.action_cost(V2), 80);
        // Version 2 stops at step 3, however far the dial was turned.
        g.overclock = 5;
        assert_eq!(g.step(V2), 3);
        let mut hits = 0;
        while !g.work(V2, 1, 0) {
            hits += 1;
            assert!(hits < 100);
        }
        assert!(g.hot);
        assert!((g.attack_speed(V2) - 0.8).abs() < 1e-9);
        assert!(g.dig_factor(V2, "minecraft:stone", 0) < slow);
        // 2 a second with no cooler: 30 seconds to come down from 100 to 40.
        assert!(g.heat_now(20 * 29) > COOL_ENOUGH);
        assert!(g.heat_now(20 * 30) <= COOL_ENOUGH);
        g.parts[2] = "heat_pipe_cooler".into();
        assert!(g.heat_now(20 * 6) <= COOL_ENOUGH);
    }

    #[test]
    fn a_better_power_supply_holds_more() {
        let mut g = managed();
        assert_eq!(g.capacity(V2), 20_000);
        g.parts[1] = "server_psu".into();
        assert_eq!(g.capacity(V2), 68_000);
        assert_eq!(g.capacity(V1), 0);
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
        assert_eq!(g.version_text(V2), "2.0");
        g.fit(OILED_HINGES);
        g.fit(BATCH_JOB);
        assert_eq!((g.version_text(V1), g.version_text(V2)), ("1.1".into(), "2.0".into()));
        g.fit(TURBO_BUTTON);
        assert_eq!(g.version_text(V2), "2.1");
    }

    #[test]
    fn the_first_hit_after_a_fold_does_more() {
        let mut g = Gear { fold_at: 100, snap: true, ..Gear::fresh(V1) };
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
        let mut g = Gear::fresh(V1);
        assert!(!g.practise("block:minecraft:stone", 499));
        assert!(g.practise("block:minecraft:stone", 1));
        assert!((g.dig_factor(V1, "minecraft:stone", 0) - HABIT_BONUS).abs() < 1e-6);
        assert_eq!(g.dig_factor(V1, "minecraft:dirt", 0), 1.0);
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
        let mut g = Gear { form: OPEN, was: 3, snap: true, hot: true, heat: 55.5, heat_at: 9, overclock: 4, loot: 1, ..Gear::fresh(V3) };
        g.fit(DETACHED);
        g.fit(BATCH_JOB);
        g.parts = ["cpu_multicore".into(), "titanium_psu".into(), String::new()];
        g.practise("mob:minecraft:creeper", 12);
        assert_eq!(decode(&Tag::Compound(encode(&g))), g);
        // Something that isn't gear, or came from a newer version, still reads.
        assert_eq!(decode(&Tag::Compound(Compound::new())).overclock, 0);
    }

    #[test]
    fn every_patch_has_a_line_and_a_version() {
        let mut seen = 0;
        for line in Line::ALL {
            assert_eq!(line.patches().start, seen, "{line:?}");
            seen = line.patches().end;
            for fork in line.forks() {
                assert!(line.patches().contains(&fork) && PATCHES[fork].version == 2);
            }
            if let Some(burst) = line.burst() {
                assert!(line.patches().contains(&burst.patch) && burst.cost < line.versions()[1].capacity);
            }
        }
        assert_eq!(seen, PATCHES.len());
        assert!(PATCHES.len() <= 64);
        for (name, at) in [
            ("batch_job", BATCH_JOB),
            ("detached_process", DETACHED),
            ("crop_tool", CROP_TOOL),
            ("server_farm", SERVER_FARM),
            ("kernel_panic", KERNEL_PANIC),
            ("extension_cord", EXTENSION_CORD),
            ("uplink", UPLINK),
            ("dark_fiber", DARK_FIBER),
            ("soft_reset", SOFT_RESET),
            ("float", FLOAT),
            ("safe_mode", SAFE_MODE),
            ("double_shot", DOUBLE_SHOT),
            ("n_key_rollover", KEY_ROLLOVER),
            ("key_repeat", KEY_REPEAT),
        ] {
            assert_eq!(patch_by_id(name), Some(at));
        }
    }

    #[test]
    fn lines_grow_with_each_version() {
        for line in Line::ALL {
            let [a, b, c] = line.versions();
            assert!(a.durability < b.durability && b.durability < c.durability);
            assert!(a.mining <= b.mining && b.mining <= c.mining);
            for form in 0..a.hits.len() {
                assert!(a.hits[form][0] < b.hits[form][0] && b.hits[form][0] < c.hits[form][0]);
                assert!(a.hits[form][1] <= b.hits[form][1] && b.hits[form][1] <= c.hits[form][1]);
            }
        }
    }

    #[test]
    fn a_microkernel_turns_through_the_heads_it_has() {
        let k = Kind::new(Line::Microkernel, 1);
        let mut g = Gear::fresh(k);
        assert_eq!(g.next_form(k.line), SHOVEL);
        g.form = SHOVEL;
        assert_eq!(g.next_form(k.line), AXE);
        g.fit(CTRL_X);
        g.fit(BIT_BUCKET);
        assert_eq!(g.next_form(k.line), SHEARS);
        assert!(g.can_be(k.line, BUCKET) && !g.can_be(k.line, HOE));
        g.form = BUCKET;
        assert_eq!(g.next_form(k.line), AXE);
        assert_eq!(digging(&g, k), Some((Vec::new(), 0, true)));
    }

    #[test]
    fn the_rest_of_what_gear_remembers_reads_back_too() {
        let mut g = Gear { picked: 4, combo: 10, safe_until: 77, ..Gear::fresh(Kind::new(Line::NumPad, 3)) };
        g.junk.insert("minecraft:dirt".into());
        g.spot = Some(Spot { dimension: "minecraft:the_nether".into(), pos: [-12.5, 64.0, 3.0625], yaw: 90.0 });
        g.caps[9] = Some(Cap { id: "keycap_esc".into(), uses: 12, ready: [5, 6] });
        g.fit(KEY_REPEAT);
        assert_eq!(decode(&Tag::Compound(encode(&g))), g);
        // A Switchblade from 0.4.0, left open.
        let mut old = Compound::new();
        old.insert("open".into(), Tag::Byte(1));
        assert!(decode(&Tag::Compound(old)).open());
    }
}
