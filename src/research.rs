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
    AttachmentCodec, AttachmentError, AttachmentType, ClientHost, Compound, ConfigFileError, ConfigPath, CraftingGrid, CraftingRecipeChoiceEvent,
    CraftingRecipeCodec, CraftingRecipeKind, Flow, Holder, InventoryTickEvent, ItemKey, ItemStack, LevelRef,
    LoopSide, OnEntityItemUpdateEvent, ServerHost, SoundSource, Tag, Text,
};

use crate::grid::{self, JobRequest};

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

    /// Everything either record has.
    fn merged(mut self, other: Research) -> Research {
        self.unlocked.extend(other.unlocked);
        for (key, n) in other.scans {
            let mine = self.scans.entry(key).or_insert(0);
            *mine = n.max(*mine);
        }
        self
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
    let before = r.clone();
    change(&mut r);
    remember(LoopSide::Server, player, &r);
    // Scans wait for the next save, so that after a crash they go back together with the data they paid.
    if r.unlocked != before.unlocked || r.scans.len() < before.scans.len() {
        store(host, player, &r);
    }
    let done = RESEARCH.set(host.attachments(), Holder::Player(player), r).is_ok();
    // A crafting grid they have open may now make (or no longer make) a researched recipe. The game remakes it
    // only outside the player's own turn (a command of theirs is one), so on the next tick.
    let mut queue = REFRESH.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !queue.contains(&player) {
        queue.push(player);
    }
    done
}

// --- research kept with the world ---------------------------------------------------------------------
//
// Horizon's autosave (Nightly 2026-12-06) writes a player's file without its attachments, and only a clean quit
// writes them: after a crash, the attachment alone would lose everything a player has researched. So the world
// holds a copy too, as Java's `ResearchData` does: `horizon-mod-data/juicetersgrid/research/<uuid>.json`.

fn file(player: u128, suffix: &str) -> Option<ConfigPath> {
    ConfigPath::new(&format!("research/{}{suffix}.json", uuid_string(player))).ok()
}

fn to_json(r: &Research) -> String {
    let unlocked: Vec<String> = r.unlocked.iter().map(|id| format!("{id:?}")).collect();
    let scans: Vec<String> = r.scans.iter().map(|(key, n)| format!("{key:?}: {n}")).collect();
    format!("{{\n  \"unlocked\": [{}],\n  \"scans\": {{{}}}\n}}\n", unlocked.join(", "), scans.join(", "))
}

fn from_json(text: &str) -> Result<Research, String> {
    let value = Json::parse(text)?;
    let mut r = Research::default();
    for id in value.get("unlocked").and_then(Json::as_array).ok_or("no unlocked list")? {
        r.unlocked.insert(id.as_str().ok_or("a node isn't text")?.to_owned());
    }
    for (key, n) in value.get("scans").and_then(Json::as_object).ok_or("no scans")? {
        r.scans.insert(key.clone(), n.as_number().ok_or("a scan count isn't a number")? as i32);
    }
    Ok(r)
}

fn store(host: &dyn ServerHost, player: u128, r: &Research) {
    let Some(path) = file(player, "") else {
        return;
    };
    if let Err(error) = host.world_data_files().write(&path, to_json(r).as_bytes()) {
        eprintln!("JuicetersGrid: couldn't save a player's research: {error}");
    }
}

/// The world's copy of a player's research. One that can't be read is set aside, not written over.
fn stored(host: &dyn ServerHost, player: u128) -> Option<Research> {
    let path = file(player, "")?;
    let files = host.world_data_files();
    let bytes = match files.read(&path) {
        Ok(bytes) => bytes,
        Err(ConfigFileError::NotFound) => return None,
        Err(error) => {
            eprintln!("JuicetersGrid: couldn't read a player's research: {error}");
            return None;
        }
    };
    match from_json(&String::from_utf8_lossy(&bytes)) {
        Ok(r) => Some(r),
        Err(error) => {
            eprintln!("JuicetersGrid: a player's research file is damaged ({error}); keeping a copy");
            if let Some(aside) = file(player, ".damaged") {
                let _ = files.write(&aside, &bytes);
            }
            None
        }
    }
}

/// `player_save_to_file`: the game saved this player (an autosave, or they're leaving), so the world's copy is
/// brought up to date. A player who is already gone keeps the copy they have, and their own file has the rest.
pub fn player_saved(host: &mut dyn ServerHost, player: u128) {
    if let Ok(Some(r)) = RESEARCH.get_existing(host.attachments(), Holder::Player(player)) {
        store(host, player, &r);
    }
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

/// Whether a player, here or not, has researched `node`: what a machine left running by them goes by.
pub fn server_knows(host: &dyn ServerHost, player: u128, node: &str) -> bool {
    if player == 0 {
        return false;
    }
    let server = side_index(LoopSide::Server);
    if let Some(unlocked) = known()[server].get(&player) {
        return unlocked.contains(node);
    }
    // Gone since before the world was opened: the world's copy, read once.
    let unlocked = stored(host, player).unwrap_or_default().unlocked;
    let has = unlocked.contains(node);
    known()[server].insert(player, unlocked);
    has
}

/// A player joined: what they've researched, for their crafting grids.
pub fn player_joined(host: &mut dyn ServerHost, player: u128) {
    let mut r = of(host, player);
    if let Some(kept) = stored(host, player) {
        let merged = r.clone().merged(kept);
        if merged != r {
            let _ = RESEARCH.set(host.attachments(), Holder::Player(player), merged.clone());
            r = merged;
        }
    }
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

// --- training: a rack's research job (`RackBlockEntity` jobNode, jobOwner, jobProgress) ----------------

const KEY_JOB_NODE: &str = "job_node";
const KEY_JOB_OWNER: &str = "job_owner";
const KEY_JOB_PROGRESS: &str = "job_progress";
const KEY_JOB_QUEUED: &str = "job_queued_at";

/// The research a rack trains for its network.
#[derive(Clone, Copy, Debug)]
pub struct Job {
    pub node: &'static Node,
    pub owner: u128,
    pub progress: f64,
    pub queued_at: i64,
}

impl Job {
    pub fn read(nbt: &Compound) -> Option<Job> {
        use crate::server_rack::{get, string};
        let node = string(nbt, KEY_JOB_NODE).and_then(|id| by_id(&id))?;
        let owner = string(nbt, KEY_JOB_OWNER).and_then(|u| parse_uuid(&u))?;
        let progress = match get(nbt, KEY_JOB_PROGRESS) {
            Some(Tag::Double(bits)) => f64::from_bits(*bits),
            Some(Tag::Float(bits)) => f32::from_bits(*bits) as f64,
            _ => 0.0,
        };
        let queued_at = match get(nbt, KEY_JOB_QUEUED) {
            Some(Tag::Long(v)) => *v,
            Some(Tag::Int(v)) => *v as i64,
            _ => 0,
        };
        Some(Job { node, owner, progress: if progress.is_finite() { progress.max(0.0) } else { 0.0 }, queued_at })
    }

    pub fn write(&self, nbt: &mut Compound) {
        use crate::server_rack::put;
        put(nbt, KEY_JOB_NODE, Tag::String(self.node.id.into()));
        put(nbt, KEY_JOB_OWNER, Tag::String(uuid_string(self.owner).as_str().into()));
        put(nbt, KEY_JOB_PROGRESS, Tag::Double(self.progress.to_bits()));
        put(nbt, KEY_JOB_QUEUED, Tag::Long(self.queued_at));
    }

    pub fn clear(nbt: &mut Compound) {
        for key in [KEY_JOB_NODE, KEY_JOB_OWNER, KEY_JOB_PROGRESS, KEY_JOB_QUEUED] {
            crate::server_rack::take(nbt, key);
        }
    }

    fn cycles(&self) -> f64 {
        self.node.cycles.max(1) as f64
    }

    /// 0-1000.
    pub fn permille(&self) -> i32 {
        (self.progress * 1000.0 / self.cycles()).clamp(0.0, 1000.0) as i32
    }
}

/// A UUID as Java writes it (`8-4-4-4-12` hex digits).
pub fn uuid_string(uuid: u128) -> String {
    let h = format!("{uuid:032x}");
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

pub fn parse_uuid(text: &str) -> Option<u128> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok()
}

/// A rack's tick: its research job runs on what its unit gave it last tick, ends for its owner (who must be
/// on to learn it: a done job waits for them), and asks for compute again. The rack's job permille, or -1.
pub fn tick_job(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], nbt: &mut Compound) -> i32 {
    let cycles = grid::take_job_cycles(level, pos);
    let Some(mut job) = Job::read(nbt) else {
        Job::clear(nbt);
        return -1;
    };
    job.progress = (job.progress + cycles).min(job.cycles());
    let done = job.progress >= job.cycles();
    if done && finish(host, level, pos, &job) {
        Job::clear(nbt);
        return -1;
    }
    job.write(nbt);
    grid::report_job(
        level,
        pos,
        JobRequest {
            research: true,
            background: false,
            queued_at: job.queued_at,
            wants: !done,
            node: Some(job.node.index()),
            owner: job.owner,
            permille: job.permille(),
            left: job.cycles() - job.progress,
        },
    );
    job.permille()
}

fn styled(text: Text, color: &str) -> Text {
    let mut style = mod_api::text::TextStyle::default();
    style.color = Some(color.to_owned());
    text.with_style(style)
}

fn node_name(node: &Node) -> Text {
    Text::translate(&node.name_key(), vec![])
}

fn tr(key: &str, args: Vec<Text>) -> Text {
    Text::translate(&format!("{MOD}.{key}"), args)
}

/// Unlocks a done job's node for its owner, with the Java mod's message and sounds. False while they're off.
fn finish(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], job: &Job) -> bool {
    let id = job.node.id.to_owned();
    if !update(host, job.owner, |r| {
        r.unlocked.insert(id);
    }) {
        return false;
    }
    if let Some(p) = host.player(job.owner) {
        let _ = p.tell(host, styled(tr("research.done", vec![node_name(job.node)]), "green"));
        if let Some(at) = p.entity().position(&*host) {
            level.play_sound(host, "minecraft:block.note_block.bit", at, SoundSource::Players, 0.8, 2.0);
        }
    }
    let center = [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5];
    level.play_sound(host, "minecraft:block.note_block.chime", center, SoundSource::Blocks, 0.6, 1.5);
    true
}

/// The rack on `pos`'s network that trains something, and its job.
pub fn network_job(host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<([i32; 3], Job)> {
    let level = crate::util::level_now(host)?;
    let racks = grid::network_racks(level, pos).unwrap_or_else(|| vec![pos]);
    racks.into_iter().find_map(|p| {
        let data = host.block_entity(level, p)?.data(&*host)?;
        Job::read(&data).map(|job| (p, job))
    })
}

fn overlay(host: &mut dyn ServerHost, player: u128, text: Text) {
    if let Some(p) = host.player(player) {
        let _ = p.action_bar(host, text);
    }
}

/// `ResearchMenu.start`: `player` starts training `node` on the rack at `rack` (its lower half), paying its data
/// from the network.
pub fn start(host: &mut dyn ServerHost, player: u128, rack: [i32; 3], node: &'static Node) -> bool {
    let r = of(host, player);
    if !r.can_start(node) {
        if !r.has(node.id) {
            overlay(host, player, styled(tr("research.locked", vec![]), "red"));
        }
        return false;
    }
    if network_job(host, rack).is_some() {
        overlay(host, player, styled(tr("research.busy", vec![]), "red"));
        return false;
    }
    if !crate::data::take(host, rack, node.data_kb) {
        let (stored, _) = crate::data::network_totals(host, rack);
        let line = tr(
            "research.no_data",
            vec![Text::literal(crate::util::data_size(node.data_kb)), Text::literal(crate::util::data_size(stored))],
        );
        overlay(host, player, styled(line, "red"));
        return false;
    }
    let Some(level) = crate::util::level_now(host) else {
        return false;
    };
    let queued_at = level.game_time(&*host).unwrap_or(0);
    let job = Job { node, owner: player, progress: 0.0, queued_at };
    let mut c = Compound::new();
    job.write(&mut c);
    if let Some(entity) = host.block_entity(level, rack) {
        let _ = entity.merge_data(host, c);
    }
    let line = tr("research.started", vec![node_name(node), Text::literal(crate::util::data_size(node.data_kb))]);
    overlay(host, player, styled(line, "green"));
    true
}

fn clear_job_at(host: &mut dyn ServerHost, rack: [i32; 3]) {
    let Some(level) = crate::util::level_now(host) else {
        return;
    };
    let Some(entity) = host.block_entity(level, rack) else {
        return;
    };
    if let Some(mut data) = entity.data(&*host) {
        Job::clear(&mut data);
        let _ = entity.replace_data(host, data);
    }
}

/// `ResearchMenu.cancel`: the owner of the network's job stops it; its data goes back to the network.
pub fn cancel(host: &mut dyn ServerHost, player: u128, rack: [i32; 3]) -> bool {
    let Some((at, job)) = network_job(host, rack) else {
        return false;
    };
    if job.owner != player {
        return false;
    }
    clear_job_at(host, at);
    let refund = crate::data::insert(host, rack, job.node.data_kb);
    let line = tr("research.cancelled", vec![Text::literal(crate::util::data_size(refund))]);
    overlay(host, player, styled(line, "yellow"));
    true
}

// --- /jg research ------------------------------------------------------------------------------------

pub fn usages() -> Vec<mod_api::Command> {
    [
        "jg research list",
        "jg research list <player:player_name>",
        "jg research grant <player:player_name> <node:word>",
        "jg research revoke <player:player_name> <node:word>",
        "jg research finish <pos:block_pos>",
        "jg research train <pos:block_pos> <node:word>",
        "jg research cancel <pos:block_pos>",
        "jg data add <pos:block_pos> <kb:integer>",
        "jg scans reset",
        "jg scans reset <player:player_name>",
    ]
    .into_iter()
    .map(|usage| mod_api::Command::op(usage, 2))
    .collect()
}

/// What a `/jg research`, `/jg data` or `/jg scans` command was given.
pub struct Args<'a> {
    pub node: Option<&'a str>,
    pub player_name: Option<&'a str>,
    pub pos: Option<[i32; 3]>,
    pub kb: Option<i64>,
    /// Who ran it, if a player did.
    pub source: Option<u128>,
}

/// `/jg research ...`, `/jg data add` and `/jg scans reset`.
pub fn run(host: &mut dyn ServerHost, literals: &[&str], args: &Args) -> Option<Text> {
    let lit = |s: String| Text::literal(s);
    if !matches!(literals, ["jg", "research", ..] | ["jg", "data", ..] | ["jg", "scans", ..]) {
        return None;
    }
    // The named player, else whoever ran it.
    let target = match args.player_name {
        Some(name) => host.players().player_by_name(name).map(|p| p.uuid()),
        None => args.source,
    };
    let Some(target) = target else {
        return Some(lit(match args.player_name {
            Some(name) => format!("{name} isn't on."),
            None => "Name a player.".into(),
        }));
    };
    let pick = |node: Option<&str>| -> Result<Vec<&'static str>, String> {
        match node {
            Some("all") => Ok(NODES.iter().filter(|n| !n.preview() && !n.is_root()).map(|n| n.id).collect()),
            Some(id) => by_id(id).map(|n| vec![n.id]).ok_or_else(|| "Unknown research node (try tab completion).".into()),
            None => Err("Name a node, or all.".into()),
        }
    };
    Some(match literals {
        [_, "research", "list"] => {
            let r = of(host, target);
            let trainable = NODES.iter().filter(|n| !n.preview() && !n.is_root()).count();
            lit(format!(
                "{} of {trainable} researched: {}. {} things scanned.",
                r.unlocked.len(),
                r.unlocked.iter().cloned().collect::<Vec<_>>().join(", "),
                r.scans.len()
            ))
        }
        [_, "research", "grant"] => match pick(args.node) {
            Ok(ids) => {
                update(host, target, |r| r.unlocked.extend(ids.iter().map(|id| (*id).to_owned())));
                lit(format!("Researched {}.", ids.join(", ")))
            }
            Err(e) => lit(e),
        },
        [_, "research", "revoke"] => match pick(args.node) {
            Ok(ids) => {
                update(host, target, |r| r.unlocked.retain(|u| !ids.contains(&u.as_str())));
                lit(format!("Forgot {}.", ids.join(", ")))
            }
            Err(e) => lit(e),
        },
        [_, "research", "train"] => {
            let (Some(pos), Ok(ids)) = (args.pos, pick(args.node)) else {
                return Some(lit("Give a rack and a node.".into()));
            };
            let Some(node) = by_id(ids[0]) else {
                return Some(lit("Unknown research node.".into()));
            };
            let Some(rack) = rack_at(host, pos) else {
                return Some(lit("That's not a rack.".into()));
            };
            if start(host, target, rack, node) {
                lit(format!("Training {} on the rack at {:?}.", node.id, rack))
            } else {
                lit("It didn't start (see the action bar).".into())
            }
        }
        [_, "research", "cancel"] => {
            let Some(rack) = args.pos.and_then(|p| rack_at(host, p)) else {
                return Some(lit("That's not a rack.".into()));
            };
            if cancel(host, target, rack) { lit("Cancelled.".into()) } else { lit("No job of yours on that network.".into()) }
        }
        [_, "research", "finish"] => {
            let Some(rack) = args.pos.and_then(|p| rack_at(host, p)) else {
                return Some(lit("That's not a rack.".into()));
            };
            let Some(level) = crate::util::level_now(host) else {
                return None;
            };
            let Some((at, mut job)) = network_job(host, rack) else {
                return Some(lit("That network isn't training anything.".into()));
            };
            job.progress = job.cycles();
            if finish(host, level, at, &job) {
                clear_job_at(host, at);
                lit(format!("Finished {}.", job.node.id))
            } else {
                // Done, waiting for its owner: it ends when they're back.
                let mut c = Compound::new();
                job.write(&mut c);
                if let Some(entity) = host.block_entity(level, at) {
                    let _ = entity.merge_data(host, c);
                }
                lit(format!("{} is done; its owner learns it when they're back.", job.node.id))
            }
        }
        [_, "data", "add"] => {
            let (Some(pos), Some(kb)) = (args.pos, args.kb) else {
                return Some(lit("Give a rack and the KB.".into()));
            };
            let Some(rack) = rack_at(host, pos) else {
                return Some(lit("That's not a rack.".into()));
            };
            let moved = crate::data::insert(host, rack, kb.clamp(1, 100_000));
            let (stored, capacity) = crate::data::network_totals(host, rack);
            lit(format!("Wrote {moved} KB (network now {stored} / {capacity} KB)."))
        }
        [_, "scans", "reset"] => {
            update(host, target, |r| r.scans.clear());
            lit("Scan history cleared.".into())
        }
        _ => return None,
    })
}

/// The lower half of the rack (Terminal Cabinet or Server Rack) at `pos`.
pub fn rack_at(host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<[i32; 3]> {
    let level = crate::util::level_now(host)?;
    let block = level.block(&*host, pos)?.id(&*host);
    let ours = [crate::rack::BLOCK, crate::server_rack::BLOCK].iter().any(|b| block == format!("{MOD}:{b}"));
    if !ours {
        return None;
    }
    let upper = level.block_property(&*host, pos, "half").as_deref() == Some("upper");
    Some(if upper { crate::util::below(pos) } else { pos })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worlds_copy_reads_back_and_merges() {
        let mut r = Research::default();
        assert_eq!(from_json(&to_json(&r)), Ok(r.clone()));
        r.unlocked.extend(["reel_talk".to_owned(), "big_fan".to_owned()]);
        r.record_scan("mob:minecraft:pig");
        r.record_scan("mob:minecraft:pig");
        assert_eq!(from_json(&to_json(&r)), Ok(r.clone()));
        // After a crash the attachment is empty; after a clean quit both copies agree.
        assert_eq!(Research::default().merged(r.clone()), r);
        assert_eq!(r.clone().merged(r.clone()), r);
        let mut older = r.clone();
        older.unlocked.remove("big_fan");
        older.scans.insert("mob:minecraft:pig".into(), 1);
        assert_eq!(r.clone().merged(older), r);
        assert!(from_json("").is_err());
        assert!(from_json("{\"unlocked\": [").is_err());
    }

    #[test]
    fn the_tree_hangs_together() {
        assert_eq!(nodes().iter().filter(|n| n.tree == 0).count(), 51);
        for (line, tree) in crate::gear::Line::ALL.iter().zip(1..).filter(|(l, _)| by_id(l.id()).is_some()) {
            // A line's three versions and its patches, each with a node of its own id.
            let ids = line.versions().iter().map(|v| v.item).chain(line.patches().map(|p| crate::gear::PATCHES[p].id));
            for id in ids {
                assert!(by_id(id).is_some_and(|n| n.tree == tree), "{id}");
            }
            // The Num Pad has four more, which unlock nothing but keycaps.
            let keycaps = |n: &&Node| n.unlocks.iter().all(|id| id.starts_with("keycap_"));
            let others = nodes().iter().filter(|n| n.tree == tree).filter(|n| !keycaps(n)).count();
            assert_eq!(others, 3 + line.patches().len(), "{line:?}");
        }
        // Every keycap can be researched, once.
        for key in &crate::num_pad::KEYS {
            assert_eq!(nodes().iter().filter(|n| n.unlocks.contains(&key.id)).count(), 1, "{}", key.id);
        }
        assert_eq!(nodes()[0].id, ROOT);
        for (i, n) in nodes().iter().enumerate() {
            assert_eq!(n.index(), i);
            for r in n.requires {
                let req = by_id(r).unwrap_or_else(|| panic!("{} needs unknown {r}", n.id));
                assert!(req.index() < i || req.col < n.col, "{} needs {r} from further right", n.id);
                assert!(req.tree <= n.tree, "{} needs {r} from a later tab", n.id);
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
