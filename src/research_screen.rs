//! The research screen (`ResearchScreen` and `ResearchMenu`): the player's tree on a green CRT, nodes left to
//! right (drag or scroll to pan), lines to what they need, the selected node's details and a Train / Cancel
//! button below.
//!
//! A Horizon block has one menu, so the research screen is the mod's own screen (`mod_screen_open`), opened by
//! a rack screen's Research button: the server answers the button with the rack's network (its data, compute
//! and job), keeps sending it twice a second while the screen is open, and takes Train and Cancel as payloads,
//! checking them as `ResearchMenu.clickMenuButton` does. The player's unlocks come from their synced research.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{
    ClientHost, Flow, IPayloadContext, ItemKey, PayloadCodec, PayloadId, Registrar, ScreenMouseButtonPressedPreEvent,
    ScreenMouseButtonReleasedPreEvent, ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent, ScreenRenderPostEvent,
    ServerHost, Text, ToClient, ToServer,
};

use crate::research::{self, Node, Research};
use crate::research_tree::NODES;
use crate::server_rack::tr;
use crate::util::{self, MOD, crt, inside};
use crate::{data, grid};

// --- what crosses the wire -------------------------------------------------------------------------------

/// The rack's network, as `ResearchMenu.ServerData` gives it.
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct Info {
    /// UPDATE, OPEN (the screen opens) or CLOSE (it closes: the player walked off).
    pub state: i32,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub stored_kb: i64,
    pub capacity_kb: i64,
    /// Network compute, cycles/t x10.
    pub compute10: i64,
    /// The network's job: its node's index + 1, 0 for none.
    pub job: i32,
    pub permille: i32,
    /// The job is this player's.
    pub mine: bool,
    /// Seconds left; -1 while it waits for a unit.
    pub eta: i32,
}

/// What the player did on the screen.
#[derive(Clone, Debug, PartialEq, PayloadCodec)]
pub struct Action {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// A node's index (train it), CANCEL or CLOSE.
    pub action: i32,
}

const UPDATE: i32 = 0;
const OPEN: i32 = 1;
const CLOSE: i32 = 2;
const ACTION_CLOSE: i32 = -1;
const ACTION_CANCEL: i32 = -2;
/// How close a player must stay to the rack (`ResearchMenu.stillValid`: 64 = 8 blocks, squared).
const REACH_SQ: f64 = 64.0;

static TO_CLIENT: OnceLock<ToClient<Info>> = OnceLock::new();
static TO_SERVER: OnceLock<ToServer<Action>> = OnceLock::new();
/// Each node's icon, by index.
static ICONS: OnceLock<Vec<Option<ItemKey>>> = OnceLock::new();

/// A node's icon as an item id: one of this mod's, unless it names another's.
fn icon_id(n: &Node) -> String {
    if n.icon.contains(':') { n.icon.to_owned() } else { format!("{MOD}:{}", n.icon) }
}

pub fn register(registrar: &mut dyn Registrar) {
    let icons = NODES
        .iter()
        .map(|n| (!n.icon.is_empty()).then(|| registrar.item_key(&icon_id(n))))
        .collect();
    let _ = ICONS.set(icons);
    let mut payloads = registrar.payload_handlers();
    let mut view = payloads.registrar("1");
    let up = view.play_to_server_typed::<Action>(PayloadId(format!("{MOD}:research_action")), on_action);
    let down = view.play_to_client_typed::<Info>(PayloadId(format!("{MOD}:research_info")), on_info);
    let _ = TO_SERVER.set(up);
    let _ = TO_CLIENT.set(down);
}

// --- the server ------------------------------------------------------------------------------------------

/// Players with the screen open, and the rack they opened it at.
static WATCHERS: Mutex<Option<HashMap<u128, [i32; 3]>>> = Mutex::new(None);

fn watchers<T>(f: impl FnOnce(&mut HashMap<u128, [i32; 3]>) -> T) -> T {
    let mut guard = WATCHERS.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

pub fn forget_all() {
    watchers(|w| w.clear());
}

fn info(host: &mut dyn ServerHost, player: u128, rack: [i32; 3], state: i32) -> Info {
    let (stored_kb, capacity_kb) = data::network_totals(host, rack);
    let net = util::level_now(host).and_then(|level| grid::net_at(level, rack)).unwrap_or_default();
    let job = net.research;
    Info {
        state,
        x: rack[0],
        y: rack[1],
        z: rack[2],
        stored_kb,
        capacity_kb,
        compute10: net.compute10,
        job: job.map_or(0, |j| j.node as i32 + 1),
        permille: job.map_or(0, |j| j.permille.max(0)),
        mine: job.is_some_and(|j| j.owner == player),
        eta: job.map_or(0, |j| j.eta),
    }
}

fn send(host: &mut dyn ServerHost, player: u128, rack: [i32; 3], state: i32) {
    let value = info(host, player, rack, state);
    if let (Some(token), Some(p)) = (TO_CLIENT.get(), host.player(player)) {
        let _ = token.send(host, p, &value);
    }
}

/// Still near the rack it was opened at, and that is still a rack.
fn still_valid(host: &mut dyn ServerHost, player: u128, rack: [i32; 3]) -> bool {
    let Some(p) = host.player(player) else {
        return false;
    };
    let Some(at) = p.entity().position(&*host) else {
        return false;
    };
    let center = [rack[0] as f64 + 0.5, rack[1] as f64 + 0.5, rack[2] as f64 + 0.5];
    let d: f64 = (0..3).map(|i| (at[i] - center[i]).powi(2)).sum();
    d <= REACH_SQ && research::rack_at(host, rack) == Some(rack)
}

/// A rack screen's Research button: the screen opens on that rack's network.
pub fn open_for(host: &mut dyn ServerHost, player: u128, rack: [i32; 3]) {
    let Some(lower) = research::rack_at(host, rack) else {
        return;
    };
    watchers(|w| w.insert(player, lower));
    send(host, player, lower, OPEN);
}

/// After each solve: every open screen hears its network twice a second, and closes once its player walks off.
pub fn tick(host: &mut dyn ServerHost, game_time: i64) {
    if game_time % 10 != 0 {
        return;
    }
    let open: Vec<(u128, [i32; 3])> = watchers(|w| w.iter().map(|(p, r)| (*p, *r)).collect());
    for (player, rack) in open {
        if still_valid(host, player, rack) {
            send(host, player, rack, UPDATE);
        } else {
            watchers(|w| w.remove(&player));
            send(host, player, rack, CLOSE);
        }
    }
}

fn on_action(value: Action, cx: &mut dyn IPayloadContext) -> Result<(), String> {
    let player = cx.player().map_err(|e| format!("{e:?}"))?.uuid();
    let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
    let rack = [value.x, value.y, value.z];
    if watchers(|w| w.get(&player).copied()) != Some(rack) {
        return Ok(());
    }
    if value.action == ACTION_CLOSE {
        watchers(|w| w.remove(&player));
        return Ok(());
    }
    if !still_valid(host, player, rack) {
        return Ok(());
    }
    if value.action == ACTION_CANCEL {
        research::cancel(host, player, rack);
    } else if let Some(node) = usize::try_from(value.action).ok().and_then(|i| NODES.get(i)) {
        research::start(host, player, rack, node);
    }
    send(host, player, rack, UPDATE);
    Ok(())
}

// --- the client: state -----------------------------------------------------------------------------------

struct View {
    info: Info,
    selected: usize,
    tree: u8,
    scroll: f32,
    dragging: bool,
    placed: bool,
    opened: bool,
    tries: u32,
    /// The screen's top-left corner as last drawn.
    origin: [f32; 2],
}

impl View {
    fn pos(&self) -> [i32; 3] {
        [self.info.x, self.info.y, self.info.z]
    }
}

static VIEW: Mutex<Option<View>> = Mutex::new(None);
/// Actions waiting for the next client tick (screen hooks can't send).
static PENDING: Mutex<Vec<Action>> = Mutex::new(Vec::new());

fn view<T>(f: impl FnOnce(&mut Option<View>) -> T) -> T {
    f(&mut VIEW.lock().unwrap_or_else(|e| e.into_inner()))
}

fn queue(action: Action) {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push(action);
}

fn on_info(value: Info, cx: &mut dyn IPayloadContext) -> Result<(), String> {
    let host = cx.client_host().map_err(|e| format!("{e:?}"))?;
    match value.state {
        OPEN => {
            if host.mod_screen() != Some(MOD) {
                host.close_screen();
            }
            let opened = host.mod_screen() == Some(MOD) || host.mod_screen_open(MOD);
            let tree = NODES.get(1).map_or(0, |n| n.tree);
            view(|v| {
                *v = Some(View {
                    info: value,
                    selected: 1,
                    tree,
                    scroll: 0.0,
                    dragging: false,
                    placed: false,
                    opened,
                    tries: 0,
                    origin: [0.0, 0.0],
                })
            });
        }
        CLOSE => {
            let ours = view(|v| {
                let ours = v.as_ref().is_some_and(|v| v.pos() == [value.x, value.y, value.z]);
                if ours {
                    *v = None;
                }
                ours
            });
            if ours {
                host.mod_screen_close(MOD);
            }
        }
        _ => view(|v| {
            if let Some(v) = v.as_mut().filter(|v| v.pos() == [value.x, value.y, value.z]) {
                v.info = value;
            }
        }),
    }
    Ok(())
}

/// Each client tick: open the screen if it didn't open at once, notice Escape, and send what was clicked.
pub fn client_tick(host: &mut dyn ClientHost) {
    let closed = view(|v| {
        let view = v.as_mut()?;
        if !view.opened {
            view.tries += 1;
            view.opened = host.mod_screen_open(MOD);
            if !view.opened && view.tries > 40 {
                let pos = view.pos();
                *v = None;
                return Some(pos);
            }
            return None;
        }
        if host.mod_screen() != Some(MOD) {
            let pos = view.pos();
            *v = None;
            return Some(pos);
        }
        None
    });
    if let Some([x, y, z]) = closed {
        queue(Action { x, y, z, action: ACTION_CLOSE });
    }
    let actions: Vec<Action> = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
    if let Some(token) = TO_SERVER.get() {
        for a in actions {
            let _ = token.send(host, &a);
        }
    }
}

// --- the client: layout (`ResearchScreen`) ---------------------------------------------------------------

const W: f32 = 248.0;
const H: f32 = 204.0;
const TREE: [f32; 4] = [8.0, 17.0, 232.0, 109.0];
const INFO_X: f32 = 8.0;
const INFO_Y: f32 = 131.0;
const INFO_X1: f32 = 239.0;
const NODE: f32 = 22.0;
const COL0: f32 = 12.0;
const COL_STEP: f32 = 52.0;
const ROW0: f32 = 6.0;
const ROW_STEP: f32 = 26.0;
const BUTTON: [f32; 4] = [INFO_X1 - 52.0, INFO_Y + 2.0, 50.0, 12.0];

const C_LOCKED: u32 = 0xFF2A3A2E;
const C_LINE_DIM: u32 = 0xFF1F4A2A;
const C_PREVIEW: u32 = 0xFF3A3F44;
const C_FACE: u32 = 0xFF0E1A10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Unlocked,
    Available,
    Training,
    Locked,
    Preview,
}

/// The trees with nodes, in order: a tab each once there is more than one.
fn trees() -> Vec<u8> {
    let mut t: Vec<u8> = NODES.iter().map(|n| n.tree).collect();
    t.sort_unstable();
    t.dedup();
    t
}

fn in_tree(tree: u8) -> impl Iterator<Item = &'static Node> {
    NODES.iter().filter(move |n| n.tree == tree)
}

fn max_scroll(tree: u8) -> f32 {
    let max_col = in_tree(tree).map(|n| n.col).max().unwrap_or(0) as f32;
    (COL0 + max_col * COL_STEP + NODE + COL0 - TREE[2]).max(0.0)
}

fn node_xy(v: &View, n: &Node) -> [f32; 2] {
    [
        v.origin[0] + TREE[0] + COL0 + n.col as f32 * COL_STEP - v.scroll.round(),
        v.origin[1] + TREE[1] + ROW0 + n.row as f32 * ROW_STEP,
    ]
}

fn tree_rect(v: &View) -> [f32; 4] {
    [v.origin[0] + TREE[0], v.origin[1] + TREE[1], TREE[2], TREE[3]]
}

fn button_rect(v: &View) -> [f32; 4] {
    [v.origin[0] + BUTTON[0], v.origin[1] + BUTTON[1], BUTTON[2], BUTTON[3]]
}

fn training(v: &View, n: &Node) -> bool {
    v.info.job == n.index() as i32 + 1
}

fn state(v: &View, r: &Research, n: &Node) -> State {
    if r.has(n.id) || n.is_root() {
        return State::Unlocked;
    }
    if training(v, n) {
        return State::Training;
    }
    if n.preview() {
        return State::Preview;
    }
    if r.can_start(n) { State::Available } else { State::Locked }
}

fn scroll_to(v: &mut View, value: f32) {
    v.scroll = value.clamp(0.0, max_scroll(v.tree));
}

/// Once the network's first numbers arrive: select where the player is up to and pan there.
fn place_once(v: &mut View, r: &Research) {
    if v.placed {
        return;
    }
    v.placed = true;
    let pick = NODES
        .iter()
        .find(|n| training(v, n))
        .or_else(|| NODES.iter().find(|n| state(v, r, n) == State::Available))
        .or_else(|| NODES.iter().filter(|n| r.has(n.id)).last());
    if let Some(n) = pick {
        v.selected = n.index();
        v.tree = n.tree;
        scroll_to(v, COL0 + n.col as f32 * COL_STEP + NODE / 2.0 - TREE[2] / 2.0);
    }
}

// --- the client: drawing ---------------------------------------------------------------------------------

fn ours(host: &dyn ClientHost) -> bool {
    host.mod_screen() == Some(MOD)
}

pub fn render(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    if !ours(host) {
        return;
    }
    let research = research::client(host);
    let mouse = event.screen.mouse;
    let draw = &mut *event.draw;
    view(|v| {
        let Some(v) = v.as_mut() else {
            return;
        };
        let [sw, sh] = draw.size();
        v.origin = [((sw - W) / 2.0).floor(), ((sh - H) / 2.0).floor()];
        place_once(v, &research);
        draw_screen(host, draw, v, &research, mouse);
    });
}

fn lit(s: &str) -> Text {
    Text::literal(s.to_owned())
}

fn upper(host: &dyn ClientHost, key: &str) -> String {
    tr(host, key, &[]).to_uppercase()
}

/// An unlock's name: an item's, a block's, or a patch for gear.
fn item_name(host: &dyn ClientHost, id: &str) -> String {
    for key in [format!("item.{MOD}.{id}"), format!("block.{MOD}.{id}")] {
        let name = tr(host, &key, &[]);
        if name != key {
            return name;
        }
    }
    tr(host, &format!("{MOD}.gear.patch.{id}"), &[])
}

fn draw_screen(host: &dyn ClientHost, draw: &mut dyn mod_api::DrawContext, v: &View, r: &Research, mouse: [f32; 2]) {
    let [ox, oy] = v.origin;
    let [sw, sh] = draw.size();
    draw.fill_gradient([0.0, 0.0, sw, sh], 0xC010_1010, 0xD010_1010);
    draw.sprite("juicetersgrid:gui/research", [0.0, 0.0, W, H], [ox, oy, W, H], None);
    draw.text(&tr(host, "container.juicetersgrid.research", &[]), [ox + 8.0, oy + 5.0], crt::LABEL, false);

    let mut tab_name = None;
    for (i, t) in trees().into_iter().enumerate() {
        let at = util::draw_tab(draw, v.origin, i, t == v.tree);
        let first = in_tree(t).next();
        if let Some(icon) = first.and_then(|n| ICONS.get()?.get(n.index()).copied().flatten()) {
            draw.item(icon, at, 16.0);
        }
        if inside([mouse[0] - ox, mouse[1] - oy], util::tab_rect(i)) {
            // Gear's tabs go by the name of the line's first version.
            tab_name = first.map(|n| if t == 0 { tr(host, &format!("{MOD}.research.tree.0"), &[]) } else { item_name(host, n.icon) });
        }
    }

    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let blink = millis / 500 % 2 == 0;
    let [tx, ty, tw, th] = tree_rect(v);
    let clipped = draw.push_clip([tx, ty, tw, th]).is_ok();
    // Lines first, so the nodes sit on top: an elbow from each requirement to the node.
    for n in in_tree(v.tree) {
        for req in n.requires {
            let Some(q) = research::by_id(req).filter(|q| q.tree == v.tree) else {
                continue;
            };
            let lit_line = (r.has(q.id) || q.is_root())
                && matches!(state(v, r, n), State::Unlocked | State::Available | State::Training);
            let color = if lit_line { crt::GREEN } else { C_LINE_DIM };
            let ([qx, qy], [nx, ny]) = (node_xy(v, q), node_xy(v, n));
            let (x0, y0, x1, y1) = (qx + NODE, qy + NODE / 2.0, nx, ny + NODE / 2.0);
            let mx = x1 - (COL_STEP - NODE) / 2.0;
            draw.fill([x0, y0, mx + 1.0 - x0, 1.0], color);
            draw.fill([mx, y0.min(y1), 1.0, (y0 - y1).abs() + 1.0], color);
            draw.fill([mx, y1, x1 - mx, 1.0], color);
        }
    }
    let mut hovered = None;
    for n in in_tree(v.tree) {
        let [x, y] = node_xy(v, n);
        if x + NODE < tx - 4.0 || x > tx + tw + 4.0 {
            continue;
        }
        let st = state(v, r, n);
        let border = match st {
            State::Unlocked => crt::GREEN,
            State::Available if blink => crt::BRIGHT,
            State::Available => crt::GREEN,
            State::Training => crt::AMBER,
            State::Locked => C_LOCKED,
            State::Preview => C_PREVIEW,
        };
        if n.index() == v.selected {
            let o = [x - 2.0, y - 2.0, NODE + 4.0, NODE + 4.0];
            draw.fill([o[0], o[1], o[2], 1.0], 0xFFFFFFFF);
            draw.fill([o[0], o[1] + o[3] - 1.0, o[2], 1.0], 0xFFFFFFFF);
            draw.fill([o[0], o[1], 1.0, o[3]], 0xFFFFFFFF);
            draw.fill([o[0] + o[2] - 1.0, o[1], 1.0, o[3]], 0xFFFFFFFF);
        }
        draw.fill([x, y, NODE, NODE], border);
        draw.fill([x + 1.0, y + 1.0, NODE - 2.0, NODE - 2.0], C_FACE);
        if let Some(icon) = ICONS.get().and_then(|icons| icons.get(n.index()).copied().flatten()) {
            draw.item(icon, [x + 3.0, y + 3.0], 16.0);
        }
        if matches!(st, State::Locked | State::Preview) {
            draw.fill([x + 1.0, y + 1.0, NODE - 2.0, NODE - 2.0], 0xB000_0000);
        }
        if st == State::Unlocked {
            draw.fill([x + NODE - 5.0, y + 2.0, 3.0, 3.0], crt::GREEN);
        }
        if st == State::Training {
            let w = ((NODE - 2.0) * v.info.permille as f32 / 1000.0).round();
            draw.fill([x + 1.0, y + NODE + 1.0, NODE - 2.0, 2.0], 0xFF3A2A10);
            draw.fill([x + 1.0, y + NODE + 1.0, w, 2.0], crt::AMBER);
        }
        if st == State::Preview && !n.arrives.is_empty() {
            util::crt_line(draw, n.arrives, [x + 2.0, y + NODE - 7.0], 0xFF8A9298);
        }
        if inside(mouse, [tx, ty, tw, th]) && inside(mouse, [x, y, NODE, NODE]) {
            hovered = Some(n);
        }
    }
    if clipped {
        let _ = draw.pop_clip();
    }

    // Where the view is along the tree.
    let max = max_scroll(v.tree);
    if max > 0.0 {
        let bar_w = (tw * tw / (tw + max)).max(16.0);
        let bx = tx + ((tw - bar_w) * v.scroll / max).round();
        draw.fill([tx, ty + th - 2.0, tw, 1.0], 0xFF13301A);
        draw.fill([bx, ty + th - 2.0, bar_w, 1.0], crt::DIM);
    }

    draw_info(host, draw, v, r, mouse);
    if let Some(name) = hovered.map(|n| tr(host, &n.name_key(), &[])).or(tab_name) {
        // Not off the top of a small window, which the tabs reach.
        let _ = draw.gui_tooltip(&[lit(&name)], [mouse[0], mouse[1].max(18.0)]);
    }
}

fn kilo(cycles: i64) -> String {
    if cycles >= 1_000_000 {
        let s = format!("{:.1}M", cycles as f64 / 1_000_000.0);
        s.replace(".0M", "M")
    } else if cycles >= 1000 {
        format!("{}K", cycles / 1000)
    } else {
        cycles.to_string()
    }
}

/// Word-wraps CRT text to `width` GUI pixels, later lines led by `indent`; past `max_lines` the last ends
/// in "...".
pub fn wrap_px(draw: &dyn mod_api::DrawContext, text: &str, width: f32, indent: &str, max_lines: usize) -> Vec<String> {
    let px = |s: &str| (draw.text_width(s) * crt::SCALE).ceil();
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split(' ') {
        let lead = if lines.is_empty() { "" } else { indent };
        let next = if line.is_empty() { word.to_owned() } else { format!("{line} {word}") };
        if !line.is_empty() && px(&format!("{lead}{next}")) > width {
            lines.push(format!("{lead}{line}"));
            line = word.to_owned();
        } else {
            line = next;
        }
    }
    if !line.is_empty() {
        lines.push(format!("{}{line}", if lines.is_empty() { "" } else { indent }));
    }
    if lines.len() <= max_lines {
        return lines;
    }
    lines.truncate(max_lines);
    let mut last = lines.pop().unwrap_or_default();
    while !last.is_empty() && px(&format!("{last}...")) > width {
        last.pop();
    }
    lines.push(format!("{}...", last.trim_end()));
    lines
}

fn unlocks_text(host: &dyn ClientHost, n: &Node) -> String {
    if n.is_root() {
        return "THE TERMINAL ERA".into();
    }
    if n.preview() {
        return format!("ARRIVES IN {}", n.arrives.to_uppercase());
    }
    n.unlocks.iter().map(|id| item_name(host, id).to_uppercase()).collect::<Vec<_>>().join(", ")
}

/// The selected node: name, what it does, what it unlocks and costs, the network, and what's happening.
fn draw_info(host: &dyn ClientHost, draw: &mut dyn mod_api::DrawContext, v: &View, r: &Research, mouse: [f32; 2]) {
    let Some(n) = NODES.get(v.selected) else {
        return;
    };
    let x = v.origin[0] + INFO_X + 3.0;
    let mut y = v.origin[1] + INFO_Y + 3.0;
    let st = state(v, r, n);
    util::crt_line(draw, &upper(host, &n.name_key()), [x, y], crt::BRIGHT);
    // The description and the unlocks share three lines; when they need four, the block packs tighter.
    let text_w = INFO_X1 - INFO_X - 6.0;
    let desc = wrap_px(draw, &tr(host, &n.desc_key(), &[]), text_w, "", 2);
    let unlocks = wrap_px(draw, &format!("UNLOCKS {}", unlocks_text(host, n)), text_w, "        ", 2);
    let tight = desc.len() + unlocks.len() > 3;
    let (pitch, gap) = if tight { (7.0, 1.0) } else { (crt::LINE, 2.0) };
    y += crt::LINE + gap + 1.0;
    for line in desc.iter().chain(&unlocks) {
        util::crt_line(draw, line, [x, y], crt::GREEN);
        y += pitch;
    }
    if !tight {
        y += pitch * (3 - desc.len() - unlocks.len()) as f32;
    }
    if !n.is_root() && !n.preview() {
        let cost = format!("COST    {} DATA + {} CYCLES", util::data_size(n.data_kb), kilo(n.cycles));
        util::crt_line(draw, &cost, [x, y], crt::GREEN);
    }
    y += crt::LINE + gap;
    let (stored, cap) = (v.info.stored_kb, v.info.capacity_kb);
    let network = format!("NETWORK {}  {} cyc/t", util::data_pair(stored, cap), util::fixed1(v.info.compute10));
    util::crt_line(draw, &network, [x, y], crt::DIM);
    y += crt::LINE + gap;

    let busy = v.info.job != 0;
    let (status, color) = match st {
        State::Unlocked => ("> RESEARCHED".to_owned(), crt::BRIGHT),
        State::Training => {
            let eta = v.info.eta;
            let when = if eta < 0 { "WAITING FOR A UNIT".to_owned() } else { format!("ETA {}:{:02}", eta / 60, eta % 60) };
            let other = if v.info.mine { "" } else { "  (ANOTHER PLAYER)" };
            (format!("> TRAINING {}%  {when}{other}", v.info.permille / 10), crt::AMBER)
        }
        State::Preview => {
            let line = tr(host, &format!("{MOD}.research.preview"), &[n.arrives.to_owned()]);
            (format!("> {}", line.to_uppercase()), crt::DIM)
        }
        State::Locked => {
            let missing = n.requires.iter().find(|r2| !r.has(r2)).and_then(|id| research::by_id(id));
            let name = missing.map_or("EARLIER RESEARCH".to_owned(), |m| upper(host, &m.name_key()));
            (format!("> NEEDS {name}"), crt::DIM)
        }
        State::Available if busy => ("> NETWORK BUSY TRAINING".to_owned(), crt::AMBER),
        State::Available if stored < n.data_kb => {
            (format!("> NEED {} MORE DATA", util::data_size(n.data_kb - stored)), crt::AMBER)
        }
        State::Available if v.info.compute10 <= 0 => ("> READY (NO COMPUTE: POWER THE RACKS)".to_owned(), crt::AMBER),
        State::Available => ("> READY TO TRAIN".to_owned(), crt::BRIGHT),
    };
    util::crt_line(draw, &status, [x, y], color);

    let (visible, active, cancel) = button_state(v, st, n);
    if visible {
        let rect = button_rect(v);
        let key = if cancel { "research.cancel" } else { "research.train" };
        let label = lit(&tr(host, &format!("{MOD}.{key}"), &[]));
        let _ = draw.widget_button(rect, &label, active, active && inside(mouse, rect));
    }
}

/// The button: (shown, enabled, is Cancel).
fn button_state(v: &View, st: State, n: &Node) -> (bool, bool, bool) {
    let can_cancel = st == State::Training && v.info.mine;
    let can_train = st == State::Available && v.info.job == 0 && v.info.stored_kb >= n.data_kb;
    (can_cancel || st == State::Available, can_cancel || can_train, can_cancel)
}

// --- the client: input -----------------------------------------------------------------------------------

pub fn mouse_pressed(host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
    if !ours(host) || event.button != 0 {
        return Flow::Continue;
    }
    let at = event.screen.mouse;
    let research = research::client(host);
    view(|v| {
        let Some(v) = v.as_mut() else {
            return Flow::Continue;
        };
        for (i, t) in trees().iter().enumerate() {
            if inside([at[0] - v.origin[0], at[1] - v.origin[1]], util::tab_rect(i)) {
                v.tree = *t;
                v.scroll = 0.0;
                if let Some(first) = in_tree(*t).next() {
                    v.selected = first.index();
                }
                return Flow::Cancel;
            }
        }
        if inside(at, tree_rect(v)) {
            if let Some(n) = in_tree(v.tree).find(|n| inside(at, [node_xy(v, n)[0], node_xy(v, n)[1], NODE, NODE])) {
                v.selected = n.index();
            } else {
                v.dragging = true;
            }
            return Flow::Cancel;
        }
        if inside(at, button_rect(v))
            && let Some(n) = NODES.get(v.selected)
        {
            let (visible, active, cancel) = button_state(v, state(v, &research, n), n);
            if visible && active {
                let [x, y, z] = v.pos();
                queue(Action { x, y, z, action: if cancel { ACTION_CANCEL } else { n.index() as i32 } });
            }
            return Flow::Cancel;
        }
        Flow::Continue
    })
}

pub fn mouse_released(host: &dyn ClientHost, _event: &mut ScreenMouseButtonReleasedPreEvent<'_>) -> Flow {
    if ours(host) {
        view(|v| {
            if let Some(v) = v.as_mut() {
                v.dragging = false;
            }
        });
    }
    Flow::Continue
}

pub fn mouse_dragged(host: &dyn ClientHost, event: &mut ScreenMouseDraggedPreEvent<'_>) -> Flow {
    if !ours(host) {
        return Flow::Continue;
    }
    view(|v| match v.as_mut() {
        Some(v) if v.dragging => {
            let to = v.scroll - event.delta[0];
            scroll_to(v, to);
            Flow::Cancel
        }
        _ => Flow::Continue,
    })
}

pub fn mouse_scrolled(host: &dyn ClientHost, event: &mut ScreenMouseScrolledPreEvent<'_>) -> Flow {
    if !ours(host) {
        return Flow::Continue;
    }
    let at = event.screen.mouse;
    view(|v| match v.as_mut() {
        Some(v) if inside(at, tree_rect(v)) => {
            let to = v.scroll - ((event.scroll[1] + event.scroll[0]) * 26.0) as f32;
            scroll_to(v, to);
            Flow::Cancel
        }
        _ => Flow::Continue,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tree_pans_as_far_as_java_lets_it() {
        // COL0 + 17 * COL_STEP + NODE + COL0 - TREE_W.
        assert_eq!(max_scroll(0), 12.0 + 17.0 * 52.0 + 22.0 + 12.0 - 232.0);
        assert_eq!(kilo(240_000), "240K");
        assert_eq!(kilo(1_500_000), "1.5M");
        assert_eq!(kilo(2_000_000), "2M");
        assert_eq!(kilo(800), "800");
    }

    #[test]
    fn data_pairs_read_as_java_writes_them() {
        assert_eq!(util::data_pair(64, 1024 * 1024), "64KB/1 GB");
        assert_eq!(util::data_pair(0, 1024 * 1024), "0/1 GB");
        assert_eq!(util::data_pair(512, 1024), "0.5/1 MB");
        assert_eq!(util::data_pair(100, 900), "100/900 KB");
        assert_eq!(util::data_pair(1536, 4096), "1.5/4 MB");
    }
}
