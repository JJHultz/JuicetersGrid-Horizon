//! How a Switchblade is drawn: its parts (tools/gen_gear.py), each a model of its own, posed for how far it has
//! folded. The item's model picks one of seventeen poses by `juicetersgrid:fold`, which is asked every time the item
//! is drawn, so the blades swing smoothly while the stack itself stays the same.

use std::sync::Mutex;
use std::time::Instant;

use mod_api::{ClientHost, ItemModelRangePropertyEvent, ItemStack, SpecialModelPart, SpecialModelRenderer, Tag};

use crate::gear::{self, Gear};
use crate::switchblade;
use crate::util::MOD;

pub const PROPERTY: &str = "juicetersgrid:fold";
pub const RENDERER: &str = "juicetersgrid:switchblade";

/// A row-major 3x4 affine transform, in blocks.
type Pose = [f32; 12];

/// `a` after `b`.
fn then(a: Pose, b: Pose) -> Pose {
    let mut out = [0.0; 12];
    for r in 0..3 {
        for c in 0..4 {
            let mut v = if c == 3 { a[r * 4 + 3] } else { 0.0 };
            for k in 0..3 {
                v += a[r * 4 + k] * b[k * 4 + c];
            }
            out[r * 4 + c] = v;
        }
    }
    out
}

/// Turned `degrees` anticlockwise, seen from the front, about `(x, y)` in model units.
fn turn(degrees: f32, x: f32, y: f32) -> Pose {
    let (s, c) = degrees.to_radians().sin_cos();
    let (x, y) = (x / 16.0, y / 16.0);
    [c, -s, 0.0, x - c * x + s * y, s, c, 0.0, y - s * x - c * y, 0.0, 0.0, 1.0, 0.0]
}

/// Half a model unit a pixel, the sword's middle at 8: as tools/gen_gear.py lays its pixels out.
fn row(pixels_up: f32) -> f32 {
    (pixels_up - 20.0) * 0.5 + 8.0
}

/// The hinge's height, and where the blade's outer half begins.
const HINGE: f32 = 32.0;
const SPLIT: f32 = 10.0;
/// How far a blade swings up from hanging, and how far its outer half droops back, which makes the scythe's curve.
const SWING: f32 = 99.0;
const DROOP: f32 = 24.0;

/// The pose of a blade half (`side` 1 right, -1 left), its root and its end, `open` from 0 to 1.
fn blade(side: f32, gap: f32, open: f32) -> [Pose; 2] {
    let x = 8.0 + side * (1.0 + gap) * 0.5;
    let root = turn(side * SWING * open, x, row(HINGE));
    // The end bends about the blade's back, so its glowing edge stays in one piece.
    let end = turn(-side * DROOP * open, x + side * 1.5, row(HINGE - SPLIT));
    [root, then(root, end)]
}

/// The edge's colour when it's open, by version, and by what the gear is doing.
fn glow(version: u8, gear: &Gear) -> u32 {
    if gear.hot {
        return 0xFFFF3A22;
    }
    if gear.turbo {
        return 0xFFFFFFFF;
    }
    let base = [0xFF4AF078, 0xFFFFB030, 0xFFFF78D6][usize::from(version.clamp(1, 3)) - 1];
    // Each overclock step runs the edge a little whiter.
    mix(base, 0xFFFFFFFF, f32::from(gear.step(version)) * 0.12)
}

fn mix(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let channel = |shift: u32| {
        let (x, y) = (((a >> shift) & 0xFF) as f32, ((b >> shift) & 0xFF) as f32);
        ((x + (y - x) * t).round() as u32) << shift
    };
    channel(24) | channel(16) | channel(8) | channel(0)
}

/// What the edge looks like shut away against the spine.
const EDGE_SHUT: [u32; 3] = [0xFF7C8080, 0xFF32353D, 0xFF6846BC];

pub struct Renderer;

fn number(config: &Tag, key: &str) -> f32 {
    match config.get(key) {
        Some(Tag::Float(bits)) => f32::from_bits(*bits),
        Some(Tag::Double(bits)) => f64::from_bits(*bits) as f32,
        Some(Tag::Int(v)) => *v as f32,
        Some(Tag::Byte(v)) => f32::from(*v),
        Some(Tag::Short(v)) => f32::from(*v),
        Some(Tag::Long(v)) => *v as f32,
        _ => 0.0,
    }
}

impl SpecialModelRenderer for Renderer {
    fn extract(&self, _host: &dyn ClientHost, stack: &ItemStack, config: &Tag) -> Result<Vec<SpecialModelPart>, String> {
        let version = (number(config, "version") as u8).clamp(1, 3);
        let open = number(config, "open").clamp(0.0, 1.0);
        Ok(parts(version, open, &gear::read(stack, version), gear::shut_down(stack, version)))
    }
}

fn parts(version: u8, open: f32, gear: &Gear, shut_down: bool) -> Vec<SpecialModelPart> {
    let model = |name: &str| format!("{MOD}:item/gear/switchblade_{version}_{name}");
    // Upright in its own space: leaning to the right as every tool in the game does.
    let lean = turn(-45.0, 8.0, 8.0);
    let mut out = Vec::new();
    let mut add = |name: &str, pose: Pose, tint: Option<u32>| {
        let mut part = SpecialModelPart::new(model(name)).with_transform(then(lean, pose));
        if let Some(tint) = tint {
            part.tints = vec![tint];
        }
        out.push(part);
    };
    add("hilt", SpecialModelPart::IDENTITY, None);
    add("hinges", SpecialModelPart::IDENTITY, None);
    let light = match () {
        _ if shut_down => 0xFF3A3A3A,
        _ if gear.hot => 0xFFFF3A22,
        _ if version >= 2 && gear.charge == 0 => 0xFF5A1E18,
        _ => [0xFF4AF078, 0xFF50E66E, 0xFF96ECFF][usize::from(version) - 1],
    };
    add("lights", SpecialModelPart::IDENTITY, Some(light));
    if gear.detached {
        // Its blades are off on their own.
        return out;
    }
    let lit = if shut_down { EDGE_SHUT[usize::from(version) - 1] } else { glow(version, gear) };
    let edge = mix(EDGE_SHUT[usize::from(version) - 1], lit, open * 1.6 - 0.1);
    let gap = if version == 3 { 1.0 } else { 0.0 };
    for (side, name) in [(1.0, "r"), (-1.0, "l")] {
        let [root, end] = blade(side, gap, open);
        add(&format!("root_{name}"), root, None);
        add(&format!("end_{name}"), end, None);
        add(&format!("root_glow_{name}"), root, Some(edge));
        add(&format!("end_glow_{name}"), end, Some(edge));
    }
    out
}

// --- how far it has folded -------------------------------------------------------------------------------

/// The last folds seen here, and when: the game's clock only moves twenty times a second, and the blades swing
/// between its ticks.
static SEEN: Mutex<Vec<(i64, bool, Instant)>> = Mutex::new(Vec::new());

/// Blades start fast, pass the end a little and settle.
fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    let back = 1.3;
    let u = t - 1.0;
    (1.0 + (back + 1.0) * u * u * u + back * u * u).clamp(0.0, 1.0)
}

/// `juicetersgrid:fold`: 0 closed, 1 open, and what's between while it folds.
pub fn property(host: &dyn ClientHost, event: &mut ItemModelRangePropertyEvent<'_>) {
    if event.property != PROPERTY {
        return;
    }
    let Some(version) = switchblade::version_in(event.stack) else {
        return;
    };
    let gear = gear::read(event.stack, version);
    let rest = if gear.open { 1.0 } else { 0.0 };
    let ticks = gear.fold_ticks() as f32;
    let since = host.clock().map_or(i64::MAX, |c| c.game_time.saturating_sub(gear.fold_at));
    // A fold from a moment ago on this computer's own clock; one from another world's clock, or long past, is done.
    if !(-5..=gear.fold_ticks() + 5).contains(&since) {
        event.value = rest;
        return;
    }
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let started = match seen.iter().find(|(at, open, _)| *at == gear.fold_at && *open == gear.open) {
        Some((_, _, started)) => *started,
        None => {
            let now = Instant::now();
            if seen.len() >= 8 {
                seen.remove(0);
            }
            seen.push((gear.fold_at, gear.open, now));
            now
        }
    };
    let t = ease(started.elapsed().as_secs_f32() * 20.0 / ticks);
    event.value = if gear.open { t } else { 1.0 - t };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apply(p: Pose, at: [f32; 2]) -> [f32; 2] {
        let (x, y) = (at[0] / 16.0, at[1] / 16.0);
        [(p[0] * x + p[1] * y + p[3]) * 16.0, (p[4] * x + p[5] * y + p[7]) * 16.0]
    }

    #[test]
    fn blades_swing_out_and_up_from_their_hinges() {
        // The lowest point of the right half: below the hinge when closed, out to the right when open.
        let end = [8.5, row(HINGE - 20.0)];
        let closed = apply(blade(1.0, 0.0, 0.0)[1], end);
        assert!((closed[0] - end[0]).abs() < 1e-4 && (closed[1] - end[1]).abs() < 1e-4);
        let open = apply(blade(1.0, 0.0, 1.0)[1], end);
        assert!(open[0] > 15.0, "{open:?}");
        assert!((open[1] - row(HINGE)).abs() < 4.0, "{open:?}");
        // The left half mirrors it.
        let left = apply(blade(-1.0, 0.0, 1.0)[1], [7.5, end[1]]);
        assert!((left[0] - (16.0 - open[0])).abs() < 1e-4 && (left[1] - open[1]).abs() < 1e-4);
        // The hinge stays where it is.
        let hinge = [8.5, row(HINGE)];
        let held = apply(blade(1.0, 0.0, 0.6)[0], hinge);
        assert!((held[0] - hinge[0]).abs() < 1e-4 && (held[1] - hinge[1]).abs() < 1e-4);
    }

    #[test]
    fn it_leans_as_the_games_tools_do() {
        let tip = apply(turn(-45.0, 8.0, 8.0), [8.0, 18.0]);
        assert!(tip[0] > 14.0 && tip[1] > 14.0, "{tip:?}");
    }

    #[test]
    fn folding_starts_shut_and_ends_open() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert!(ease(0.5) > 0.6);
        assert_eq!(mix(0xFF000000, 0xFFFFFFFF, 0.0), 0xFF000000);
        assert_eq!(mix(0xFF000000, 0xFFFFFFFF, 1.0), 0xFFFFFFFF);
    }

    #[test]
    fn detached_blades_leave_the_hilt() {
        let g = Gear { detached: true, ..Gear::fresh(3) };
        assert_eq!(parts(3, 1.0, &g, false).len(), 3);
        assert_eq!(parts(3, 1.0, &Gear::fresh(3), false).len(), 11);
    }
}
