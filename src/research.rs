//! Research (`research/*` in the Java mod): the tree, each player's unlocks and scan history, what a scan is
//! worth, and the research-locked crafting recipes.
//!
//! - The tree is `research_tree::NODES`, generated from the Java `ResearchTree`.
//! - A player's research is an attachment on the player: saved with them, kept through death, and synced to
//!   their client, where the research screen reads it.
//! - Research-locked recipes: a crafting recipe can't ask who crafts (the Java mod used a mixin for that), so
//!   each grid that holds a `juicetersgrid:researched_shaped` recipe also matches the one
//!   `juicetersgrid:research_lock` recipe, and `crafting_recipe_choice`, which is told the player, picks
//!   between them: the real recipe for a player who has the research, else the lock, whose result is a Locked
//!   Recipe ("Needs research: Server Room") that gives the ingredients back when taken. The choice is the
//!   same on the server, in the client's prediction and in the server's re-check of a take, from each side's
//!   copy of who has researched what ([`KNOWN`]).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, ClientHost, Compound, CraftingGrid, CraftingRecipeChoiceEvent,
    CraftingRecipeCodec, CraftingRecipeKind, Flow, Holder, InventoryTickEvent, ItemKey, ItemStack, LoopSide,
    OnEntityItemUpdateEvent, ServerHost, Tag, Text,
};

use crate::json::Json;
use crate::research_tree::NODES;
use crate::util::MOD;

/// One node of a research tree (`ResearchNode`).
#[derive(Clone, Copy, Debug)]
pub struct Node {
    pub id: &'static str,
    /// Which tab of the research screen it's on.
    pub tree: u8,
    pub col: i32,
    pub row: i32,
    /// Data it costs, paid when training starts.
    pub data_kb: i64,
    /// Compute it takes to train.
    pub cycles: i64,
    pub requires: &'static [&'static str],
    /// The item the screen shows ("" for one this port doesn't have yet).
    pub icon: &'static str,
    /// Items whose recipes it unlocks.
    pub unlocks: &'static [&'static str],
    /// The milestone its content arrives in, for a node shown before it can be trained; else "".
    pub arrives: &'static str,
}

impl Node {
    pub fn preview(&self) -> bool {
        !self.arrives.is_empty()
    }

    pub fn is_root(&self) -> bool {
        self.requires.is_empty()
    }

    pub fn index(&self) -> usize {
        NODES.iter().position(|n| n.id == self.id).unwrap_or(0)
    }

    pub fn name_key(&self) -> String {
        format!("{MOD}.research.{}.name", self.id)
    }

    pub fn desc_key(&self) -> String {
        format!("{MOD}.research.{}.desc", self.id)
    }
}

pub const ROOT: &str = "hello_world";

pub fn nodes() -> &'static [Node] {
    NODES
}

pub fn by_id(id: &str) -> Option<&'static Node> {
    NODES.iter().find(|n| n.id == id)
}

pub fn by_index(index: usize) -> Option<&'static Node> {
    NODES.get(index)
}

// --- a player's research -----------------------------------------------------------------------------

/// What one player has researched and scanned (`ResearchData.Entry`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Research {
    pub unlocked: BTreeSet<String>,
    /// Times each thing was scanned (`mob:<id>`, `block:<id>`, `biome:<id>`), counted up to the last that pays.
    pub scans: BTreeMap<String, i32>,
}

impl Research {
    pub fn has(&self, node: &str) -> bool {
        node == ROOT || self.unlocked.contains(node)
    }

    /// Every node it needs is unlocked, and it isn't itself, nor a preview.
    pub fn can_start(&self, node: &Node) -> bool {
        !node.preview() && !self.has(node.id) && node.requires.iter().all(|r| self.has(r))
    }

    pub fn scan_count(&self, key: &str) -> i32 {
        self.scans.get(key).copied().unwrap_or(0)
    }

    /// Counts a scan; stops counting past the last one that pays.
    pub fn record_scan(&mut self, key: &str) {
        let n = self.scan_count(key);
        if n <= REPEATS {
            self.scans.insert(key.to_owned(), n + 1);
        }
    }
}

fn encode(r: &Research) -> Result<Compound, AttachmentError> {
    let mut scans = Compound::new();
    for (key, n) in &r.scans {
        scans.insert(key.as_str().into(), Tag::Int(*n));
    }
    let mut out = Compound::new();
    out.insert("unlocked".into(), Tag::List(r.unlocked.iter().map(|id| Tag::String(id.as_str().into())).collect()));
    out.insert("scans".into(), Tag::Compound(scans));
    Ok(out)
}

fn decode(data: &Compound) -> Result<Research, AttachmentError> {
    let mut r = Research::default();
    let data = Tag::Compound(data.clone());
    if let Some(Tag::List(items)) = data.get("unlocked") {
        for item in items {
            if let Tag::String(id) = item {
                r.unlocked.insert(id.to_string_lossy());
            }
        }
    }
    if let Some(Tag::Compound(scans)) = data.get("scans") {
        for (key, value) in scans {
            if let Tag::Int(n) = value {
                r.scans.insert(key.to_string_lossy(), *n);
            }
        }
    }
    Ok(r)
}

static RESEARCH: AttachmentType<Research> = AttachmentType {
    namespace: MOD,
    name: "research",
    default: Research::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: true,
};

/// A player's research, on the server. An offline player reads as having none.
pub fn of(host: &mut dyn ServerHost, player: u128) -> Research {
    RESEARCH.get(host.attachments(), Holder::Player(player)).unwrap_or_default()
}

/// Changes an online player's research; false when they're offline.
pub fn update(host: &mut dyn ServerHost, player: u128, change: impl FnOnce(&mut Research)) -> bool {
    let Ok(mut r) = RESEARCH.get(host.attachments(), Holder::Player(player)) else {
        return false;
    };
    change(&mut r);
    remember(LoopSide::Server, player, &r);
    let done = RESEARCH.set(host.attachments(), Holder::Player(player), r).is_ok();
    // A crafting grid they have open may now make (or no longer make) a researched recipe. The game remakes it
    // only outside the player's own turn (a command of theirs is one), so on the next tick.
    let mut queue = REFRESH.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !queue.contains(&player) {
        queue.push(player);
    }
    done
}

/// Players whose crafting grids [`tick`] remakes.
static REFRESH: Mutex<Vec<u128>> = Mutex::new(Vec::new());

/// Each server tick: remakes the crafting results of players whose research changed.
pub fn tick(host: &mut dyn ServerHost) {
    let queue = std::mem::take(&mut *REFRESH.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    for player in queue {
        if let Some(p) = host.player(player) {
            p.crafting_changed(host);
        }
    }
}

/// The local player's research, as the server synced it to this client.
pub fn client(host: &dyn ClientHost) -> Research {
    use mod_api::AttachmentQueries;
    let Some(me) = host.local_player() else {
        return Research::default();
    };
    host.query(&RESEARCH)
        .ok()
        .and_then(|q| q.get(mod_api::AttachmentHolder::Player(me)).ok().flatten())
        .unwrap_or_default()
}

// --- what a scan is worth (ScanRewards) --------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScanKind {
    Block,
    Mob,
    Biome,
}

impl ScanKind {
    pub fn first_kb(self) -> i64 {
        match self {
            ScanKind::Block => 4,
            ScanKind::Mob => 8,
            ScanKind::Biome => 16,
        }
    }

    pub fn prefix(self) -> &'static str {
        match self {
            ScanKind::Block => "block",
            ScanKind::Mob => "mob",
            ScanKind::Biome => "biome",
        }
    }
}

/// Scans after the first that still pay.
pub const REPEATS: i32 = 4;
pub const REPEAT_KB: i64 = 1;

/// KB for scanning something of `kind` that this player has scanned `times_before` times.
pub fn reward(kind: ScanKind, times_before: i32) -> i64 {
    if times_before <= 0 {
        kind.first_kb()
    } else if times_before <= REPEATS {
        REPEAT_KB
    } else {
        0
    }
}

// --- research-locked crafting ------------------------------------------------------------------------

/// One `juicetersgrid:researched_shaped` recipe, trimmed to its pattern's used rows and columns.
#[derive(Clone, Debug, PartialEq)]
struct Recipe {
    width: usize,
    height: usize,
    cells: Vec<Option<ItemKey>>,
    result: ItemKey,
    count: u32,
    research: String,
    json: String,
}

impl Recipe {
    fn read(json: &str, items: &HashMap<String, ItemKey>) -> Result<Recipe, String> {
        let value = Json::parse(json)?;
        let item = |id: &str| items.get(id).copied().ok_or_else(|| format!("unknown item {id}"));
        let rows: Vec<&str> = value
            .get("pattern")
            .and_then(Json::as_array)
            .ok_or("no pattern")?
            .iter()
            .map(|r| r.as_str().ok_or("a pattern row isn't text"))
            .collect::<Result<_, _>>()?;
        let mut key: HashMap<char, ItemKey> = HashMap::new();
        for (symbol, id) in value.get("key").and_then(Json::as_object).ok_or("no key")? {
            let c = symbol.chars().next().ok_or("an empty key")?;
            key.insert(c, item(id.as_str().ok_or("a key isn't an item id")?)?);
        }
        let grid: Vec<Vec<Option<ItemKey>>> = rows
            .iter()
            .map(|row| {
                row.chars()
                    .map(|c| if c == ' ' { Ok(None) } else { key.get(&c).copied().map(Some).ok_or(format!("'{c}' isn't in the key")) })
                    .collect::<Result<Vec<_>, String>>()
            })
            .collect::<Result<_, _>>()?;
        let width = grid.iter().map(Vec::len).max().unwrap_or(0);
        let mut cells = Vec::new();
        for row in &grid {
            for x in 0..width {
                cells.push(row.get(x).copied().flatten());
            }
        }
        let (cells, width, height) = trim(&cells, width, grid.len());
        if cells.is_empty() || width > 3 || height > 3 {
            return Err("the pattern doesn't fit a crafting grid".into());
        }
        let result = value.get("result").ok_or("no result")?;
        Ok(Recipe {
            width,
            height,
            cells,
            result: item(result.get("id").and_then(Json::as_str).ok_or("no result id")?)?,
            count: result.get("count").and_then(Json::as_number).unwrap_or(1.0) as u32,
            research: value.get("research").and_then(Json::as_str).ok_or("no research")?.to_owned(),
            json: json.to_owned(),
        })
    }

    fn matches(&self, grid: &[Option<ItemKey>], width: usize, height: usize) -> bool {
        shaped_match(&self.cells, self.width, self.height, grid, width, height)
    }
}

/// The grid holds the (trimmed) pattern, as it is or mirrored, and nothing else (vanilla's shaped match).
fn shaped_match<T: Copy + PartialEq>(
    pattern: &[Option<T>],
    pw: usize,
    ph: usize,
    grid: &[Option<T>],
    width: usize,
    height: usize,
) -> bool {
    let (cells, w, h) = trim(grid, width, height);
    if w != pw || h != ph || w == 0 {
        return false;
    }
    let same = |mirror: bool| {
        (0..h).all(|y| {
            (0..w).all(|x| {
                let px = if mirror { w - 1 - x } else { x };
                cells[y * w + x] == pattern[y * w + px]
            })
        })
    };
    same(false) || same(true)
}

/// `cells` (`width` by `height`, row by row) cut to the rows and columns that hold something.
fn trim<T: Copy>(cells: &[Option<T>], width: usize, height: usize) -> (Vec<Option<T>>, usize, usize) {
    let used = |x: usize, y: usize| cells.get(y * width + x).is_some_and(Option::is_some);
    let cols: Vec<usize> = (0..width).filter(|&x| (0..height).any(|y| used(x, y))).collect();
    let rows: Vec<usize> = (0..height).filter(|&y| (0..width).any(|x| used(x, y))).collect();
    let (Some(&x0), Some(&x1), Some(&y0), Some(&y1)) = (cols.first(), cols.last(), rows.first(), rows.last()) else {
        return (Vec::new(), 0, 0);
    };
    let mut out = Vec::new();
    for y in y0..=y1 {
        for x in x0..=x1 {
            out.push(cells[y * width + x]);
        }
    }
    (out, x1 - x0 + 1, y1 - y0 + 1)
}

/// Every researched recipe the game has loaded, on this side. A reload adds its recipes again; identical ones
/// are shared.
static RECIPES: Mutex<Vec<Recipe>> = Mutex::new(Vec::new());

fn recipes() -> std::sync::MutexGuard<'static, Vec<Recipe>> {
    RECIPES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn grid_keys(cells: &[Option<ItemStack>]) -> Vec<Option<ItemKey>> {
    cells.iter().map(|c| c.as_ref().map(ItemStack::item)).collect()
}

/// The researched recipe a grid holds, if any.
fn researched_in(cells: &[Option<ItemStack>], width: usize) -> Option<Recipe> {
    let width = width.max(1);
    let keys = grid_keys(cells);
    let height = keys.len() / width;
    recipes().iter().find(|r| r.matches(&keys, width, height)).cloned()
}

/// The `researched_shaped` crafting kind: a shaped recipe that makes its result. Which players may take it is
/// [`choose`]'s.
pub struct ResearchedShaped {
    pub items: HashMap<String, ItemKey>,
}

impl CraftingRecipeKind for ResearchedShaped {
    type Value = u32;

    fn codec(&self) -> Option<CraftingRecipeCodec<u32>> {
        Some(CraftingRecipeCodec::wire())
    }

    fn decode(&self, json: &str) -> Result<u32, String> {
        let recipe = Recipe::read(json, &self.items)?;
        let mut all = recipes();
        if let Some(i) = all.iter().position(|r| *r == recipe) {
            return Ok(i as u32);
        }
        all.push(recipe);
        Ok(all.len() as u32 - 1)
    }

    fn write(&self, value: &u32) -> Result<String, String> {
        recipes().get(*value as usize).map(|r| r.json.clone()).ok_or_else(|| "unknown recipe".into())
    }

    fn matches(&self, value: &u32, grid: CraftingGrid) -> bool {
        let keys = grid_keys(&grid.cells);
        recipes().get(*value as usize).is_some_and(|r| r.matches(&keys, grid.width as usize, grid.height as usize))
    }

    fn assemble(&self, value: &u32, _grid: CraftingGrid) -> Option<ItemStack> {
        let all = recipes();
        let recipe = all.get(*value as usize)?;
        ItemStack::new(recipe.result, recipe.count.max(1))
    }
}

/// The one `juicetersgrid:research_lock` recipe.
pub const LOCK_RECIPE: &str = "juicetersgrid:research_lock";

/// The `research_lock` crafting kind, of the one recipe that stands in for every researched recipe a player
/// hasn't researched: it matches any grid that holds one, and makes a Locked Recipe named after the research.
/// Taking that gives every ingredient back, so it costs nothing.
pub struct ResearchLock {
    pub placeholder: ItemKey,
}

impl CraftingRecipeKind for ResearchLock {
    type Value = u32;

    fn codec(&self) -> Option<CraftingRecipeCodec<u32>> {
        Some(CraftingRecipeCodec::wire())
    }

    fn decode(&self, _json: &str) -> Result<u32, String> {
        Ok(0)
    }

    fn write(&self, _value: &u32) -> Result<String, String> {
        Ok("{}".into())
    }

    fn matches(&self, _value: &u32, grid: CraftingGrid) -> bool {
        researched_in(&grid.cells, grid.width as usize).is_some()
    }

    fn assemble(&self, _value: &u32, grid: CraftingGrid) -> Option<ItemStack> {
        let recipe = researched_in(&grid.cells, grid.width as usize)?;
        let mut stack = ItemStack::of(self.placeholder);
        if let Some(node) = by_id(&recipe.research) {
            let _ = stack.apply_components(&locked_name(node));
        }
        Some(stack)
    }

    /// One of each ingredient comes back, to the cell it was taken from.
    fn remaining_items(&self, _value: &u32, grid: CraftingGrid) -> Option<Vec<Option<ItemStack>>> {
        Some(grid.cells.iter().map(|c| c.as_ref().and_then(|s| ItemStack::new(s.item(), 1))).collect())
    }
}

/// The components naming a Locked Recipe after `node`: "Needs research: <node>" in red.
fn locked_name(node: &Node) -> Compound {
    let mut research = Compound::new();
    research.insert("translate".into(), Tag::String(node.name_key().as_str().into()));
    let mut name = Compound::new();
    name.insert("translate".into(), Tag::String(format!("{MOD}.research.recipe_locked").as_str().into()));
    name.insert("with".into(), Tag::List(vec![Tag::Compound(research)]));
    name.insert("color".into(), Tag::String("red".into()));
    name.insert("italic".into(), Tag::Byte(0));
    let mut patch = Compound::new();
    patch.insert("minecraft:custom_name".into(), Tag::Compound(name));
    patch
}

/// What each player has researched, for [`choose`], which can't read the game: the server's for every player
/// it has, the client's for its own player. The two are kept apart, as a game hosted on this computer has both.
static KNOWN: Mutex<[BTreeMap<u128, BTreeSet<String>>; 2]> = Mutex::new([BTreeMap::new(), BTreeMap::new()]);

fn known() -> std::sync::MutexGuard<'static, [BTreeMap<u128, BTreeSet<String>>; 2]> {
    KNOWN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn side_index(side: LoopSide) -> usize {
    usize::from(side == LoopSide::Client)
}

fn remember(side: LoopSide, player: u128, r: &Research) {
    known()[side_index(side)].insert(player, r.unlocked.clone());
}

/// A player joined: what they've researched, for their crafting grids.
pub fn player_joined(host: &mut dyn ServerHost, player: u128) {
    let r = of(host, player);
    remember(LoopSide::Server, player, &r);
}

/// The world closed: its players' research goes with it.
pub fn forget_all() {
    known()[0].clear();
}

/// Each client tick: this player's research, as the server last synced it.
pub fn client_tick(host: &dyn ClientHost) {
    if let Some(me) = host.local_player().map(|p| p.uuid()) {
        let r = client(host);
        let mut all = known();
        let mine = &mut all[1];
        if mine.get(&me) != Some(&r.unlocked) {
            mine.clear();
            mine.insert(me, r.unlocked);
        }
    }
}

/// `crafting_recipe_choice`: a grid that holds a researched recipe matches it and the lock. A player who has the
/// research gets the recipe; anyone else, and a crafter, the lock.
pub fn choose(side: LoopSide, event: &mut CraftingRecipeChoiceEvent<'_>) {
    let Some(lock) = event.recipes.iter().position(|r| r == LOCK_RECIPE) else {
        return;
    };
    let Some(recipe) = researched_in(event.grid, event.width as usize) else {
        return;
    };
    let real = (0..event.recipes.len()).find(|&i| i != lock && event.results.get(i).is_some_and(|s| s.item() == recipe.result));
    let allowed = event.player.is_some_and(|p| {
        recipe.research == ROOT || known()[side_index(side)].get(&p).is_some_and(|set| set.contains(&recipe.research))
    });
    event.choice = match (allowed, real) {
        (true, Some(i)) => i,
        _ => lock,
    } as u32;
}

/// `item_crafted`: a Locked Recipe was taken. Its research is named on the player's action bar.
pub fn took_locked(host: &mut dyn ServerHost, player: u128, inputs: &[Option<ItemStack>]) {
    let width = if inputs.len() == 9 { 3 } else { 2 };
    let Some(node) = researched_in(inputs, width).and_then(|r| by_id(&r.research)) else {
        return;
    };
    if let Some(p) = host.player(player) {
        let mut style = mod_api::text::TextStyle::default();
        style.color = Some("red".to_owned());
        let line = Text::translate(&format!("{MOD}.research.recipe_locked"), vec![Text::translate(&node.name_key(), vec![])])
            .with_style(style);
        let _ = p.action_bar(host, line);
    }
}

/// The Locked Recipe: never kept. In an inventory it's gone the next tick, and dropped, at once.
pub struct LockedRecipeItem;

#[mod_api::horizon_part]
impl mod_api::ItemPart for LockedRecipeItem {
    fn inventory_tick(&self, host: &mut dyn ServerHost, event: &mut InventoryTickEvent<'_>) {
        if let (Some(player), Ok(slot)) = (host.players().acting_player(), u32::try_from(event.slot)) {
            if slot < 36 {
                let _ = player.set_inventory_slot(host, slot, None);
            }
        }
    }

    fn on_entity_item_update(&self, host: &mut dyn ServerHost, event: &mut OnEntityItemUpdateEvent<'_>) -> Flow {
        event.item.entity().discard(host);
        Flow::Cancel
    }
}

// --- /jg research ------------------------------------------------------------------------------------

pub fn usages() -> Vec<mod_api::Command> {
    ["jg research list", "jg research grant <node:word>", "jg research revoke <node:word>", "jg research scans reset"]
        .into_iter()
        .map(|usage| mod_api::Command::op(usage, 2))
        .collect()
}

/// `/jg research ...` for the player running it.
pub fn run(host: &mut dyn ServerHost, literals: &[&str], node: Option<&str>, player: Option<u128>) -> Option<Text> {
    let lit = |s: String| Text::literal(s);
    let ["jg", "research", ..] = literals else {
        return None;
    };
    let Some(player) = player else {
        return Some(lit("Run it as a player.".into()));
    };
    let all: Vec<&str> = NODES.iter().filter(|n| !n.preview() && !n.is_root()).map(|n| n.id).collect();
    let pick = |node: Option<&str>| -> Result<Vec<&'static str>, String> {
        match node {
            Some("all") => Ok(NODES.iter().filter(|n| !n.preview() && !n.is_root()).map(|n| n.id).collect()),
            Some(id) => by_id(id).map(|n| vec![n.id]).ok_or(format!("No research node '{id}'.")),
            None => Err("Name a node, or all.".into()),
        }
    };
    Some(match literals {
        [_, _, "list"] => {
            let r = of(host, player);
            lit(format!(
                "{} of {} researched: {}. {} things scanned.",
                r.unlocked.len(),
                all.len(),
                r.unlocked.iter().cloned().collect::<Vec<_>>().join(", "),
                r.scans.len()
            ))
        }
        [_, _, "grant"] => match pick(node) {
            Ok(ids) => {
                update(host, player, |r| r.unlocked.extend(ids.iter().map(|id| (*id).to_owned())));
                lit(format!("Researched {}.", ids.join(", ")))
            }
            Err(e) => lit(e),
        },
        [_, _, "revoke"] => match pick(node) {
            Ok(ids) => {
                update(host, player, |r| r.unlocked.retain(|u| !ids.contains(&u.as_str())));
                lit(format!("Forgot {}.", ids.join(", ")))
            }
            Err(e) => lit(e),
        },
        [_, _, "scans", "reset"] => {
            update(host, player, |r| r.scans.clear());
            lit("Scan history cleared.".into())
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_hangs_together() {
        assert_eq!(nodes().len(), 51);
        assert_eq!(nodes()[0].id, ROOT);
        for (i, n) in nodes().iter().enumerate() {
            assert_eq!(n.index(), i);
            for r in n.requires {
                let req = by_id(r).unwrap_or_else(|| panic!("{} needs unknown {r}", n.id));
                assert!(req.index() < i || req.col < n.col, "{} needs {r} from further right", n.id);
            }
        }
        assert_eq!(by_id("server_room").map(|n| (n.data_kb, n.cycles)), Some((96, 240_000)));
        assert!(by_id("logging_in").is_some_and(Node::preview));
    }

    #[test]
    fn scans_pay_less_each_time() {
        assert_eq!(reward(ScanKind::Biome, 0), 16);
        assert_eq!(reward(ScanKind::Mob, 0), 8);
        assert_eq!(reward(ScanKind::Block, 1), 1);
        assert_eq!(reward(ScanKind::Block, 4), 1);
        assert_eq!(reward(ScanKind::Block, 5), 0);
        let mut r = Research::default();
        for _ in 0..10 {
            r.record_scan("mob:minecraft:cow");
        }
        assert_eq!(r.scan_count("mob:minecraft:cow"), REPEATS + 1);
    }

    #[test]
    fn nodes_open_in_order() {
        let mut r = Research::default();
        let sixteen = by_id("sixteen_bits").unwrap();
        let linear = by_id("linear_thinking").unwrap();
        assert!(r.has(ROOT));
        assert!(r.can_start(sixteen));
        assert!(!r.can_start(linear));
        r.unlocked.insert("sixteen_bits".into());
        assert!(!r.can_start(sixteen));
        assert!(r.can_start(linear));
        assert!(!r.can_start(by_id("logging_in").unwrap()));
        let back = decode(&encode(&r).unwrap()).unwrap();
        assert_eq!(back, r);
    }

    #[test]
    fn shaped_patterns_match_anywhere_and_mirrored() {
        let k = |n: u32| Some(n);
        let pattern = [k(1), k(2), None, k(1)];
        let m = |grid: &[Option<u32>], size: usize| shaped_match(&pattern, 2, 2, grid, size, size);
        // Bottom-right of a 3x3 grid.
        assert!(m(&[None, None, None, None, k(1), k(2), None, None, k(1)], 3));
        // Mirrored.
        assert!(m(&[k(2), k(1), k(1), None], 2));
        assert!(!m(&[k(1), k(2), k(1), None], 2));
        assert!(!m(&[k(1), k(2), None, k(1), None, None, None, None, k(3)], 3));
        assert!(!m(&[None, None, None, None], 2));
    }
}
