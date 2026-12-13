//! What only the Microkernel line does (docs/GEAR.md): what each of its six heads does on a right click, and the
//! blocks the axe, shovel, hoe and shears take along. The rest is every line's, in [`crate::gear_item`].

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use mod_api::{
    BlockDropsEvent, BlockHit, BlockKey, BlockState, BlockUpdateFlags, ClientHost, Compound, CrosshairTarget, Flow,
    Hand, Host, HostBlockStates, Identifier, InteractionResult, ItemKey, ItemStack, LevelHost, LevelRef, PlayerRef,
    Registrar, ServerHost, SoundSource, Tag,
};

use crate::gear::{self, AXE, BUCKET, HOE, LIGHTER, Line, SHEARS, SHOVEL};
use crate::gear_item::{self, At, Held, What, happened};
use crate::server_rack::prop;

const LOGS: &str = "minecraft:logs";
const LEAVES: &str = "minecraft:leaves";
/// Blocks in one tree.
const TREE_MAX: usize = 160;
/// How far round the hoe's crop the Server Farm goes.
const FARM: i32 = 4;
/// How far the bucket reaches.
const REACH: f64 = 4.5;
/// FE a dose of growth costs.
const GROWTH_COST: i32 = 200;

/// Crops the Server Farm replants, and the item each one is sown with.
const SEEDS: [(&str, &str); 5] = [
    ("minecraft:wheat", "minecraft:wheat_seeds"),
    ("minecraft:carrots", "minecraft:carrot"),
    ("minecraft:potatoes", "minecraft:potato"),
    ("minecraft:beetroots", "minecraft:beetroot_seeds"),
    ("minecraft:nether_wart", "minecraft:nether_wart"),
];

/// What only shears get whole, besides leaves.
const SHORN: [&str; 17] = [
    "cobweb", "vine", "glow_lichen", "short_grass", "tall_grass", "fern", "large_fern", "bush", "dead_bush",
    "short_dry_grass", "tall_dry_grass", "seagrass", "tall_seagrass", "hanging_roots", "nether_sprouts",
    "pale_hanging_moss", "twisting_vines",
];

struct Keys {
    /// The game's own tools, for what it knows about stripping, flattening, tilling and shearing.
    axe: ItemKey,
    shovel: ItemKey,
    hoe: ItemKey,
    shears: ItemKey,
    seeds: Vec<ItemKey>,
}

static KEYS: OnceLock<Keys> = OnceLock::new();
/// A Server Farm is breaking its crops: one seed of each stays in the ground.
static FARMING: AtomicBool = AtomicBool::new(false);
/// Shears are breaking a block for their player, who the game isn't told about.
static SHEARING: AtomicBool = AtomicBool::new(false);
/// The last player to break something with a Microkernel, and the junk its Spam Filter throws away. (What drops is
/// told by a hook that can't look up an item's name.)
static JUNK: Mutex<(u128, Vec<ItemKey>)> = Mutex::new((0, Vec::new()));

pub fn register(registrar: &mut dyn Registrar) {
    let _ = KEYS.set(Keys {
        axe: registrar.item_key("minecraft:iron_axe"),
        shovel: registrar.item_key("minecraft:iron_shovel"),
        hoe: registrar.item_key("minecraft:iron_hoe"),
        shears: registrar.item_key("minecraft:shears"),
        seeds: SEEDS.iter().map(|(_, seed)| registrar.item_key(seed)).collect(),
    });
}

fn tool(head: u8) -> Option<ItemStack> {
    let keys = KEYS.get()?;
    let key = match head {
        AXE => keys.axe,
        SHOVEL => keys.shovel,
        HOE => keys.hoe,
        _ => keys.shears,
    };
    ItemStack::new(key, 1)
}

/// The tag of what a head digs.
pub fn digs(head: u8) -> &'static [&'static str] {
    match head {
        AXE => &["minecraft:mineable/axe"],
        SHOVEL => &["minecraft:mineable/shovel"],
        HOE => &["minecraft:mineable/hoe"],
        SHEARS => &[LEAVES, "minecraft:wool"],
        _ => &[],
    }
}

/// Kernel Panic: whatever any of its heads could dig.
pub fn panics(host: &dyn Host, block: BlockKey) -> bool {
    [AXE, SHOVEL, HOE, SHEARS].iter().flat_map(|h| digs(*h)).any(|tag| host.block_in_tag(block, tag) == Some(true))
}

// --- right clicks ----------------------------------------------------------------------------------------

fn adjacent([x, y, z]: [i32; 3], [a, b, c]: [i32; 3]) -> [i32; 3] {
    [x + a, y + b, z + c]
}

fn set(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], state: BlockState) -> bool {
    level.set_block(host, pos, state, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS) == Ok(true)
}

fn noise(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], name: &str) {
    level.play_sound(host, name, pos.map(|n| f64::from(n) + 0.5), SoundSource::Blocks, 1.0, 1.0);
}

/// A right click on the server, at a block or at nothing in reach.
pub fn used(host: &mut dyn ServerHost, player: PlayerRef, held: &Held, at: Option<At>) -> Option<InteractionResult> {
    if held.shut_down() {
        return None;
    }
    let level = player.level(&*host)?;
    let head = held.gear.form;
    if let Some(at) = at
        && player.may_use_item_at(&*host, at.pos, at.side(), &held.stack) == Some(false)
    {
        return None;
    }
    let done = match (head, at) {
        (BUCKET, at) => bucket(host, player, level, at),
        (LIGHTER, Some(at)) => light(host, level, at),
        (HOE, Some(at)) => tend(host, player, level, held, at),
        (AXE | SHOVEL, Some(at)) => transform(host, player, level, head, at.pos, at.hit),
        _ => false,
    };
    if !done {
        return None;
    }
    happened(player, Line::Microkernel, What::Used { wear: u32::from(head != BUCKET) });
    Some(InteractionResult::Success)
}

/// The same click on the client, which only has to say whether the arm swings.
pub fn would(host: &dyn ClientHost, me: PlayerRef, held: &Held, at: Option<At>) -> bool {
    let Some(level) = me.level(host).filter(|_| !held.shut_down()) else {
        return false;
    };
    let head = held.gear.form;
    if head == BUCKET {
        return at.is_some() || source_ahead(host, me, level, REACH).is_some();
    }
    let Some((at, state)) = at.and_then(|at| Some((at, level.block_state(host, at.pos)?))) else {
        return false;
    };
    let id = state.block().id(host);
    let name = id.strip_prefix("minecraft:").unwrap_or(&id);
    let open_above = level.block(host, adjacent(at.pos, [0, 1, 0])).is_some_and(|b| b.id(host).ends_with("air"));
    let dirt = matches!(name, "grass_block" | "dirt" | "coarse_dirt" | "rooted_dirt");
    match head {
        AXE => {
            let wood = host.block_in_tag(state.block(), LOGS) == Some(true) || name == "bamboo_block";
            let aged = ["waxed_", "exposed_", "weathered_", "oxidized_"].iter().any(|p| name.starts_with(p));
            (wood && !name.starts_with("stripped_")) || aged
        }
        SHOVEL => (dirt || matches!(name, "podzol" | "mycelium")) && open_above && at.hit.face != [0, -1, 0],
        HOE => {
            let ripe = held.forked(gear::SERVER_FARM) && unripe(host, state).is_some();
            let grows = held.gear.has(gear::GROWTH_HACK) && held.powered() && growable(host, state);
            ripe || grows || ((dirt || name == "dirt_path") && open_above && at.hit.face != [0, -1, 0])
        }
        LIGHTER => true,
        _ => false,
    }
}

/// What the game's own axe, shovel or hoe would do there.
fn transform(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, head: u8, pos: [i32; 3], hit: BlockHit) -> bool {
    let Some(stack) = tool(head) else {
        return false;
    };
    let Some(after) = level.block_transform(&*host, player, Hand::Main, &stack, pos, hit) else {
        return false;
    };
    if !set(host, level, pos, after.state) {
        return false;
    }
    noise(host, level, pos, &after.sound);
    true
}

/// The hoe: a ripe crop brings in the field, a growing one grows, and dirt is tilled.
fn tend(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, held: &Held, at: At) -> bool {
    let Some(state) = level.block_state(&*host, at.pos) else {
        return false;
    };
    let farms = held.forked(gear::SERVER_FARM);
    if farms && unripe(&*host, state).is_some() {
        return harvest(host, player, level, held, at.pos);
    }
    if held.gear.has(gear::GROWTH_HACK) && held.powered() && growable(&*host, state) && held.gear.charge >= GROWTH_COST {
        if !level.bone_meal(host, at.pos) {
            return false;
        }
        gear_item::change(host, player, Line::Microkernel, |g, _| {
            g.charge = (g.charge - GROWTH_COST).max(0);
            true
        });
        return true;
    }
    let mut done = transform(host, player, level, HOE, at.pos, at.hit);
    if done && farms {
        for (dx, dz) in (-1..=1).flat_map(|x| (-1..=1).map(move |z| (x, z))).filter(|d| *d != (0, 0)) {
            done |= transform(host, player, level, HOE, adjacent(at.pos, [dx, 0, dz]), at.hit);
        }
    }
    done
}

/// Plants that charge can push along. Grass isn't one: a field's edge would fill with flowers.
fn growable(host: &dyn Host, state: BlockState) -> bool {
    let block = state.block();
    let tagged = |tag: &str| host.block_in_tag(block, tag) == Some(true);
    tagged("minecraft:crops")
        || tagged("minecraft:saplings")
        || matches!(
            block.id(host).as_str(),
            "minecraft:cocoa" | "minecraft:sweet_berry_bush" | "minecraft:bamboo" | "minecraft:bamboo_sapling" | "minecraft:cave_vines"
                | "minecraft:cave_vines_plant" | "minecraft:kelp" | "minecraft:brown_mushroom" | "minecraft:red_mushroom"
                | "minecraft:crimson_fungus" | "minecraft:warped_fungus"
        )
}

/// A ripe crop as it looks just sown; nothing for one that's still growing, or that isn't a crop we replant.
fn unripe(host: &dyn Host, state: BlockState) -> Option<BlockState> {
    let block = state.block();
    let id = block.id(host);
    if !SEEDS.iter().any(|(crop, _)| *crop == id) {
        return None;
    }
    let ages = host.block_states().definition(block)?.into_iter().find(|p| p.name == "age")?.values;
    if prop(host, state, "age")? != *ages.last()? {
        return None;
    }
    state.with(&host.block_states(), "age", ages.first()?).ok()
}

/// Brings in every ripe crop of the field around `pos`, and sows it again.
fn harvest(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, held: &Held, pos: [i32; 3]) -> bool {
    let mut ripe = Vec::new();
    for (dx, dz) in (-FARM..=FARM).flat_map(|x| (-FARM..=FARM).map(move |z| (x, z))) {
        for dy in [0, -1, 1] {
            let p = adjacent(pos, [dx, dy, dz]);
            if let Some(sown) = level.block_state(&*host, p).and_then(|s| unripe(&*host, s)) {
                ripe.push((p, sown));
            }
        }
    }
    // The one that was clicked first, then those round it.
    ripe.sort_by_key(|(p, _)| (p[0] - pos[0]).abs().max((p[2] - pos[2]).abs()));
    ripe.truncate((held.gear.charge / held.gear.action_cost(held.kind)).max(1) as usize);
    let any = !ripe.is_empty();
    FARMING.store(true, Ordering::Relaxed);
    for (p, sown) in ripe {
        gear_item::break_for(host, player, p, false);
        set(host, level, p, sown);
    }
    FARMING.store(false, Ordering::Relaxed);
    any
}

/// The lighter: candles and campfires, TNT, or a fire beside the block.
fn light(host: &mut dyn ServerHost, level: LevelRef, at: At) -> bool {
    let Some(state) = level.block_state(&*host, at.pos) else {
        return false;
    };
    let id = state.block().id(&*host);
    let flick = "minecraft:item.flintandsteel.use";
    if id == "minecraft:tnt" {
        let (Some(air), Some(dimension)) = (host.block_state_id("minecraft:air"), level.dimension().id(&*host)) else {
            return false;
        };
        set(host, level, at.pos, air);
        let mut fuse = Compound::new();
        fuse.insert("fuse".into(), Tag::Short(80));
        let [x, y, z] = at.pos.map(f64::from);
        host.summon(&dimension, "minecraft:tnt", [x + 0.5, y, z + 0.5], fuse);
        noise(host, level, at.pos, "minecraft:entity.tnt.primed");
        return true;
    }
    if prop(&*host, state, "lit").as_deref() == Some("false") && prop(&*host, state, "waterlogged").as_deref() != Some("true") {
        let burns = ["minecraft:candles", "minecraft:candle_cakes", "minecraft:campfires"]
            .iter()
            .any(|tag| host.block_in_tag(state.block(), tag) == Some(true));
        let lit = state.with(&host.block_states(), "lit", "true").ok().filter(|_| burns);
        if let Some(lit) = lit {
            noise(host, level, at.pos, flick);
            return set(host, level, at.pos, lit);
        }
    }
    let beside = adjacent(at.pos, at.hit.face);
    if !level.block(&*host, beside).is_some_and(|b| b.id(&*host).ends_with("air")) {
        return false;
    }
    let soul = level
        .block(&*host, adjacent(beside, [0, -1, 0]))
        .is_some_and(|b| host.block_in_tag(b, "minecraft:soul_fire_base_blocks") == Some(true));
    let Some(fire) = host.block_state_id(if soul { "minecraft:soul_fire" } else { "minecraft:fire" }) else {
        return false;
    };
    noise(host, level, beside, flick);
    set(host, level, beside, fire)
}

// --- the bucket ------------------------------------------------------------------------------------------

/// A block that's a liquid's source, or stands in one.
fn source(host: &dyn Host, state: BlockState) -> bool {
    let id = state.block().id(host);
    if matches!(id.as_str(), "minecraft:water" | "minecraft:lava") {
        return prop(host, state, "level").as_deref() == Some("0");
    }
    prop(host, state, "waterlogged").as_deref() == Some("true")
}

/// The first source the player looks at within `far` blocks.
fn source_ahead(host: &dyn Host, player: PlayerRef, level: LevelRef, far: f64) -> Option<[i32; 3]> {
    let body = player.entity();
    let (eye, look) = (body.eye_position(host)?, body.view_vector(host)?);
    let mut last = None;
    (0..=(far / 0.05) as i32).find_map(|i| {
        let cell = [0, 1, 2].map(|k| (eye[k] + look[k] * f64::from(i) * 0.05).floor() as i32);
        if last == Some(cell) {
            return None;
        }
        last = Some(cell);
        level.block_state(host, cell).is_some_and(|s| source(host, s)).then_some(cell)
    })
}

/// Soaks up the source in front of it, or pours water where it's pointed.
fn bucket(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, at: Option<At>) -> bool {
    let Some(eye) = player.entity().eye_position(&*host) else {
        return false;
    };
    let far = at.map_or(REACH, |at| (0..3).map(|i| (at.hit.point[i] - eye[i]).powi(2)).sum::<f64>().sqrt() + 0.05);
    if let Some(pos) = source_ahead(&*host, player, level, far) {
        let Some(state) = level.block_state(&*host, pos) else {
            return false;
        };
        let dry = if prop(&*host, state, "waterlogged").is_some() {
            state.with(&host.block_states(), "waterlogged", "false").ok()
        } else {
            host.block_state_id("minecraft:air")
        };
        let lava = state.block().id(&*host) == "minecraft:lava";
        noise(host, level, pos, if lava { "minecraft:item.bucket.fill_lava" } else { "minecraft:item.bucket.fill" });
        return dry.is_some_and(|dry| set(host, level, pos, dry));
    }
    let Some((at, state)) = at.and_then(|at| Some((at, level.block_state(&*host, at.pos)?))) else {
        return false;
    };
    let id = state.block().id(&*host);
    let cauldron = matches!(id.as_str(), "minecraft:cauldron" | "minecraft:water_cauldron");
    let beside = adjacent(at.pos, at.hit.face);
    let (pos, wet) = if cauldron {
        (at.pos, host.block_state_id("minecraft:water_cauldron[level=3]").filter(|full| *full != state))
    } else if prop(&*host, state, "waterlogged").as_deref() == Some("false") {
        (at.pos, state.with(&host.block_states(), "waterlogged", "true").ok())
    } else {
        let there = level.block_state(&*host, beside);
        let room = there.is_some_and(|s| host.block_states().replaceable(s) == Some(true));
        (beside, host.block_state_id("minecraft:water").filter(|_| room))
    };
    let Some(wet) = wet else {
        return false;
    };
    if !cauldron && level.dimension().id(&*host).as_deref() == Some("minecraft:the_nether") {
        noise(host, level, pos, "minecraft:block.fire.extinguish");
        return true;
    }
    noise(host, level, pos, "minecraft:item.bucket.empty");
    if set(host, level, pos, wet) {
        // It starts to run by itself, except out of a block that was only soaked.
        level.fluid_tick(host, pos);
        return true;
    }
    false
}

// --- breaking --------------------------------------------------------------------------------------------

fn shorn(host: &dyn Host, block: BlockKey) -> bool {
    host.block_in_tag(block, LEAVES) == Some(true)
        || block.id(host).strip_prefix("minecraft:").is_some_and(|name| SHORN.contains(&name))
}

/// The rest of the tree whose log at `pos` is coming down: its logs from there up, if it has leaves of its own (a
/// house has none).
fn tree(host: &dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Vec<[i32; 3]> {
    let Some(log) = level.block(host, pos).filter(|b| host.block_in_tag(*b, LOGS) == Some(true)) else {
        return Vec::new();
    };
    let grown = |state: BlockState| {
        let tagged = |tag: &str| host.block_in_tag(state.block(), tag) == Some(true);
        (tagged(LEAVES) && prop(host, state, "persistent").as_deref() != Some("true")) || tagged("minecraft:wart_blocks")
    };
    let (mut found, mut next, mut leaves) = (vec![pos], 0, 0);
    while next < found.len() && found.len() < TREE_MAX {
        let at = found[next];
        next += 1;
        for step in (-1..=1).flat_map(|a| (-1..=1).flat_map(move |b| (-1..=1).map(move |c| [a, b, c]))) {
            let p = adjacent(at, step);
            if p[1] < pos[1] || found.contains(&p) || found.len() >= TREE_MAX {
                continue;
            }
            match level.block_state(host, p) {
                Some(s) if s.block() == log => found.push(p),
                Some(s) if grown(s) => leaves += 1,
                _ => {}
            }
        }
    }
    found.remove(0);
    if leaves >= 5 { found } else { Vec::new() }
}

/// A block is about to break: the rest of its tree, its field or its 3x3 comes along.
pub fn break_block(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, held: &Held, pos: [i32; 3]) -> Flow {
    *JUNK.lock().unwrap_or_else(|e| e.into_inner()) = (player.uuid(), junk(&*host, held));
    if held.shut_down() {
        return Flow::Continue;
    }
    let g = &held.gear;
    let Some(state) = level.block_state(&*host, pos) else {
        return Flow::Continue;
    };
    let alone = player.entity().is_shift_key_down(&*host) == Some(true);
    let more = match g.form {
        AXE if held.forked(gear::TREE_TRAVERSAL) && g.mode == 0 && !alone => tree(&*host, level, pos),
        SHOVEL if g.has(gear::FLAT_FILE) && held.powered() && g.loot == 0 && !alone => {
            gear_item::area(&*host, level, player, pos, digs(SHOVEL)[0])
        }
        HOE if held.forked(gear::SERVER_FARM) && !alone && unripe(&*host, state).is_some() => {
            harvest(host, player, level, held, pos);
            return Flow::Cancel;
        }
        SHEARS if shorn(&*host, state.block()) => {
            let drops = player.has_infinite_materials(&*host) != Some(true);
            let block = state.block().id(&*host);
            SHEARING.store(true, Ordering::Relaxed);
            let broke = level.destroy_block(host, pos, drops, tool(SHEARS).as_ref(), false);
            SHEARING.store(false, Ordering::Relaxed);
            if matches!(broke, Ok(Some(_))) {
                happened(player, Line::Microkernel, What::Mined { block });
                happened(player, Line::Microkernel, What::Used { wear: 1 });
            }
            return Flow::Cancel;
        }
        _ => Vec::new(),
    };
    if more.is_empty() {
        return Flow::Continue;
    }
    gear_item::break_all(host, player, held, pos, more, false);
    Flow::Cancel
}

/// What drops when its blocks break: a farmed crop keeps a seed in the ground, and junk is gone.
pub fn drops(level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) {
    if FARMING.load(Ordering::Relaxed)
        && let Some(keys) = KEYS.get()
        && let Some(seed) = SEEDS.iter().position(|(crop, _)| level.state_block(event.state) == Some(crop))
        && let Some(at) = event.drops.iter().position(|d| d.stack.item() == keys.seeds[seed])
    {
        match event.drops[at].stack.clone().shrink(1) {
            Some(rest) => event.drops[at].stack = rest,
            None => {
                event.drops.remove(at);
            }
        }
    }
    let ours = SHEARING.load(Ordering::Relaxed)
        || event.tool.and_then(gear_item::kind_in).is_some_and(|k| k.line == Line::Microkernel);
    let junk = JUNK.lock().unwrap_or_else(|e| e.into_inner());
    if ours && (event.breaker.is_none() || event.breaker == Some(junk.0)) {
        event.drops.retain(|d| !junk.1.contains(&d.stack.item()));
    }
}

/// What a Microkernel's Spam Filter throws away now.
fn junk(host: &dyn Host, held: &Held) -> Vec<ItemKey> {
    if held.kind.v < 3 || !held.gear.has(gear::SPAM_FILTER) || !held.powered() {
        return Vec::new();
    }
    held.gear.junk.iter().filter_map(|id| host.item_key(&Identifier::parse(id).ok()?)).collect()
}

// --- which head ------------------------------------------------------------------------------------------

/// The head for what its player is looking at: what's being dug, an enemy, or a sheep.
pub fn wanted(host: &dyn ClientHost, held: &Held, target: &CrosshairTarget, attacking: bool) -> Option<u8> {
    let has = |head: u8| held.gear.can_be(Line::Microkernel, head).then_some(head);
    match target {
        CrosshairTarget::Block { state, .. } if attacking => {
            let block = state.block();
            let tagged = |tag: &str| host.block_in_tag(block, tag) == Some(true);
            if tagged(LEAVES) {
                return has(HOE).or(has(SHEARS));
            }
            if tagged("minecraft:wool") || shorn(host, block) {
                return has(SHEARS);
            }
            [AXE, SHOVEL, HOE].into_iter().find(|h| tagged(digs(*h)[0])).and_then(has)
        }
        CrosshairTarget::Entity { entity, .. } => match entity.kind(host)?.id(host).as_str() {
            "minecraft:sheep" => has(SHEARS),
            _ => gear_item::hostile(host, *entity).then_some(AXE),
        },
        _ => None,
    }
}

/// Which of the game's shears jobs its shears do: a sheep's wool, a hive's comb, a pumpkin's face.
pub fn shears(held: &Held, ability: &str) -> bool {
    held.gear.form == SHEARS && !held.shut_down() && ability.starts_with("shears_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_head_that_digs_says_what() {
        assert!([AXE, SHOVEL, HOE, SHEARS].iter().all(|h| !digs(*h).is_empty()));
        assert!([LIGHTER, BUCKET].iter().all(|h| digs(*h).is_empty()));
    }

    #[test]
    fn faces_lead_to_the_block_beside() {
        assert_eq!(adjacent([3, 64, -2], [0, 1, 0]), [3, 65, -2]);
        assert_eq!(adjacent([3, 64, -2], [-1, 0, 0]), [2, 64, -2]);
    }
}
