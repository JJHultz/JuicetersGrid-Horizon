//! The Gear Panel (key K): the held gear's dials, as the mod's own screen. Overclock, what the Batch Job fork
//! mines, what Lossless / Lossy does to drops and who folds it, plus what it has learned. It also draws the small
//! heat gauge by the crosshair.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use mod_api::{
    ClientHost, Flow, GuiLayerPostEvent, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent,
    ScreenRenderPostEvent,
};

use crate::gear::{self, Gear};
use crate::server_rack::tr;
use crate::switchblade::{self, Held};
use crate::util::{self, MOD, crt};

const W: f32 = 222.0;
const H: f32 = 176.0;
const CRT: [f32; 4] = [8.0, 17.0, 206.0, 151.0];
/// Where the rows' choices start, and how tall each is.
const CHOICE_X: f32 = CRT[0] + 64.0;
const CHOICE_H: f32 = 11.0;
const DIAL: f32 = 20.0;
const CHOICE: f32 = 45.0;

const FACE: u32 = 0xFF14261A;
const FACE_OVER: u32 = 0xFF1C3A24;
const FACE_ON: u32 = 0xFF2A6B3C;
const LINE: u32 = 0xFF1F4A2A;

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
    if host.consume_click(MOD, switchblade::KEY_PANEL) && host.mod_screen().is_none() {
        let holding = host.local_player().is_some_and(|me| switchblade::held(&*host, me).is_some());
        if holding && host.mod_screen_open(MOD) {
            OPEN.store(true, Ordering::Relaxed);
        }
    } else if OPEN.load(Ordering::Relaxed) && host.mod_screen() != Some(MOD) {
        OPEN.store(false, Ordering::Relaxed);
    }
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

fn rows(g: &Gear, v: u8) -> [Row; 4] {
    const STEPS: [&str; 6] = ["0", "1", "2", "3", "4", "5"];
    let v2 = (v < 2).then_some("needs.v2");
    [
        Row {
            name: "overclock",
            action: switchblade::OVERCLOCK,
            choices: STEPS[..=usize::from(gear::version(v).max_overclock)].to_vec(),
            on: usize::from(g.overclock),
            locked: v2,
        },
        Row {
            name: "mines",
            action: switchblade::MODE,
            choices: vec!["area", "vein", "single"],
            on: usize::from(g.mode),
            locked: v2.or((!g.forked(v, gear::BATCH_JOB)).then_some("needs.batch_job")),
        },
        Row {
            name: "drops",
            action: switchblade::LOOT,
            choices: vec!["lossless", "lossy", "plain"],
            on: usize::from(g.loot),
            locked: v2.or((!g.has(gear::LOSSLESS_LOSSY)).then_some("needs.lossless_lossy")),
        },
        Row {
            name: "folds",
            action: switchblade::MANUAL,
            choices: vec!["itself", "by_hand"],
            on: usize::from(g.manual),
            locked: v2,
        },
    ]
}

fn row_y(i: usize) -> f32 {
    // The dial has a line under it that says what it does.
    CRT[1] + 60.0 + i as f32 * 13.0 + if i > 0 { 9.0 } else { 0.0 }
}

fn choice_rect(row: usize, choice: usize) -> [f32; 4] {
    let w = if row == 0 { DIAL } else { CHOICE };
    [CHOICE_X + choice as f32 * (w + 2.0), row_y(row), w, CHOICE_H]
}

fn inside(at: [f32; 2], [x, y, w, h]: [f32; 4]) -> bool {
    at[0] >= x && at[0] < x + w && at[1] >= y && at[1] < y + h
}

/// The choice at `at` (from the screen's corner), as the action it sends.
fn pressed(g: &Gear, v: u8, at: [f32; 2]) -> Option<(i32, i32)> {
    for (i, row) in rows(g, v).iter().enumerate().filter(|(_, r)| r.locked.is_none()) {
        for c in 0..row.choices.len() {
            if inside(at, choice_rect(i, c)) {
                return (c != row.on).then_some((row.action, c as i32));
            }
        }
    }
    None
}

// --- drawing ---------------------------------------------------------------------------------------------

fn say(host: &dyn ClientHost, name: &str, args: &[String]) -> String {
    tr(host, &format!("{MOD}.gear_panel.{name}"), args).to_uppercase()
}

fn held_here(host: &dyn ClientHost) -> Option<Held> {
    switchblade::held(host, host.local_player()?)
}

fn clock(host: &dyn ClientHost) -> i64 {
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
    let Some(held) = held_here(host) else {
        util::crt_line(draw, &say(host, "empty", &[]), [ox + CRT[0] + 8.0, oy + CRT[1] + 8.0], crt::DIM);
        return;
    };
    let (g, v) = (&held.gear, held.version);
    let left = ox + CRT[0] + 5.0;

    // The gear and its gauges.
    draw.item_stack(&held.stack, [left + 2.0, oy + CRT[1] + 4.0], 48.0);
    let x = ox + CHOICE_X;
    let mut y = oy + CRT[1] + 7.0;
    let name = tr(host, &format!("item.{MOD}.{}", ["switchblade", "managed_switchblade", "core_switchblade"][usize::from(v) - 1]), &[]);
    util::crt_line(draw, &format!("{} {}", name.to_uppercase(), g.version_text(v)), [x, y], crt::BRIGHT);
    y += 12.0;
    let most = gear::version(v).durability;
    let left_over = most.saturating_sub(held.stack.damage());
    let mut gauges = vec![("wear", left_over as f32 / most as f32, if held.shut_down() { crt::RED } else { crt::GREEN })];
    if v >= 2 {
        let capacity = g.capacity(v).max(1);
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
    for (i, row) in rows(g, v).iter().enumerate() {
        let y = oy + row_y(i);
        let color = if row.locked.is_some() { crt::DIM } else { crt::GREEN };
        util::crt_line(draw, &say(host, row.name, &[]), [left, y + 3.0], color);
        if let Some(why) = row.locked {
            util::crt_line(draw, &say(host, why, &[]), [x, y + 3.0], crt::DIM);
            continue;
        }
        for (c, label) in row.choices.iter().enumerate() {
            let [cx, cy, cw, ch] = choice_rect(i, c);
            let rect = [ox + cx, oy + cy, cw, ch];
            let face = match () {
                _ if c == row.on => FACE_ON,
                _ if inside(mouse, rect) => FACE_OVER,
                _ => FACE,
            };
            draw.fill(rect, face);
            let label = if i == 0 { (*label).to_owned() } else { say(host, label, &[]) };
            let w = draw.text_width(&label) * crt::SCALE;
            let color = if c == row.on { crt::BRIGHT } else { crt::GREEN };
            util::crt_line(draw, &label, [rect[0] + ((cw - w) / 2.0).round(), rect[1] + 3.0], color);
        }
    }
    if v >= 2 {
        let step = f32::from(g.overclock);
        let what = if g.overclock == 0 {
            say(host, "stock", &[])
        } else {
            let args = [step * gear::OVERCLOCK_MINING * 100.0, step * gear::OVERCLOCK_COOLDOWN as f32 * 100.0];
            say(host, "clocked", &args.map(|n| format!("{n:.0}")))
        };
        util::crt_line(draw, &what, [x, oy + row_y(0) + CHOICE_H + 2.0], crt::DIM);
    }

    // What it has learned.
    let mut y = oy + row_y(3) + CHOICE_H + 5.0;
    draw.fill([left, y - 2.0, CRT[2] - 10.0, 1.0], LINE);
    util::crt_line(draw, &say(host, "habits", &[]), [left, y + 2.0], crt::GREEN);
    let habits = g.habits();
    if habits.is_empty() {
        for line in crate::research_screen::wrap_px(draw, &say(host, "habits.none", &[]), CRT[2] - 74.0, "", 2) {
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
    let Some(held) = held_here(host).filter(|h| h.version >= 2) else {
        return;
    };
    let (g, now) = (&held.gear, clock(host));
    let (share, color) = if g.turbo {
        (1.0 - (now - g.turbo_at) as f32 / gear::TURBO_TICKS as f32, 0xFF40C8FF)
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
    let Some(held) = held_here(host) else {
        return Flow::Continue;
    };
    let [ox, oy] = *ORIGIN.lock().unwrap_or_else(|e| e.into_inner());
    let [mx, my] = event.screen.mouse;
    if let Some((action, value)) = pressed(&held.gear, held.version, [mx - ox, my - oy]) {
        switchblade::queue(action, value);
        return Flow::Cancel;
    }
    Flow::Continue
}

/// K closes it again.
pub fn key_pressed(host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
    let its_key = || host.mod_key(MOD, switchblade::KEY_PANEL).is_some_and(|(key, _)| key == event.key);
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

    #[test]
    fn a_choice_sends_what_it_says() {
        let mut g = Gear::fresh(3);
        assert_eq!(pressed(&g, 3, middle(choice_rect(0, 5))), Some((switchblade::OVERCLOCK, 5)));
        // Already there.
        assert_eq!(pressed(&g, 3, middle(choice_rect(0, 0))), None);
        assert_eq!(pressed(&g, 3, middle(choice_rect(1, 1))), Some((switchblade::MODE, 1)));
        // Not until it's fitted.
        assert_eq!(pressed(&g, 3, middle(choice_rect(2, 1))), None);
        g.fit(gear::LOSSLESS_LOSSY);
        assert_eq!(pressed(&g, 3, middle(choice_rect(2, 1))), Some((switchblade::LOOT, 1)));
        assert_eq!(pressed(&g, 3, middle(choice_rect(3, 1))), Some((switchblade::MANUAL, 1)));
    }

    #[test]
    fn older_gear_has_fewer_dials() {
        assert!(rows(&Gear::fresh(1), 1).iter().all(|r| r.locked.is_some()));
        assert_eq!(pressed(&Gear::fresh(2), 2, middle(choice_rect(0, 4))), None);
        assert_eq!(rows(&Gear::fresh(2), 2)[0].choices.len(), 4);
        assert_eq!(rows(&Gear::fresh(2), 2)[1].locked, Some("needs.batch_job"));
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
