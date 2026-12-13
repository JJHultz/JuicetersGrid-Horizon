//! The Gear Panel (key K): the dials of the gear a player has on them, as the mod's own screen, with a tab for each
//! piece: the one in hand, the boots, the pad. Every line has its overclock and its habits, and up to three dials of
//! its own. It also draws the small heat gauge by the crosshair.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use mod_api::{
    ClientHost, DrawContext, Flow, GuiLayerPostEvent, Identifier, ItemKey, ScreenKeyPressedPreEvent,
    ScreenMouseButtonPressedPreEvent, ScreenRenderPostEvent, Text,
};

use crate::gear::{self, Gear, Kind, Line};
use crate::gear_item::{self, Held};
use crate::num_pad_panel;
use crate::server_rack::tr;
use crate::util::{self, MOD, crt, inside, tab_rect};

const W: f32 = 222.0;
const H: f32 = 176.0;
pub const CRT: [f32; 4] = [8.0, 17.0, 206.0, 151.0];
/// Where the rows' choices start, and how tall each is.
const CHOICE_X: f32 = CRT[0] + 64.0;
pub const CHOICE_H: f32 = 11.0;
const DIAL: f32 = 20.0;
const CHOICE: f32 = 45.0;

pub const FACE: u32 = 0xFF14261A;
pub const FACE_OVER: u32 = 0xFF1C3A24;
pub const FACE_ON: u32 = 0xFF2A6B3C;
pub const LINE: u32 = 0xFF1F4A2A;

static OPEN: AtomicBool = AtomicBool::new(false);
/// Its key was pressed while it was open: the next client tick closes it.
static CLOSE: AtomicBool = AtomicBool::new(false);
/// Its top-left corner as last drawn.
static ORIGIN: Mutex<[f32; 2]> = Mutex::new([0.0; 2]);

fn ours(host: &dyn ClientHost) -> bool {
    OPEN.load(Ordering::Relaxed) && host.mod_screen() == Some(MOD)
}

/// Each client tick: K opens it when there's gear in hand, and it notices when it was closed.
pub fn client_tick(host: &mut dyn ClientHost) {
    if CLOSE.swap(false, Ordering::Relaxed) && ours(&*host) {
        host.mod_screen_close(MOD);
    }
    if host.consume_click(MOD, gear_item::KEY_PANEL) && host.mod_screen().is_none() {
        let first = pieces(&*host).first().map(|h| h.kind.line);
        if first.is_some() && host.mod_screen_open(MOD) {
            *TAB.lock().unwrap_or_else(|e| e.into_inner()) = first;
            JUNK_PAGE.store(false, Ordering::Relaxed);
            OPEN.store(true, Ordering::Relaxed);
        }
    } else if OPEN.load(Ordering::Relaxed) && host.mod_screen() != Some(MOD) {
        OPEN.store(false, Ordering::Relaxed);
    }
}

// --- its tabs --------------------------------------------------------------------------------------------

/// The line whose tab is picked.
static TAB: Mutex<Option<Line>> = Mutex::new(None);

/// The gear the player has on them: what they hold first, then what works without being held.
fn pieces(host: &dyn ClientHost) -> Vec<Held> {
    let Some(me) = host.local_player() else {
        return Vec::new();
    };
    let mut found: Vec<Held> = gear_item::held(host, me).into_iter().collect();
    for line in [Line::SafeBoots, Line::NumPad] {
        if found.iter().all(|h| h.kind.line != line) {
            found.extend(gear_item::carried(host, me, line));
        }
    }
    found
}

/// The piece whose tab is picked, or the first.
fn chosen(host: &dyn ClientHost) -> Option<Held> {
    let tab = *TAB.lock().unwrap_or_else(|e| e.into_inner());
    let mut pieces = pieces(host);
    let at = pieces.iter().position(|h| Some(h.kind.line) == tab).unwrap_or(0);
    (at < pieces.len()).then(|| pieces.swap_remove(at))
}

// --- its rows --------------------------------------------------------------------------------------------

/// One setting: its label's key, what pressing a choice sends, its choices (lang keys; the dial's are numbers),
/// which is on, and why it can't be set (a lang key), if it can't.
#[derive(Debug)]
struct Row {
    name: &'static str,
    action: i32,
    choices: Vec<&'static str>,
    on: usize,
    locked: Option<&'static str>,
}

fn rows(g: &Gear, k: Kind) -> Vec<Row> {
    const STEPS: [&str; 6] = ["0", "1", "2", "3", "4", "5"];
    let v2 = (k.v < 2).then_some("needs.v2");
    let mut rows = vec![Row {
        name: "overclock",
        action: gear_item::OVERCLOCK,
        choices: STEPS[..=usize::from(k.version().max_overclock)].to_vec(),
        on: usize::from(g.overclock),
        locked: v2,
    }];
    // A dial is locked by what it needs, unless the gear has that.
    let needs = |action: i32, what: &'static str| v2.or((!gear_item::dial_open(g, k, action)).then_some(what));
    rows.extend(match k.line {
        Line::Switchblade => vec![
            Row {
                name: "mines",
                action: gear_item::MODE,
                choices: vec!["area", "vein", "single"],
                on: usize::from(g.mode),
                locked: needs(gear_item::MODE, "needs.batch_job"),
            },
            Row {
                name: "drops",
                action: gear_item::LOOT,
                choices: vec!["lossless", "lossy", "plain"],
                on: usize::from(g.loot),
                locked: needs(gear_item::LOOT, "needs.lossless_lossy"),
            },
            Row {
                name: "folds",
                action: gear_item::MANUAL,
                choices: vec!["itself", "by_hand"],
                on: usize::from(g.manual),
                locked: v2,
            },
        ],
        Line::Microkernel => vec![
            Row {
                name: "fells",
                action: gear_item::MODE,
                choices: vec!["tree", "single"],
                on: usize::from(g.mode.min(1)),
                locked: needs(gear_item::MODE, "needs.tree_traversal"),
            },
            Row {
                name: "digs",
                action: gear_item::LOOT,
                choices: vec!["area", "single"],
                on: usize::from(g.loot.min(1)),
                locked: needs(gear_item::LOOT, "needs.flat_file"),
            },
            Row {
                name: "heads",
                action: gear_item::MANUAL,
                choices: vec!["itself", "by_hand"],
                on: usize::from(g.manual),
                locked: v2,
            },
        ],
        Line::PatchCable => vec![
            Row {
                name: "pulls",
                action: gear_item::MODE,
                choices: vec!["to_you", "nothing"],
                on: usize::from(g.mode.min(1)),
                locked: v2,
            },
            Row {
                name: "tails",
                action: gear_item::LOOT,
                choices: vec!["all_tails", "single"],
                on: usize::from(g.loot.min(1)),
                locked: v2,
            },
        ],
        Line::SafeBoots => vec![
            Row {
                name: "walls",
                action: gear_item::MODE,
                choices: vec!["walk_up", "dont"],
                on: usize::from(g.mode.min(1)),
                locked: needs(gear_item::MODE, "needs.sticky_keys"),
            },
            Row {
                name: "water",
                action: gear_item::LOOT,
                choices: vec!["walk_on", "dont"],
                on: usize::from(g.loot.min(1)),
                locked: needs(gear_item::LOOT, "needs.float"),
            },
            Row {
                name: "spot",
                action: gear_item::SPOT,
                choices: if g.has(gear::RESTORE_POINT) { vec!["save_here", "go_there"] } else { vec!["save_here"] },
                // It's something to do, not something that's set.
                on: usize::MAX,
                locked: (k.v < 3).then_some("needs.v3"),
            },
        ],
        Line::NumPad => vec![],
    });
    rows
}

// --- the junk page ---------------------------------------------------------------------------------------

/// The Microkernel's junk list is open, in place of its dials.
static JUNK_PAGE: AtomicBool = AtomicBool::new(false);

const CELL: f32 = 19.0;
const PER_ROW: usize = 10;
/// The corner of the list's cells, and of those for what the player carries.
const JUNK_AT: [f32; 2] = [CRT[0] + 8.0, CRT[1] + 18.0];
const CARRIED_AT: [f32; 2] = [CRT[0] + 8.0, CRT[1] + 76.0];
/// Kinds of things shown of what's carried.
const MOST_CARRIED: usize = 30;

/// What opens the page, beside the last dial; and what leaves it again.
fn junk_button() -> [f32; 4] {
    choice_rect(3, 2)
}

const BACK: [f32; 4] = [CRT[0] + CRT[2] - 40.0, CRT[1] + 4.0, 36.0, CHOICE_H];

fn cell([x, y]: [f32; 2], i: usize) -> [f32; 4] {
    [x + (i % PER_ROW) as f32 * CELL, y + (i / PER_ROW) as f32 * CELL, 18.0, 18.0]
}

fn on_junk_page(held: &Held) -> bool {
    JUNK_PAGE.load(Ordering::Relaxed) && gear_item::dial_open(&held.gear, held.kind, gear_item::JUNK)
}

/// The kinds of things the player carries that aren't junk yet, gear left out.
fn carried(host: &dyn ClientHost, g: &Gear) -> Vec<(ItemKey, String)> {
    let mut found: Vec<(ItemKey, String)> = Vec::new();
    for stack in host.local_player().and_then(|me| me.inventory(host)).unwrap_or_default() {
        let item = stack.item();
        if found.iter().any(|(seen, _)| *seen == item) || gear_item::kind_in(&stack).is_some() {
            continue;
        }
        let id = item.id(host);
        if !g.junk.contains(&id) && id != "minecraft:air" {
            found.push((item, id));
        }
    }
    found.truncate(MOST_CARRIED);
    found
}

/// The item a click at `at` (from the screen's corner) puts on the list or takes off it.
fn junk_at(host: &dyn ClientHost, g: &Gear, at: [f32; 2]) -> Option<String> {
    let listed = g.junk.iter().enumerate().find(|(i, _)| inside(at, cell(JUNK_AT, *i))).map(|(_, id)| id.clone());
    listed.or_else(|| carried(host, g).into_iter().enumerate().find(|(i, _)| inside(at, cell(CARRIED_AT, *i))).map(|(_, (_, id))| id))
}

/// An item's name from its id.
fn thing_name(host: &dyn ClientHost, id: &str) -> String {
    let path = id.replace(':', ".");
    ["item", "block"]
        .iter()
        .map(|kind| format!("{kind}.{path}"))
        .find_map(|key| Some(tr(host, &key, &[])).filter(|name| *name != key))
        .unwrap_or_else(|| id.to_owned())
}

fn draw_junk(host: &dyn ClientHost, draw: &mut dyn DrawContext, g: &Gear, [ox, oy]: [f32; 2], mouse: [f32; 2]) {
    let left = ox + JUNK_AT[0];
    let line = |draw: &mut dyn DrawContext, name: &str, y: f32, color: u32| util::crt_line(draw, &say(host, name, &[]), [left, oy + y], color);
    line(draw, "junk", CRT[1] + 7.0, crt::BRIGHT);
    button(host, draw, "junk.back", [ox + BACK[0], oy + BACK[1], BACK[2], BACK[3]], mouse, false);
    line(draw, if g.junk.is_empty() { "junk.none" } else { "junk.off" }, JUNK_AT[1] + 2.0 * CELL + 2.0, crt::DIM);
    draw.fill([ox + CRT[0] + 5.0, oy + CARRIED_AT[1] - 12.0, CRT[2] - 10.0, 1.0], LINE);
    line(draw, "junk.how", CARRIED_AT[1] - 8.0, crt::DIM);
    let listed: Vec<(Option<ItemKey>, String)> =
        g.junk.iter().map(|id| (Identifier::parse(id).ok().and_then(|id| host.item_key(&id)), id.clone())).collect();
    let carried: Vec<_> = carried(host, g).into_iter().map(|(key, id)| (Some(key), id)).collect();
    let mut name = None;
    for (corner, things, room) in [(JUNK_AT, listed, gear_item::MOST_JUNK), (CARRIED_AT, carried, 0)] {
        for i in 0..things.len().max(room) {
            let [x, y, w, h] = cell(corner, i);
            let rect = [ox + x, oy + y, w, h];
            let over = inside(mouse, rect) && i < things.len();
            draw.fill(rect, if over { FACE_OVER } else { FACE });
            if let Some((key, id)) = things.get(i) {
                if let Some(key) = key {
                    draw.item(*key, [rect[0] + 1.0, rect[1] + 1.0], 16.0);
                }
                if over {
                    name = Some(thing_name(host, id));
                }
            }
        }
    }
    if let Some(name) = name {
        let _ = draw.gui_tooltip(&[Text::literal(name)], mouse);
    }
}

fn row_y(i: usize) -> f32 {
    // The dial has a line under it that says what it does.
    CRT[1] + 60.0 + i as f32 * 13.0 + if i > 0 { 9.0 } else { 0.0 }
}

fn choice_rect(row: usize, choice: usize) -> [f32; 4] {
    let w = if row == 0 { DIAL } else { CHOICE };
    [CHOICE_X + choice as f32 * (w + 2.0), row_y(row), w, CHOICE_H]
}

/// The choice at `at` (from the screen's corner), as the action it sends.
fn pressed(g: &Gear, k: Kind, at: [f32; 2]) -> Option<(i32, i32)> {
    for (i, row) in rows(g, k).iter().enumerate().filter(|(_, r)| r.locked.is_none()) {
        for c in 0..row.choices.len() {
            if inside(at, choice_rect(i, c)) {
                return (c != row.on).then_some((row.action, c as i32));
            }
        }
    }
    None
}

// --- drawing ---------------------------------------------------------------------------------------------

pub fn say(host: &dyn ClientHost, name: &str, args: &[String]) -> String {
    tr(host, &format!("{MOD}.gear_panel.{name}"), args).to_uppercase()
}

/// A CRT button with a word on it.
pub fn button(host: &dyn ClientHost, draw: &mut dyn DrawContext, name: &str, rect: [f32; 4], mouse: [f32; 2], on: bool) {
    let label = if name.len() == 1 { name.to_owned() } else { say(host, name, &[]) };
    let face = match () {
        _ if on => FACE_ON,
        _ if inside(mouse, rect) => FACE_OVER,
        _ => FACE,
    };
    draw.fill(rect, face);
    let w = draw.text_width(&label) * crt::SCALE;
    let at = [rect[0] + ((rect[2] - w) / 2.0).round(), rect[1] + 3.0];
    util::crt_line(draw, &label, at, if on { crt::BRIGHT } else { crt::GREEN });
}

pub fn clock(host: &dyn ClientHost) -> i64 {
    host.clock().map_or(0, |c| c.game_time)
}

pub fn render(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    if !ours(host) {
        return;
    }
    let mouse = event.screen.mouse;
    let draw = &mut *event.draw;
    let [sw, sh] = draw.size();
    let [ox, oy] = [((sw - W) / 2.0).floor(), ((sh - H) / 2.0).floor()];
    *ORIGIN.lock().unwrap_or_else(|e| e.into_inner()) = [ox, oy];
    draw.fill_gradient([0.0, 0.0, sw, sh], 0x6010_1010, 0x8010_1010);
    draw.sprite("juicetersgrid:gui/gear_panel", [0.0, 0.0, W, H], [ox, oy, W, H], None);
    draw.text(&tr(host, &format!("key.{MOD}.gear_panel"), &[]), [ox + 8.0, oy + 5.0], crt::LABEL, false);
    let held = chosen(host);
    let pieces = pieces(host);
    for (i, piece) in pieces.iter().enumerate().filter(|_| pieces.len() > 1) {
        let on = held.as_ref().is_some_and(|h| h.kind == piece.kind);
        let at = util::draw_tab(draw, [ox, oy], i, on);
        draw.item_stack(&piece.stack, at, 16.0);
    }
    let Some(held) = held else {
        util::crt_line(draw, &say(host, "empty", &[]), [ox + CRT[0] + 8.0, oy + CRT[1] + 8.0], crt::DIM);
        return;
    };
    let (g, k) = (&held.gear, held.kind);
    if on_junk_page(&held) {
        return draw_junk(host, draw, g, [ox, oy], mouse);
    }
    let left = ox + CRT[0] + 5.0;

    // The gear and its gauges.
    draw.item_stack(&held.stack, [left + 2.0, oy + CRT[1] + 4.0], 48.0);
    let x = ox + CHOICE_X;
    let mut y = oy + CRT[1] + 7.0;
    let name = tr(host, &format!("item.{MOD}.{}", k.version().item), &[]);
    util::crt_line(draw, &format!("{} {}", name.to_uppercase(), g.version_text(k)), [x, y], crt::BRIGHT);
    y += 12.0;
    let most = k.version().durability;
    let left_over = most.saturating_sub(held.stack.damage());
    let mut gauges = vec![("wear", left_over as f32 / most as f32, if held.shut_down() { crt::RED } else { crt::GREEN })];
    if k.v >= 2 {
        let capacity = g.capacity(k).max(1);
        gauges.push(("charge", g.charge as f32 / capacity as f32, 0xFF40C8FF));
        let heat = g.heat_now(clock(host)) / gear::OVERHEAT;
        gauges.push(("heat", heat, if g.hot { crt::RED } else { crt::AMBER }));
    }
    for (label, share, color) in gauges {
        util::crt_line(draw, &say(host, label, &[]), [x, y], crt::GREEN);
        let bar = [x + 40.0, y, 62.0, 5.0];
        draw.fill(bar, FACE);
        draw.fill([bar[0], bar[1], (bar[2] * share.clamp(0.0, 1.0)).round(), bar[3]], color);
        util::crt_line(draw, &format!("{:.0}%", share * 100.0), [x + 106.0, y], crt::DIM);
        y += 10.0;
    }

    // The settings.
    draw.fill([left, oy + row_y(0) - 5.0, CRT[2] - 10.0, 1.0], LINE);
    for (i, row) in rows(g, k).iter().enumerate() {
        let y = oy + row_y(i);
        let color = if row.locked.is_some() { crt::DIM } else { crt::GREEN };
        util::crt_line(draw, &say(host, row.name, &[]), [left, y + 3.0], color);
        if let Some(why) = row.locked {
            util::crt_line(draw, &say(host, why, &[]), [x, y + 3.0], crt::DIM);
            continue;
        }
        for (c, label) in row.choices.iter().enumerate() {
            let [cx, cy, cw, ch] = choice_rect(i, c);
            button(host, draw, label, [ox + cx, oy + cy, cw, ch], mouse, c == row.on);
        }
    }
    if gear_item::dial_open(g, k, gear_item::JUNK) {
        let [bx, by, bw, bh] = junk_button();
        button(host, draw, "junk", [ox + bx, oy + by, bw, bh], mouse, false);
    }
    if k.v >= 2 {
        let step = f32::from(g.overclock);
        let what = if g.overclock == 0 {
            say(host, "stock", &[])
        } else {
            let (mining, cooldown) = (step * gear::OVERCLOCK_MINING, step * gear::OVERCLOCK_COOLDOWN as f32);
            let args = match k.line {
                Line::PatchCable => vec![cooldown],
                Line::SafeBoots => vec![step * 0.05],
                Line::NumPad => vec![cooldown],
                _ => vec![mining, cooldown],
            };
            let args: Vec<String> = args.iter().map(|n| format!("{:.0}", n * 100.0)).collect();
            say(host, &format!("clocked.{}", k.line.id()), &args)
        };
        util::crt_line(draw, &what, [x, oy + row_y(0) + CHOICE_H + 2.0], crt::DIM);
    }

    if k.line == Line::NumPad {
        return num_pad_panel::draw(host, draw, &held, [ox, oy], mouse);
    }

    // What it has learned.
    let mut y = oy + row_y(3) + CHOICE_H + 5.0;
    draw.fill([left, y - 2.0, CRT[2] - 10.0, 1.0], LINE);
    util::crt_line(draw, &say(host, "habits", &[]), [left, y + 2.0], crt::GREEN);
    let habits = g.habits();
    if habits.is_empty() {
        for line in crate::research_screen::wrap_px(draw, &say(host, if k.line == Line::SafeBoots { "habits.none.walk" } else { "habits.none" }, &[]), CRT[2] - 74.0, "", 2) {
            util::crt_line(draw, &line, [x, y + 2.0], crt::DIM);
            y += crt::LINE;
        }
        return;
    }
    for (key, n) in habits {
        let name = habit_text(host, key);
        util::crt_line(draw, &format!("{name} +10%"), [x, y + 2.0], crt::BRIGHT);
        let count = util::fe(i64::from(n));
        let w = draw.text_width(&count) * crt::SCALE;
        util::crt_line(draw, &count, [ox + CRT[0] + CRT[2] - 6.0 - w, y + 2.0], crt::DIM);
        y += crt::LINE;
    }
}

fn habit_text(host: &dyn ClientHost, key: &str) -> String {
    let (kind, id) = key.split_once(':').unwrap_or(("block", key));
    let kind = if kind == "mob" { "entity" } else { "block" };
    tr(host, &format!("{kind}.{}", id.replace(':', ".")), &[]).to_uppercase()
}

/// The heat gauge: a short bar under the crosshair while the gear in hand is warm, or Turbo is on.
pub fn hud(host: &dyn ClientHost, event: &mut GuiLayerPostEvent<'_>) {
    if event.layer != "minecraft:crosshair" {
        return;
    }
    let Some(held) = host.local_player().and_then(|me| gear_item::held(host, me)).filter(|h| h.kind.v >= 2) else {
        return;
    };
    let (g, now) = (&held.gear, clock(host));
    let (share, color) = if g.turbo {
        (1.0 - (now - g.turbo_at) as f32 / held.kind.line.burst().map_or(1, |b| b.ticks) as f32, 0xFF40C8FF)
    } else {
        (g.heat_now(now) / gear::OVERHEAT, if g.hot { 0xFFFF5540 } else { 0xFFFFAE2E })
    };
    if share <= 0.02 {
        return;
    }
    let [w, h] = event.draw.size();
    let [x, y] = [(w / 2.0).floor() - 10.0, (h / 2.0).floor() + 14.0];
    event.draw.fill([x - 1.0, y - 1.0, 22.0, 4.0], 0x80000000);
    event.draw.fill([x, y, (20.0 * share.min(1.0)).ceil(), 2.0], color);
}

// --- input -----------------------------------------------------------------------------------------------

pub fn mouse_pressed(host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
    if !ours(host) || event.button != 0 {
        return Flow::Continue;
    }
    let Some(held) = chosen(host) else {
        return Flow::Continue;
    };
    let [ox, oy] = *ORIGIN.lock().unwrap_or_else(|e| e.into_inner());
    let [mx, my] = event.screen.mouse;
    let pieces = pieces(host);
    let tab = (0..pieces.len()).find(|i| pieces.len() > 1 && inside([mx - ox, my - oy], tab_rect(*i)));
    if let Some(piece) = tab.and_then(|i| pieces.get(i)) {
        *TAB.lock().unwrap_or_else(|e| e.into_inner()) = Some(piece.kind.line);
        return Flow::Cancel;
    }
    let at = [mx - ox, my - oy];
    if on_junk_page(&held) {
        if inside(at, BACK) {
            JUNK_PAGE.store(false, Ordering::Relaxed);
        } else if let Some(id) = junk_at(host, &held.gear, at) {
            gear_item::queue_named(held.kind.line, gear_item::JUNK, 0, id);
        }
        return Flow::Cancel;
    }
    if inside(at, junk_button()) && gear_item::dial_open(&held.gear, held.kind, gear_item::JUNK) {
        JUNK_PAGE.store(true, Ordering::Relaxed);
        return Flow::Cancel;
    }
    if held.kind.line == Line::NumPad && num_pad_panel::pressed(host, &held, at) {
        return Flow::Cancel;
    }
    if let Some((action, value)) = pressed(&held.gear, held.kind, [mx - ox, my - oy]) {
        gear_item::queue(held.kind.line, action, value);
        return Flow::Cancel;
    }
    Flow::Continue
}

/// K closes it again.
pub fn key_pressed(host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
    let its_key = || host.mod_key(MOD, gear_item::KEY_PANEL).is_some_and(|(key, _)| key == event.key);
    if ours(host) && !event.repeat && its_key() {
        CLOSE.store(true, Ordering::Relaxed);
        return Flow::Cancel;
    }
    Flow::Continue
}

#[cfg(test)]
mod tests {
    use super::*;

    fn middle([x, y, w, h]: [f32; 4]) -> [f32; 2] {
        [x + w / 2.0, y + h / 2.0]
    }

    const fn blade(v: u8) -> Kind {
        Kind::new(Line::Switchblade, v)
    }

    #[test]
    fn a_choice_sends_what_it_says() {
        let mut g = Gear::fresh(blade(3));
        assert_eq!(pressed(&g, blade(3), middle(choice_rect(0, 5))), Some((gear_item::OVERCLOCK, 5)));
        // Already there.
        assert_eq!(pressed(&g, blade(3), middle(choice_rect(0, 0))), None);
        assert_eq!(pressed(&g, blade(3), middle(choice_rect(1, 1))), Some((gear_item::MODE, 1)));
        // Not until it's fitted.
        assert_eq!(pressed(&g, blade(3), middle(choice_rect(2, 1))), None);
        g.fit(gear::LOSSLESS_LOSSY);
        assert_eq!(pressed(&g, blade(3), middle(choice_rect(2, 1))), Some((gear_item::LOOT, 1)));
        assert_eq!(pressed(&g, blade(3), middle(choice_rect(3, 1))), Some((gear_item::MANUAL, 1)));
    }

    #[test]
    fn older_gear_has_fewer_dials() {
        assert!(rows(&Gear::fresh(blade(1)), blade(1)).iter().all(|r| r.locked.is_some()));
        assert_eq!(pressed(&Gear::fresh(blade(2)), blade(2), middle(choice_rect(0, 4))), None);
        assert_eq!(rows(&Gear::fresh(blade(2)), blade(2))[0].choices.len(), 4);
        assert_eq!(rows(&Gear::fresh(blade(2)), blade(2))[1].locked, Some("needs.batch_job"));
    }

    #[test]
    fn a_junk_list_fits_the_panel() {
        let [x, y, w, h] = cell(CARRIED_AT, MOST_CARRIED - 1);
        assert!(x + w <= CRT[0] + CRT[2] - 2.0 && y + h <= CRT[1] + CRT[3] - 1.0);
        let [_, y, _, h] = cell(JUNK_AT, gear_item::MOST_JUNK - 1);
        assert!(y + h < CARRIED_AT[1] - 12.0);
        // Its button is where no Microkernel dial has a choice.
        let k = Kind::new(Line::Microkernel, 3);
        assert!(rows(&Gear::fresh(k), k)[3].choices.len() <= 2);
    }

    #[test]
    fn everything_fits_the_panel() {
        let [x, _, w, _] = choice_rect(0, 5);
        assert!(x + w <= CRT[0] + CRT[2] - 3.0);
        let [x, _, w, _] = choice_rect(1, 2);
        assert!(x + w <= CRT[0] + CRT[2] - 1.0);
        assert!(row_y(3) + CHOICE_H + 7.0 + 3.0 * crt::LINE <= CRT[1] + CRT[3]);
    }
}
