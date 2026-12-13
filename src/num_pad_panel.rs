//! The Num Pad's half of the Gear Panel: its keycaps, what the picked one does, and the keycaps the player carries,
//! which a click fits.

use mod_api::{ClientHost, DrawContext};

use crate::gear::{self, Gear, Kind};
use crate::gear_item::{self, Held};
use crate::gear_panel::{CHOICE_H, CRT, FACE, FACE_ON, FACE_OVER, LINE, button, clock, say};
use crate::num_pad::{self, Key};
use crate::server_rack::tr;
use crate::util::{self, MOD, crt, inside};

const CELL: f32 = 18.0;
const PITCH: f32 = 20.0;
const LEFT: f32 = CRT[0] + 4.0;
/// Where its rows are: the pad's keycaps, the picked one's name and text, and the keycaps carried.
const CAPS_Y: f32 = CRT[1] + 81.0;
const NAME_Y: f32 = CRT[1] + 104.0;
const TEXT_Y: f32 = CRT[1] + 114.0;
const CARRIED_Y: f32 = CRT[1] + 132.0;
const BUTTON: f32 = 40.0;

fn cell(y: f32, i: usize) -> [f32; 4] {
    [LEFT + i as f32 * PITCH, y, CELL, CELL]
}

/// Takes the picked keycap out; has it fire along with every other.
const TAKE: [f32; 4] = [CRT[0] + CRT[2] - 4.0 - BUTTON, NAME_Y - 3.0, BUTTON, CHOICE_H];
const COMBO: [f32; 4] = [TAKE[0] - 2.0 - BUTTON, TAKE[1], BUTTON, CHOICE_H];

fn picked(g: &Gear) -> Option<(usize, &'static Key, i32)> {
    let slot = usize::from(g.picked);
    let cap = g.caps[slot].as_ref()?;
    Some((slot, num_pad::key(&cap.id)?, cap.uses))
}

/// The kinds of keycaps the player carries that the pad doesn't have.
fn spare(host: &dyn ClientHost, g: &Gear) -> Vec<&'static Key> {
    let mut found: Vec<&'static Key> = Vec::new();
    for stack in host.local_player().and_then(|me| me.inventory(host)).unwrap_or_default() {
        if let Some(key) = num_pad::keycap_in(&stack)
            && found.iter().all(|k| k.id != key.id)
            && g.caps.iter().flatten().all(|cap| cap.id != key.id)
        {
            found.push(key);
        }
    }
    found
}

/// What a click at `at` (from the screen's corner) asks for.
fn asked(g: &Gear, k: Kind, spare: &[&'static Key], at: [f32; 2]) -> Option<(i32, i32, &'static str)> {
    if let Some(slot) = (0..Gear::cap_room(k)).find(|i| inside(at, cell(CAPS_Y, *i))) {
        return g.caps[slot].as_ref().map(|_| (num_pad::PICK, slot as i32, ""));
    }
    if let Some((slot, ..)) = picked(g) {
        if inside(at, TAKE) {
            return Some((num_pad::TAKE, slot as i32, ""));
        }
        if inside(at, COMBO) && g.forked(k.v, gear::KEY_COMBO) {
            return Some((num_pad::COMBO, slot as i32, ""));
        }
    }
    let i = (0..spare.len()).find(|i| inside(at, cell(CARRIED_Y, *i)))?;
    Some((num_pad::FIT, 0, spare[i].id))
}

pub fn pressed(host: &dyn ClientHost, held: &Held, at: [f32; 2]) -> bool {
    let Some((action, value, name)) = asked(&held.gear, held.kind, &spare(host, &held.gear), at) else {
        return false;
    };
    gear_item::queue_named(held.kind.line, action, value, name.to_owned());
    true
}

pub fn draw(host: &dyn ClientHost, draw: &mut dyn DrawContext, held: &Held, [ox, oy]: [f32; 2], mouse: [f32; 2]) {
    let (g, k, now) = (&held.gear, held.kind, clock(host));
    let at = |[x, y, w, h]: [f32; 4]| [ox + x, oy + y, w, h];
    let mut tip: Option<&'static Key> = None;
    let live = g.caps_live(k);
    for slot in 0..Gear::cap_room(k) {
        let rect = at(cell(CAPS_Y, slot));
        let over = inside(mouse, rect);
        let cap = g.caps[slot].as_ref().and_then(|cap| Some((cap, num_pad::key(&cap.id)?)));
        let on = cap.is_some() && slot == usize::from(g.picked);
        if usize::from(g.combo) == slot + 1 {
            draw.fill([rect[0] - 1.0, rect[1] - 1.0, CELL + 2.0, CELL + 2.0], crt::AMBER);
            draw.fill(rect, 0xFF08120C);
        }
        draw.fill(rect, if on { FACE_ON } else if over && cap.is_some() { FACE_OVER } else { FACE });
        if let Some((cap, key)) = cap {
            if let Some(item) = num_pad::item(key) {
                draw.item(item, [rect[0] + 1.0, rect[1] + 1.0], 16.0);
            }
            let wait = g.cap_wait(slot, now);
            let share = if slot >= live { 1.0 } else { wait as f32 / g.cap_cooldown(k, key, cap.uses).max(1) as f32 };
            let tall = (CELL * share.clamp(0.0, 1.0)).ceil();
            draw.fill([rect[0], rect[1] + CELL - tall, CELL, tall], 0xA0081008);
            if over {
                tip = Some(key);
            }
        } else {
            util::crt_line(draw, &num_pad::digit(slot).to_string(), [rect[0] + 7.0, rect[1] + 6.0], crt::DIM);
        }
    }

    let left = ox + LEFT;
    match picked(g) {
        Some((slot, key, uses)) => {
            let wait = format!("{:.1}", g.cap_cooldown(k, key, uses) as f64 / 20.0);
            let name = words(host, key, "").to_uppercase();
            let about = say(host, "cap", &[num_pad::digit(slot).to_string(), name, key.level(uses).to_string(), wait]);
            util::crt_line(draw, &about, [left, oy + NAME_Y], crt::BRIGHT);
            let mut what = words(host, key, ".what");
            if let Some(next) = key.next(uses) {
                what = format!("{what} {}", tr(host, &format!("{MOD}.gear_panel.cap.next"), &[next.to_string()]));
            }
            let wide = CRT[2] - 8.0;
            for (i, line) in crate::research_screen::wrap_px(draw, &what.to_uppercase(), wide, "", 2).iter().enumerate() {
                util::crt_line(draw, line, [left, oy + TEXT_Y + i as f32 * crt::LINE], crt::DIM);
            }
            button(host, draw, "cap.take", at(TAKE), mouse, false);
            if g.forked(k.v, gear::KEY_COMBO) {
                button(host, draw, "cap.combo", at(COMBO), mouse, usize::from(g.combo) == slot + 1);
            }
        }
        None => util::crt_line(draw, &say(host, "cap.empty", &[]), [left, oy + NAME_Y], crt::DIM),
    }

    draw.fill([ox + CRT[0] + 4.0, oy + CARRIED_Y - 2.0, CRT[2] - 8.0, 1.0], LINE);
    let spare = spare(host, g);
    if spare.is_empty() {
        util::crt_line(draw, &say(host, "cap.no_spare", &[]), [left, oy + CARRIED_Y + 6.0], crt::DIM);
    }
    for (i, key) in spare.iter().enumerate() {
        let rect = at(cell(CARRIED_Y, i));
        let over = inside(mouse, rect);
        draw.fill(rect, if over { FACE_OVER } else { FACE });
        if let Some(item) = num_pad::item(key) {
            draw.item(item, [rect[0] + 1.0, rect[1] + 1.0], 16.0);
        }
        if over {
            tip = Some(key);
        }
    }
    if let Some(key) = tip {
        let _ = draw.gui_tooltip(&[num_pad::name(key), num_pad::what(key)], mouse);
    }
}

/// A keycap's name, or what it does.
fn words(host: &dyn ClientHost, key: &Key, which: &str) -> String {
    tr(host, &format!("{MOD}.gear.cap.{}{which}", key.id), &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gear::{CAPS, Cap, Line};

    fn middle([x, y, w, h]: [f32; 4]) -> [f32; 2] {
        [x + w / 2.0, y + h / 2.0]
    }

    #[test]
    fn everything_fits_the_panel() {
        for (y, n) in [(CAPS_Y, CAPS), (CARRIED_Y, num_pad::KEYS.len())] {
            let [x, y, w, h] = cell(y, n - 1);
            assert!(x + w <= CRT[0] + CRT[2] - 2.0 && y + h <= CRT[1] + CRT[3] - 1.0);
        }
        assert!(CAPS_Y + CELL < TAKE[1] + 1.0 && TEXT_Y + 2.0 * crt::LINE <= CARRIED_Y);
    }

    #[test]
    fn a_click_asks_for_what_it_is_on() {
        let k = Kind::new(Line::NumPad, 2);
        let mut g = Gear::fresh(k);
        let spare = [&num_pad::KEYS[3], &num_pad::KEYS[0]];
        assert_eq!(asked(&g, k, &spare, middle(cell(CARRIED_Y, 1))), Some((num_pad::FIT, 0, "keycap_shift")));
        // Nothing to pick or take out yet.
        assert_eq!(asked(&g, k, &spare, middle(cell(CAPS_Y, 0))), None);
        assert_eq!(asked(&g, k, &spare, middle(TAKE)), None);
        g.caps[0] = Some(Cap { id: "keycap_esc".into(), ..Cap::default() });
        assert_eq!(asked(&g, k, &[], middle(cell(CAPS_Y, 0))), Some((num_pad::PICK, 0, "")));
        assert_eq!(asked(&g, k, &[], middle(TAKE)), Some((num_pad::TAKE, 0, "")));
        // A combo takes its fork.
        assert_eq!(asked(&g, k, &[], middle(COMBO)), None);
        g.fit(gear::KEY_COMBO);
        assert_eq!(asked(&g, k, &[], middle(COMBO)), Some((num_pad::COMBO, 0, "")));
    }
}
