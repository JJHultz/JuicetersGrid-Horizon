//! Small shared helpers: saved data, positions, facing, number formatting and the CRT's text.

use mod_api::client::hud_layout::PoseOp;
use mod_api::{Compound, GuiDraw, LevelRef, ServerHost, Tag, Text};

pub const MOD: &str = "juicetersgrid";

/// A block entity's saved compound, read and written by key. A [`Compound`]'s keys are Java strings this
/// crate can't name directly, so the compound is lent to a [`Tag`] for reads and back again afterwards.
pub struct Saved(Tag);

impl Saved {
    pub fn take(nbt: &mut Compound) -> Saved {
        Saved(Tag::Compound(std::mem::take(nbt)))
    }

    pub fn put_back(self, nbt: &mut Compound) {
        if let Tag::Compound(compound) = self.0 {
            *nbt = compound;
        }
    }

    pub fn int(&self, key: &str) -> i32 {
        match self.0.get(key) {
            Some(Tag::Int(value)) => *value,
            Some(Tag::Long(value)) => *value as i32,
            Some(Tag::Short(value)) => *value as i32,
            Some(Tag::Byte(value)) => *value as i32,
            _ => 0,
        }
    }

    pub fn long(&self, key: &str) -> i64 {
        match self.0.get(key) {
            Some(Tag::Long(value)) => *value,
            Some(Tag::Int(value)) => *value as i64,
            _ => 0,
        }
    }

    pub fn float(&self, key: &str) -> Option<f32> {
        match self.0.get(key) {
            Some(Tag::Float(bits)) => Some(f32::from_bits(*bits)),
            _ => None,
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.0.get(key).is_some()
    }

    pub fn set_int(&mut self, key: &str, value: i32) {
        self.put(key, Tag::Int(value));
    }

    pub fn set_long(&mut self, key: &str, value: i64) {
        self.put(key, Tag::Long(value));
    }

    pub fn set_float(&mut self, key: &str, value: f32) {
        self.put(key, Tag::Float(value.to_bits()));
    }

    pub fn double(&self, key: &str) -> f64 {
        match self.0.get(key) {
            Some(Tag::Double(bits)) => f64::from_bits(*bits),
            Some(Tag::Float(bits)) => f32::from_bits(*bits) as f64,
            _ => 0.0,
        }
    }

    pub fn set_double(&mut self, key: &str, value: f64) {
        self.put(key, Tag::Double(value.to_bits()));
    }

    pub fn string(&self, key: &str) -> Option<String> {
        match self.0.get(key) {
            Some(Tag::String(value)) => Some(value.to_string_lossy()),
            _ => None,
        }
    }

    /// Sets the string, or removes the key for None.
    pub fn set_string(&mut self, key: &str, value: Option<&str>) {
        match value {
            Some(value) => self.put(key, Tag::String(value.into())),
            None => {
                if let Tag::Compound(compound) = &mut self.0 {
                    compound.retain(|k, _| k.to_string_lossy() != key);
                }
            }
        }
    }

    fn put(&mut self, key: &str, value: Tag) {
        if let Tag::Compound(compound) = &mut self.0 {
            compound.insert(key.into(), value);
        }
    }
}

/// The level the server ticks now: the one a block entity's tick runs in.
pub fn level_now(host: &dyn ServerHost) -> Option<LevelRef> {
    host.level(host.dimension())
}

pub fn above(pos: [i32; 3]) -> [i32; 3] {
    [pos[0], pos[1] + 1, pos[2]]
}

pub fn below(pos: [i32; 3]) -> [i32; 3] {
    [pos[0], pos[1] - 1, pos[2]]
}

pub fn neighbours(pos: [i32; 3]) -> [[i32; 3]; 6] {
    let [x, y, z] = pos;
    [[x, y - 1, z], [x, y + 1, z], [x, y, z - 1], [x, y, z + 1], [x - 1, y, z], [x + 1, y, z]]
}

/// The horizontal way a block placed by a player looking along `yaw` faces: toward the player
/// (vanilla's `getHorizontalDirection().getOpposite()`).
pub fn facing_toward_placer(yaw: f32) -> &'static str {
    // Direction.fromYRot: 0 south, 1 west, 2 north, 3 east; the opposite faces the player.
    match ((yaw as f64 / 90.0 + 0.5).floor() as i64).rem_euclid(4) {
        0 => "north",
        1 => "east",
        2 => "south",
        _ => "west",
    }
}

/// A 32-bit value as two 16-bit menu data slots (vanilla sends data slots as shorts).
pub fn lo(value: i64) -> i32 {
    (value.clamp(0, i32::MAX as i64) as i32) & 0xFFFF
}

pub fn hi(value: i64) -> i32 {
    ((value.clamp(0, i32::MAX as i64) as i32) >> 16) & 0xFFFF
}

pub fn join(lo: i32, hi: i32) -> i64 {
    (((hi & 0xFFFF) as i64) << 16) | ((lo & 0xFFFF) as i64)
}

/// A data slot read on the client: empty until the server's first values arrive.
pub fn slot(data: &[i32], index: usize) -> i32 {
    data.get(index).copied().unwrap_or(0)
}

/// 950, 12.5k, 1.25M.
pub fn fe(v: i64) -> String {
    if v < 10_000 {
        v.to_string()
    } else if v < 1_000_000 {
        format!("{:.1}k", v as f64 / 1000.0)
    } else {
        format!("{:.2}M", v as f64 / 1_000_000.0)
    }
}

/// Tenths as "12.5".
pub fn fixed1(tenths: i64) -> String {
    let sign = if tenths < 0 { "-" } else { "" };
    let abs = tenths.abs();
    format!("{sign}{}.{}", abs / 10, abs % 10)
}

/// A data size from KB: 64 KB, 1.5 MB, 4 GB.
/// A tooltip line's colour from the usual `0xAARRGGBB`: tooltip hooks take red in the low byte (`0xAABBGGRR`).
pub const fn tooltip_color(argb: u32) -> u32 {
    (argb & 0xFF00_FF00) | ((argb >> 16) & 0xFF) | ((argb & 0xFF) << 16)
}

pub fn data_size(kb: i64) -> String {
    let (value, unit) = data_parts(kb);
    format!("{value} {unit}")
}

/// "1.5/4 MB" (`DataUnits.pair`): both sizes in the larger one's unit, or "64KB/1 GB" when the first is too
/// small to read in that unit.
pub fn data_pair(used_kb: i64, total_kb: i64) -> String {
    const MB: i64 = 1024;
    const GB: i64 = 1024 * 1024;
    let big = used_kb.max(total_kb);
    let unit = if big < MB { 1 } else if big < GB { MB } else { GB };
    if used_kb > 0 && used_kb * 20 < unit {
        return format!("{}/{}", data_size(used_kb).replace(' ', ""), data_size(total_kb));
    }
    let (scale, name) = match unit {
        1 => return format!("{used_kb}/{total_kb} KB"),
        MB => (MB as f64, "MB"),
        _ => (GB as f64, "GB"),
    };
    format!("{}/{} {name}", trim(used_kb as f64 / scale), trim(total_kb as f64 / scale))
}

fn data_parts(kb: i64) -> (String, &'static str) {
    if kb >= 1024 * 1024 {
        (trim(kb as f64 / (1024.0 * 1024.0)), "GB")
    } else if kb >= 1024 {
        (trim(kb as f64 / 1024.0), "MB")
    } else {
        (kb.to_string(), "KB")
    }
}

/// `DataUnits.trim`: whole numbers and 100+ without a decimal, the rest to one place.
fn trim(v: f64) -> String {
    if v >= 100.0 || v == v.floor() { format!("{}", v.round() as i64) } else { format!("{v:.1}") }
}

/// The CRT's green-phosphor palette and line height, as the NeoForge screens drew it.
pub mod crt {
    pub const GREEN: u32 = 0xFF38D860;
    pub const BRIGHT: u32 = 0xFFA6FFB8;
    pub const DIM: u32 = 0xFF1F7A38;
    pub const AMBER: u32 = 0xFFFFAE2E;
    pub const RED: u32 = 0xFFE8402A;
    pub const SCALE: f32 = 0.75;
    pub const LINE: f32 = 8.0;
    /// The beige panels' label colour.
    pub const LABEL: u32 = 0xFF3F3528;

    pub fn tone(tone: i32) -> u32 {
        match tone {
            1 => BRIGHT,
            2 => AMBER,
            3 => RED,
            4 => DIM,
            _ => GREEN,
        }
    }
}

/// One CRT line, drawn at three-quarter size with its top left at `at` (GUI pixels).
pub fn crt_line(draw: &mut dyn mod_api::DrawContext, text: &str, at: [f32; 2], color: u32) {
    let _ = draw.gui_paint(&[
        GuiDraw::Push(vec![PoseOp::Translate(at[0], at[1]), PoseOp::Scale(crt::SCALE, crt::SCALE)]),
        GuiDraw::Text { text: Text::literal(text.to_owned()), x: 0, y: 0, color, shadow: false },
        GuiDraw::Pop,
    ]);
}

/// Whether a point is in a box, both from the same corner.
pub fn inside(at: [f32; 2], [x, y, w, h]: [f32; 4]) -> bool {
    at[0] >= x && at[0] < x + w && at[1] >= y && at[1] < y + h
}

/// Where the `i`th tab sticks up from a screen's top edge, from the screen's corner.
pub fn tab_rect(i: usize) -> [f32; 4] {
    [8.0 + i as f32 * 24.0, -18.0, 22.0, 19.0]
}

/// A tab's face, on the screen whose corner is at `origin`; answers where its icon goes.
pub fn draw_tab(draw: &mut dyn mod_api::DrawContext, origin: [f32; 2], i: usize, on: bool) -> [f32; 2] {
    let [x, y, w, h] = tab_rect(i);
    let (x, y) = (origin[0] + x, origin[1] + y);
    draw.fill([x - 1.0, y - 1.0, w + 2.0, h], 0xFF000000);
    draw.fill([x, y, w, h + if on { 2.0 } else { -1.0 }], if on { 0xFFD8CBAB } else { 0xFFA6987A });
    [x + 3.0, y + 1.0]
}
