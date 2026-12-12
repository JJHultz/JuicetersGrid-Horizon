//! The Server Rack's screens (NeoForge `ServerRackScreen`, `ModuleScreen` and `RackPanelScreen`).
//!
//! A Horizon block menu has one layout, fixed when it opens, so the three NeoForge screens are three views
//! of one: the rack (its U column and CRT), a module's part slots, and a module's status panel. The client
//! picks the view (a module used in the world opens on it; clicking a module or Back changes it), and the
//! player's inventory stays below every view. A module's part slots are drawn from the menu's data and
//! clicked through menu buttons: the server swaps the part with the stack on the cursor.

use std::sync::Mutex;

use mod_api::{
    ClientHost, Host, ItemStack, MenuButtonEvent, Screen, ScreenClickEvent, ScreenDrawEvent, ScreenTooltipEvent,
    ServerHost, Tag, Text,
};

use crate::content::{self, PARTS};
use crate::grid::{self, UnitKind};
use crate::modules::{self, KINDS, MAX_SLOTS, RACK_U, Role, UPS_CAPACITY};
use crate::server_rack::{
    self as sr, Extras, HIGH, OFF, ROLES, Racked, int, keys, load_modules, modules_tag, put, read_picks, string,
    tr,
};
use crate::util::{self, crt, slot};

// --- menu data -----------------------------------------------------------------------------------------

/// The NeoForge `serverData` up to 19, then what the module views need. A Horizon menu has at most 256 data
/// slots, so some values share one: see [`power_at`], [`part_at`] and the row readers.
pub const D_KIND: usize = 20;
/// Each module's power share in percent, times 4, plus its priority.
pub const D_POWER: usize = 30;
/// Each U's UPS charge in hundreds of FE.
pub const D_UPS_FE: usize = 40;
pub const D_MANAGED: usize = 50;
pub const D_PORTS: usize = 51;
pub const D_LINKS: usize = 52;
pub const D_UNITS: usize = 53;
pub const D_UPS_PCT: usize = 54;
pub const D_UPS_FLOW: usize = 55;
pub const D_CPU: usize = 56;
pub const D_GPU: usize = 58;
pub const D_GPUS: usize = 60;
/// Which view to open on: `seq * 16 + code`, code 0 the rack, `base + 1` a module.
pub const D_VIEW: usize = 61;
pub const D_COOLING: usize = 62;
pub const D_FLAGS: usize = 63;
pub const D_KVM_ROWS: usize = 64;
pub const D_SWITCH_ROWS: usize = 65;
/// Every module's parts, bottom-up in slot order, two to an int (7 bits each): the part's index in [`PARTS`]
/// plus one, 0 empty.
pub const D_PARTS: usize = 66;
pub const MAX_PARTS: usize = 40;
/// The KVM Drawer's rows: `type * 4 + role + 1, a, b, c, compute, running, slots, gpu`.
pub const D_KVM: usize = D_PARTS + MAX_PARTS / 2;
pub const KVM_ROW: usize = 8;
/// The Switch's rows: `dx, dy, dz, cable distance, port` (0 unlinked).
pub const D_SWITCH: usize = D_KVM + KVM_ROW * MAX_ROWS;
pub const SWITCH_ROW: usize = 5;
pub const MAX_ROWS: usize = 12;
pub const DATA_LEN: usize = D_SWITCH + SWITCH_ROW * MAX_ROWS;

const F_SWITCH: i32 = 1;
const F_LINKED: i32 = 2;
const F_CLUSTER: i32 = 4;
const F_TERMINAL: i32 = 8;
const F_PICKS: i32 = 16;
const F_MANUAL: i32 = 32;

const ROW_CASE: i32 = 0;
const ROW_RACK: i32 = 1;
const ROW_CLUSTER: i32 = 2;

/// A part slot's code in the menu data (at most 127).
fn part_code(part: &Option<mod_api::Compound>) -> i32 {
    let Some(id) = part.as_ref().and_then(|c| string(c, "id")) else {
        return 0;
    };
    let path = id.strip_prefix("juicetersgrid:").unwrap_or("");
    PARTS.iter().position(|(name, _)| *name == path).map_or(127, |i| i as i32 + 1)
}

fn short(v: f32) -> i32 {
    v.round().clamp(-32767.0, 32767.0) as i32
}

pub fn fill_data(data: &mut Vec<i32>, x: &Extras<'_>) {
    data.clear();
    data.resize(DATA_LEN, 0);
    let r = x.run;
    let net = x.outcome.map(|o| o.net).unwrap_or_default();
    let switched = sr::has_switch(x.modules);
    data[0] = short(r.compute * 10.0);
    data[1] = r.demand.min(32767) as i32;
    data[2] = r.psu.min(32767);
    data[3] = short(x.temperature * 10.0);
    data[4] = short(r.throttle * 100.0);
    data[5] = short(r.power_fraction * 100.0);
    data[6] = x.outcome.is_some_and(|o| o.parent) as i32;
    data[7] = net.racks.max(1) as i32;
    data[8] = net.sources as i32;
    data[9] = util::lo(net.compute10);
    data[10] = util::hi(net.compute10);
    data[11] = r.running_cpus.min(63) * 64 + r.cpus.min(63);
    data[12] = util::lo(x.stored_kb);
    data[13] = util::hi(x.stored_kb);
    data[14] = util::lo(r.storage_kb);
    data[15] = util::hi(r.storage_kb);
    data[16] = x.job_permille;
    data[17] = net.jobs_running.min(32767) as i32;
    data[18] = net.job_slots.max(if x.outcome.is_some() { 0 } else { 1 }) as i32;
    data[19] = net.machines as i32;
    let mut ups_count = 0;
    let mut ups_total = 0i64;
    let mut terminal = false;
    for (i, m) in x.modules.iter().enumerate() {
        let pf = r.pf.get(i).copied().unwrap_or(0.0);
        data[D_KIND + m.base] = m.kind as i32 + 1;
        data[D_POWER + m.base] = short(pf * 100.0) * 4 + m.priority.clamp(0, 3);
        data[D_UPS_FE + m.base] = m.ups / 100;
        if m.kind().role == Role::Ups {
            ups_count += 1;
            ups_total += m.ups as i64;
        }
        terminal |= m.kind().role == Role::Kvm && pf >= 0.999;
    }
    data[D_MANAGED] = r.managed as i32;
    data[D_PORTS] = x.modules.iter().map(|m| m.kind().ports).sum();
    data[D_LINKS] = x.net.links.len() as i32;
    data[D_UNITS] = match &x.net.unit {
        Some(u) if u.kind == UnitKind::Cluster => -(u.racks.len() as i32),
        _ if switched => 1,
        _ => r.cases.len() as i32,
    };
    data[D_UPS_PCT] = if ups_count > 0 { (100 * ups_total / (UPS_CAPACITY as i64 * ups_count)) as i32 } else { -1 };
    data[D_UPS_FLOW] = (x.ups_in - r.ups_out).clamp(-32767, 32767) as i32;
    let cpu10 = (r.compute * 10.0).round() as i64;
    let gpu10 = (r.gpu * 10.0).round() as i64;
    data[D_CPU] = util::lo(cpu10);
    data[D_CPU + 1] = util::hi(cpu10);
    data[D_GPU] = util::lo(gpu10);
    data[D_GPU + 1] = util::hi(gpu10);
    data[D_GPUS] = r.running_gpus.min(63) * 64 + r.gpus.min(63);
    data[D_VIEW] = x.view;
    let mut at = 0;
    for m in x.modules {
        for p in &m.parts {
            if at < MAX_PARTS {
                data[D_PARTS + at / 2] |= part_code(p) << (7 * (at % 2));
            }
            at += 1;
        }
    }
    data[D_COOLING] = short(r.cooling * 10.0);
    let cluster = x.net.unit.as_ref().filter(|u| u.kind == UnitKind::Cluster);
    data[D_FLAGS] = if switched { F_SWITCH } else { 0 }
        | if x.link_as_one { F_LINKED } else { 0 }
        | if cluster.is_some() { F_CLUSTER } else { 0 }
        | if terminal { F_TERMINAL } else { 0 }
        | if x.modules.iter().any(|m| m.kind().picks_ports()) { F_PICKS } else { 0 }
        | if x.picks.is_empty() { 0 } else { F_MANUAL };

    // The KVM Drawer's rows (`RackPanelMenu.rowsNow`).
    let offset = |p: [i32; 3]| [p[0] - x.pos[0], p[1] - x.pos[1], p[2] - x.pos[2]].map(|d| d.clamp(-32767, 32767));
    let linked = |p: [i32; 3]| x.net.racks.iter().find(|l| l.pos == p).copied().unwrap_or_default();
    let mut rows: Vec<[i32; 9]> = Vec::new();
    if !switched {
        for c in &r.cases {
            let kind = x.modules.iter().find(|m| m.base == c.base).map_or(0, |m| m.kind as i32);
            rows.push([ROW_CASE, c.base as i32, kind, 0, short(c.compute + c.gpu), 0, c.jobs.max(1) as i32, c.role as i32, short(c.gpu)]);
        }
    } else if let Some(u) = cluster {
        rows.push([ROW_CLUSTER, u.racks.len() as i32, 0, 0, short(u.compute + u.gpu), 0, u.slots as i32, u.role as i32, short(u.gpu)]);
        for p in &u.racks {
            let l = linked(*p);
            let [dx, dy, dz] = offset(*p);
            rows.push([ROW_RACK, dx, dy, dz, short(l.compute), -1, -1, -1, short(l.gpu)]);
        }
    } else {
        let slots = x.net.unit.as_ref().map_or(r.jobs.max(1), |u| u.slots);
        rows.push([ROW_RACK, 0, 0, 0, short(r.compute + r.gpu), 0, slots as i32, x.unit_role, short(r.gpu)]);
        for p in &x.net.links {
            let l = linked(*p);
            let [dx, dy, dz] = offset(*p);
            rows.push([ROW_RACK, dx, dy, dz, short(l.compute), 0, l.slots as i32, l.role as i32, short(l.gpu)]);
        }
    }
    rows.truncate(MAX_ROWS);
    data[D_KVM_ROWS] = rows.len() as i32;
    for (i, [kind, a, b, c, compute, running, slots, role, gpu]) in rows.iter().copied().enumerate() {
        let packed = [kind * 4 + role.clamp(-1, 2) + 1, a, b, c, compute, running, slots, gpu];
        data[D_KVM + i * KVM_ROW..D_KVM + (i + 1) * KVM_ROW].copy_from_slice(&packed);
    }
    // The Switch's rows: every other switched rack, nearest first.
    let candidates: Vec<_> = x.net.candidates.iter().take(MAX_ROWS).collect();
    data[D_SWITCH_ROWS] = candidates.len() as i32;
    for (i, (p, distance)) in candidates.iter().enumerate() {
        let port = x.net.links.iter().position(|l| l == p);
        let [dx, dy, dz] = offset(*p);
        let row = [dx, dy, dz, (*distance).min(32767), port.map_or(0, |i| i as i32 + 1)];
        data[D_SWITCH + i * SWITCH_ROW..D_SWITCH + (i + 1) * SWITCH_ROW].copy_from_slice(&row);
    }
}

// --- reading the data on the client ------------------------------------------------------------------

fn kinds(data: &[i32]) -> [i32; RACK_U] {
    std::array::from_fn(|u| slot(data, D_KIND + u).clamp(0, KINDS.len() as i32))
}

fn kind_at(data: &[i32], base: usize) -> Option<&'static modules::ModuleKind> {
    let k = slot(data, D_KIND + base);
    (k > 0 && k as usize <= KINDS.len()).then(|| &KINDS[k as usize - 1])
}

/// How many part slots the modules below `base` have: where module `base`'s parts start.
fn part_offset(data: &[i32], base: usize) -> usize {
    let kinds = kinds(data);
    (0..base).filter(|b| kinds[*b] > 0).map(|b| KINDS[kinds[b] as usize - 1].slots.len()).sum::<usize>()
}

fn part_at(data: &[i32], base: usize, i: usize) -> Option<usize> {
    let at = part_offset(data, base) + i;
    if at >= MAX_PARTS {
        return None;
    }
    let code = (slot(data, D_PARTS + at / 2) >> (7 * (at % 2))) & 127;
    (code > 0 && code as usize <= PARTS.len()).then(|| code as usize - 1)
}

/// Module `base`'s power share in percent.
pub fn power_at(data: &[i32], base: usize) -> i32 {
    slot(data, D_POWER + base).max(0) / 4
}

/// Module `base`'s priority, 0 (off) to 3 (high).
pub fn priority_at(data: &[i32], base: usize) -> i32 {
    slot(data, D_POWER + base).max(0) % 4
}

/// KVM row `r`: `type, a, b, c, compute, running, slots, role, gpu`.
fn kvm_row(data: &[i32], r: usize) -> [i32; 9] {
    let at = D_KVM + r * KVM_ROW;
    let d = |i: usize| slot(data, at + i);
    let packed = d(0).max(0);
    [packed / 4, d(1), d(2), d(3), d(4), d(5), d(6), packed % 4 - 1, d(7)]
}

/// Switch row `r`: `dx, dy, dz, cable distance, port` (0 unlinked).
pub fn switch_row(data: &[i32], r: usize) -> [i32; SWITCH_ROW] {
    std::array::from_fn(|i| slot(data, D_SWITCH + r * SWITCH_ROW + i))
}

// --- the view ------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Rack,
    Module(usize),
}

struct ClientView {
    view: View,
    adopted: bool,
}

static VIEW: Mutex<ClientView> = Mutex::new(ClientView { view: View::Rack, adopted: false });

fn lock() -> std::sync::MutexGuard<'static, ClientView> {
    VIEW.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The view now: the one the server opened on, once its data arrives, then wherever the player went.
fn view(data: &[i32]) -> View {
    let mut v = lock();
    if !v.adopted {
        let request = slot(data, D_VIEW);
        if request != 0 {
            v.adopted = true;
            let code = (request & 15) as usize;
            v.view = if code > 0 { View::Module(code - 1) } else { View::Rack };
        }
    }
    if let View::Module(base) = v.view
        && !kind_at(data, base).is_some_and(|k| k.opens())
    {
        v.view = View::Rack;
    }
    v.view
}

fn go(view: View) {
    lock().view = view;
}

// --- layout ------------------------------------------------------------------------------------------

pub const GUI_W: f32 = 230.0;
const TOP_H: f32 = 136.0;
const INV_X: f32 = 34.0;
const INV_Y: f32 = 150.0;
const GUI_H: f32 = INV_Y + 83.0;

pub fn screen() -> Screen {
    // A new screen opens on the view its data names.
    *lock() = ClientView { view: View::Rack, adopted: false };
    Screen {
        width: GUI_W,
        height: GUI_H,
        slots: vec![None],
        inventory_y: INV_Y,
        inventory_x: INV_X,
        own_labels: true,
        own_background: false,
        ..Default::default()
    }
}

// The rack view (`ServerRackScreen`).
const COL_X: f32 = 8.0;
const COL_Y: f32 = 17.0;
const PITCH: f32 = 11.0;
const FACE_W: f32 = 80.0;
const CRT_X: f32 = 96.0;
const CRT_Y: f32 = 17.0;
const CRT_W: f32 = 126.0;
const CRT_H: f32 = 100.0;
const PARENT: [f32; 4] = [126.0, 120.0, 42.0, 12.0];
const RESEARCH: [f32; 4] = [170.0, 120.0, 52.0, 12.0];
const TAG_X: f32 = COL_X + FACE_W - 17.0 - 2.0;
// The module view (`ModuleScreen`), centred over the inventory.
const MX: f32 = 27.0;
const M_CRT: [f32; 4] = [MX + 86.0, 17.0, 82.0, 54.0];
const M_BACK: [f32; 4] = [MX + 85.0, 74.0, 30.0, 12.0];
const M_PRIORITY: [f32; 4] = [MX + 117.0, 74.0, 52.0, 12.0];
// The panel view (`RackPanelScreen`).
const P_BACK: [f32; 4] = [8.0, 115.0, 80.0, 14.0];
const ROW_Y: f32 = 30.0;

const PRIORITY_TAGS: [&str; 4] = ["OFF", "LOW", "NOR", "HI"];
const PRIORITY_NAMES: [&str; 4] = ["OFF", "LOW", "NORMAL", "HIGH"];
const PRIORITY_COLORS: [u32; 4] = [crt::RED, crt::AMBER, crt::GREEN, crt::BRIGHT];
const ROLE_TAGS: [&str; 3] = ["ANY", "RES", "MCH"];
const ROLE_COLORS: [u32; 3] = [crt::GREEN, crt::BRIGHT, crt::AMBER];

// Buttons the screens send.
pub const B_PARENT: i32 = 0;
pub const B_NOOP: i32 = 9;
pub const B_RESEARCH: i32 = 10;
pub const B_PRIORITY: i32 = 20;
pub const B_ROW: i32 = 100;
pub const B_LINK: i32 = 300;
pub const B_AUTO: i32 = 320;
pub const B_SLOT: i32 = 1000;
pub const B_SLOT_OUT: i32 = 2000;

fn row_top(u: usize) -> f32 {
    COL_Y + (RACK_U - 1 - u) as f32 * PITCH
}

fn inside(at: [f32; 2], rect: [f32; 4]) -> bool {
    at[0] >= rect[0] && at[0] < rect[0] + rect[2] && at[1] >= rect[1] && at[1] < rect[1] + rect[3]
}

/// The U under `at` in the rack view's column.
fn u_at(at: [f32; 2]) -> Option<usize> {
    let x = at[0] - COL_X;
    let y = at[1] - COL_Y;
    (x >= 0.0 && x < FACE_W && y >= 0.0 && y < PITCH * RACK_U as f32).then(|| RACK_U - 1 - (y / PITCH) as usize)
}

fn module_rect(base: usize, height: usize) -> [f32; 4] {
    [COL_X, row_top(base + height - 1), FACE_W, height as f32 * PITCH - 1.0]
}

fn tag_rect(base: usize, height: usize) -> [f32; 4] {
    [TAG_X, row_top(base + height - 1) + 1.0, 17.0, 8.0]
}

/// Part slot `i`'s top left in the module view.
fn slot_at(i: usize) -> [f32; 2] {
    let [x, y] = modules::slot_xy(i);
    [MX + x, y]
}

fn slot_under(at: [f32; 2], count: usize) -> Option<usize> {
    (0..count).find(|i| {
        let [x, y] = slot_at(*i);
        inside(at, [x - 1.0, y - 1.0, 18.0, 18.0])
    })
}

fn outline(draw: &mut dyn mod_api::DrawContext, [x, y, w, h]: [f32; 4], color: u32) {
    draw.fill([x, y, w, 1.0], color);
    draw.fill([x, y + h - 1.0, w, 1.0], color);
    draw.fill([x, y, 1.0, h], color);
    draw.fill([x + w - 1.0, y, 1.0, h], color);
}

fn short_name(host: &dyn ClientHost, k: &modules::ModuleKind) -> String {
    host.translate(&format!("juicetersgrid.module.{}.short", k.id)).unwrap_or_else(|| k.id.to_uppercase())
}

fn item_name(host: &dyn ClientHost, path: &str) -> String {
    tr(host, &format!("item.juicetersgrid.{path}"), &[])
}

/// `count`: 950, 1.2k, 12k, 3.4M.
fn count(n: i64) -> String {
    if n.abs() < 1000 {
        return n.to_string();
    }
    let mut v = n as f64;
    let mut unit = 0;
    while v.abs() >= 1000.0 && unit < 4 {
        v /= 1000.0;
        unit += 1;
    }
    let suffix = ["", "k", "M", "G", "T"][unit];
    if v.abs() < 10.0 { format!("{v:.1}{suffix}") } else { format!("{}{suffix}", v as i64) }
}

fn signed(n: i32) -> String {
    if n > 0 { format!("+{n}") } else { n.to_string() }
}

/// The widest prefix of `s` that fits `px` GUI pixels at CRT scale.
fn fit(draw: &dyn mod_api::DrawContext, s: &str, px: f32) -> String {
    let mut out = s.to_owned();
    while !out.is_empty() && draw.text_width(&out) * crt::SCALE > px {
        out.pop();
    }
    out
}

fn draw_button(draw: &mut dyn mod_api::DrawContext, o: [f32; 2], rect: [f32; 4], label: &str, active: bool, mouse: [f32; 2]) {
    let hovered = active && inside(mouse, rect);
    let _ = draw.widget_button([o[0] + rect[0], o[1] + rect[1], rect[2], rect[3]], &Text::literal(label.to_owned()), active, hovered);
}

// --- drawing -----------------------------------------------------------------------------------------

pub fn draw(host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
    let data = event.data;
    let o = event.origin;
    let mouse = {
        let c = host.cursor();
        [c[0] - o[0], c[1] - o[1]]
    };
    let draw = &mut *event.draw;
    match view(data) {
        View::Rack => draw_rack(host, draw, data, o, mouse),
        View::Module(base) => match kind_at(data, base) {
            Some(k) if !k.slots.is_empty() => draw_module(host, draw, data, o, mouse, base, k),
            Some(k) => draw_panel(host, draw, data, o, mouse, base, k),
            None => {}
        },
    }
    draw.text(&tr(host, "container.inventory", &[]), [o[0] + INV_X, o[1] + INV_Y - 11.0], crt::LABEL, false);
}

fn draw_rack(host: &dyn ClientHost, draw: &mut dyn mod_api::DrawContext, data: &[i32], o: [f32; 2], mouse: [f32; 2]) {
    let [ox, oy] = o;
    draw.sprite("juicetersgrid:gui/server_rack", [0.0, 0.0, GUI_W, TOP_H], [ox, oy, GUI_W, TOP_H], None);
    draw.text(&tr(host, "block.juicetersgrid.server_rack", &[]), [ox + 8.0, oy + 5.0], crt::LABEL, false);
    let kinds = kinds(data);
    let managed = slot(data, D_MANAGED) == 1;
    let (mut modules, mut cases) = (0, 0);
    for u in 0..RACK_U {
        if kinds[u] == 0 && sr::base_of(&kinds, u).is_none() {
            util::crt_line(draw, &format!("U{}", u + 1), [ox + COL_X + 3.0, oy + row_top(u) + 3.0], crt::DIM);
        }
        let Some(k) = kind_at(data, u) else {
            continue;
        };
        modules += 1;
        if k.is_case() {
            cases += 1;
        }
        let [x, y, w, h] = module_rect(u, k.height);
        let lit = power_at(data, u) > 0;
        draw.sprite(
            "juicetersgrid:gui/rack_modules",
            [if lit { 84.0 } else { 0.0 }, k.face_y(), w, h],
            [ox + x, oy + y, w, h],
            None,
        );
        util::crt_line(draw, &short_name(host, k), [ox + x + 4.0, oy + y + 2.0], if lit { crt::BRIGHT } else { crt::DIM });
        if managed && k.is_case() {
            let p = priority_at(data, u) as usize;
            let [tx, ty, tw, th] = tag_rect(u, k.height);
            draw.fill([ox + tx, oy + ty, tw, th], 0xFF0B140C);
            outline(draw, [ox + tx, oy + ty, tw, th], PRIORITY_COLORS[p] & 0x80FFFFFF);
            util::crt_line(draw, PRIORITY_TAGS[p], [ox + tx + 2.0, oy + ty + 1.0], PRIORITY_COLORS[p]);
        }
        if k.opens() && inside(mouse, [x, y, w, h]) {
            outline(draw, [ox + x - 1.0, oy + y - 1.0, w + 2.0, h + 2.0], 0xFFA6FFB8);
        }
    }

    // The CRT.
    let demand = slot(data, 1);
    let psu = slot(data, 2);
    let temp = slot(data, 3) as i64;
    let throttle = slot(data, 4);
    let power = slot(data, 5);
    let parent = slot(data, 6) == 1;
    let running = slot(data, 11) / 64;
    let cpus = slot(data, 11) % 64;
    let cpu10 = util::join(slot(data, D_CPU), slot(data, D_CPU + 1));
    let gpu10 = util::join(slot(data, D_GPU), slot(data, D_GPU + 1));
    let (state, color) = if modules == 0 {
        ("EMPTY RACK".to_owned(), crt::AMBER)
    } else if psu <= 0 {
        ("NO RACK PSU".to_owned(), crt::AMBER)
    } else if cases == 0 {
        ("NO CASES".to_owned(), crt::AMBER)
    } else if cpus == 0 {
        ("NO CPU".to_owned(), crt::AMBER)
    } else if running < cpus {
        (if running == 0 { "NO RAM".to_owned() } else { format!("RAM {running}/{cpus} CPU") }, crt::AMBER)
    } else if power == 0 {
        ("NO POWER".to_owned(), crt::RED)
    } else if power < 100 && demand > 0 && demand >= psu {
        (format!("PSU LIMIT {power}%"), crt::AMBER)
    } else if power < 100 && demand > 0 {
        (format!("LOW POWER {power}%"), crt::AMBER)
    } else if throttle < 100 {
        (format!("THROTTLED {throttle}%"), crt::AMBER)
    } else {
        ("RUNNING".to_owned(), crt::BRIGHT)
    };
    let x = ox + CRT_X + 3.0;
    let mut y = oy + CRT_Y + 3.0;
    let mut line = |draw: &mut dyn mod_api::DrawContext, text: String, color: u32, step: f32| {
        util::crt_line(draw, &text, [x, y], color);
        y += step;
    };
    line(draw, format!("> {state}"), color, 9.0);
    line(draw, format!("MODULES {modules}  CASES {cases}  CPU {running}/{cpus}"), crt::GREEN, 8.0);
    let compute = if gpu10 > 0 {
        format!("COMPUTE {} +{} GPU", (cpu10 as f64 / 10.0).round() as i64, (gpu10 as f64 / 10.0).round() as i64)
    } else {
        format!("COMPUTE {} cyc/t", util::fixed1(cpu10))
    };
    line(draw, compute, crt::GREEN, 8.0);
    let short = power < 100 && demand > 0;
    line(draw, format!("POWER   {demand}/{psu} FE/t {power}%"), if short { crt::AMBER } else { crt::GREEN }, 8.0);
    line(draw, format!("TEMP    {} C", util::fixed1(temp)), if temp > 700 { crt::AMBER } else { crt::GREEN }, 8.0);
    let used = util::join(slot(data, 12), slot(data, 13));
    let capacity = util::join(slot(data, 14), slot(data, 15));
    line(draw, format!("STORAGE {}", util::data_pair(used, capacity)), crt::GREEN, 8.0);
    let jobs = slot(data, 17);
    let job_slots = slot(data, 18);
    line(draw, format!("JOBS    {jobs}/{job_slots}"), if jobs >= job_slots && job_slots > 0 { crt::AMBER } else { crt::GREEN }, 8.0);
    let units = slot(data, D_UNITS);
    let ports = slot(data, D_PORTS);
    if units < 0 {
        line(draw, format!("CLUSTER {} RACKS: 1 UNIT", -units), crt::BRIGHT, 8.0);
    } else if ports > 0 {
        line(draw, format!("SWITCH  {}/{ports} PORTS, 1 UNIT", slot(data, D_LINKS)), crt::GREEN, 8.0);
    } else {
        line(draw, format!("UNITS   {units}{}", if units > 1 { " (1 PER CASE)" } else { "" }), crt::GREEN, 8.0);
    }
    let ups = slot(data, D_UPS_PCT);
    if ups >= 0 {
        let flow = slot(data, D_UPS_FLOW);
        let tail = if flow < 0 {
            format!(" COVERING {}", -flow)
        } else if flow > 0 {
            " CHARGING".to_owned()
        } else {
            String::new()
        };
        line(draw, format!("UPS     {ups}%{tail}"), if flow < 0 { crt::AMBER } else { crt::GREEN }, 8.0);
    }
    if managed {
        line(draw, "MANAGED PSU: PRIORITIES ON".to_owned(), crt::DIM, 8.0);
    }
    y += 1.0;
    let net = util::join(slot(data, 9), slot(data, 10));
    util::crt_line(
        draw,
        &format!("NET {}R {}P {}M  {} cyc/t", slot(data, 7), slot(data, 8), slot(data, 19), util::fixed1(net)),
        [x, y],
        crt::DIM,
    );
    if parent {
        util::crt_line(draw, "* PARENT RACK", [x, oy + CRT_Y + CRT_H - 8.0], crt::BRIGHT);
    } else {
        draw_button(draw, o, PARENT, &tr(host, "juicetersgrid.rack.parent_button", &[]), true, mouse);
    }
    draw_button(draw, o, RESEARCH, &tr(host, "juicetersgrid.research.button", &[]), true, mouse);
}

fn draw_module(
    host: &dyn ClientHost,
    draw: &mut dyn mod_api::DrawContext,
    data: &[i32],
    o: [f32; 2],
    mouse: [f32; 2],
    base: usize,
    k: &'static modules::ModuleKind,
) {
    let [ox, oy] = o;
    let rows = k.rows();
    let area = (rows as f32 * 18.0).max(54.0) + 1.0;
    // The module's own panel (`module_<id>.png`, 176 wide, its inventory left out): its top down to a blank row
    // below the slots, that row stretched past the buttons, then the texture's bottom border.
    let texture = format!("juicetersgrid:gui/module_{}", k.id);
    let blank = 17.0 + area + 2.0;
    let height = 17.0 + (area - 1.0) + 14.0 + 83.0;
    let bottom = (blank + 1.0).max(M_BACK[1] + M_BACK[3] + 3.0);
    draw.sprite(&texture, [0.0, 0.0, 176.0, blank], [ox + MX, oy, 176.0, blank], None);
    draw.sprite(&texture, [0.0, blank, 176.0, 1.0], [ox + MX, oy + blank, 176.0, bottom - blank], None);
    draw.sprite(&texture, [0.0, height - 4.0, 176.0, 4.0], [ox + MX, oy + bottom, 176.0, 4.0], None);
    draw.text(&item_name(host, k.id), [ox + MX + 8.0, oy + 5.0], crt::LABEL, false);
    let keys = keys();
    let mut stats = Vec::new();
    for i in 0..k.slots.len() {
        let part = part_at(data, base, i);
        stats.push(part.map(|p| PARTS[p].1));
        let [x, y] = slot_at(i);
        if let (Some(p), Some(keys)) = (part, keys)
            && let Some(key) = keys.parts.get(p)
        {
            draw.item(*key, [ox + x, oy + y], 16.0);
        }
        if inside(mouse, [x - 1.0, y - 1.0, 18.0, 18.0]) {
            draw.fill([ox + x, oy + y, 16.0, 16.0], 0x80FFFFFF);
        }
    }

    // The CRT, from the parts (full load, no throttle), with the rack's power share and priority.
    let spec = sr::group_spec(k, &stats);
    let power = power_at(data, base);
    let managed = slot(data, D_MANAGED) == 1;
    let priority = priority_at(data, base);
    let x = ox + M_CRT[0] + 3.0;
    let mut y = oy + M_CRT[1] + 3.0;
    let mut line = |draw: &mut dyn mod_api::DrawContext, text: String, color: u32| {
        util::crt_line(draw, &text, [x, y], color);
        y += if text.starts_with('>') { 9.0 } else { 8.0 };
    };
    match k.role {
        Role::Psu => {
            let ok = spec.psu_fe_t > 0;
            line(draw, if ok { "> SUPPLY OK".to_owned() } else { "> NO PSU".to_owned() }, if ok { crt::BRIGHT } else { crt::AMBER });
            let n = stats.iter().flatten().count();
            line(draw, format!("PSUs {n}/{}", k.slots.len()), crt::GREEN);
            line(draw, format!("CAP {} FE/t", spec.psu_fe_t), crt::GREEN);
            line(draw, if k.managed() { "PRIORITIES ON" } else { "SHARED EVENLY" }.to_owned(), crt::DIM);
        }
        Role::Storage | Role::Tape => {
            let tape = k.role == Role::Tape;
            let n = stats.iter().flatten().count();
            let (state, color) = if n == 0 {
                (if tape { "> NO TAPES" } else { "> NO DRIVES" }, crt::AMBER)
            } else if tape && power <= 0 {
                ("> NO POWER: OFFLINE", crt::RED)
            } else {
                (if tape { "> ONLINE" } else { "> SPUN UP" }, crt::BRIGHT)
            };
            line(draw, state.to_owned(), color);
            line(draw, format!("{} {n}/{}", if tape { "TAPES" } else { "BAYS" }, k.slots.len()), crt::GREEN);
            line(draw, format!("USED {}", util::data_pair(0, spec.storage_kb)), crt::GREEN);
            line(draw, "TYPES 0".to_owned(), crt::GREEN);
            if tape {
                line(draw, "STREAM 8 ITEMS/t".to_owned(), crt::DIM);
            } else {
                line(draw, format!("DRAW {} FE/t", (spec.cpu_draw + spec.other_draw).ceil() as i64), crt::GREEN);
            }
        }
        Role::Router => {
            line(draw, "> ARRIVES LATER".to_owned(), crt::AMBER);
            line(draw, "WIRELESS COMES".to_owned(), crt::DIM);
            line(draw, "WITH HANDHELDS".to_owned(), crt::DIM);
        }
        _ => {
            let (state, color) = if spec.cpus == 0 {
                ("> NO CPU".to_owned(), crt::AMBER)
            } else if spec.running_cpus == 0 {
                ("> NO RAM".to_owned(), crt::AMBER)
            } else if managed && priority == OFF {
                ("> OFF".to_owned(), crt::RED)
            } else if power <= 0 {
                ("> NO POWER".to_owned(), crt::RED)
            } else if power < 100 {
                (format!("> LOW POWER {power}%"), crt::AMBER)
            } else {
                ("> RUNNING".to_owned(), crt::BRIGHT)
            };
            line(draw, state, color);
            let short = spec.running_cpus < spec.cpus;
            line(draw, format!("CPU {}/{}  JOBS +{}", spec.running_cpus, spec.cpus, spec.jobs), if short { crt::AMBER } else { crt::GREEN });
            let gpus_short = spec.running_gpus < spec.gpus;
            let cyc = if spec.gpus > 0 {
                format!("CYC {} GPU {}", spec.compute as i64, spec.gpu_compute as i64)
            } else {
                format!("CYC {}/t", spec.compute as i64)
            };
            line(draw, cyc, if gpus_short { crt::AMBER } else { crt::GREEN });
            line(draw, format!("DRAW {} FE/t", (spec.cpu_draw + spec.other_draw).ceil() as i64), crt::GREEN);
            line(draw, format!("DISK {}", util::data_size(spec.storage_kb)), crt::GREEN);
            if managed {
                util::crt_line(
                    draw,
                    &format!("PRI {}", PRIORITY_NAMES[priority as usize]),
                    [x, oy + M_CRT[1] + M_CRT[3] - 8.0],
                    PRIORITY_COLORS[priority as usize],
                );
            }
        }
    }
    draw_button(draw, o, M_BACK, &tr(host, "juicetersgrid.module.back", &[]), true, mouse);
    if managed && k.is_case() {
        draw_button(draw, o, M_PRIORITY, &tr(host, &format!("juicetersgrid.priority.{priority}"), &[]), true, mouse);
    }
}

fn panel_buttons(k: &modules::ModuleKind) -> (f32, [f32; 4], [f32; 4]) {
    let y = 17.0 + k.height as f32 * 11.0 + 4.0;
    (y, [8.0, y, 80.0, 14.0], [8.0, y + 17.0, 80.0, 14.0])
}

fn draw_panel(
    host: &dyn ClientHost,
    draw: &mut dyn mod_api::DrawContext,
    data: &[i32],
    o: [f32; 2],
    mouse: [f32; 2],
    base: usize,
    k: &'static modules::ModuleKind,
) {
    let [ox, oy] = o;
    draw.sprite("juicetersgrid:gui/rack_panel", [0.0, 0.0, GUI_W, TOP_H], [ox, oy, GUI_W, TOP_H], None);
    draw.text(&item_name(host, k.id), [ox + 8.0, oy + 5.0], crt::LABEL, false);
    // The module's faceplate, in its rails.
    let power = power_at(data, base);
    let (fx, fy, fh) = (ox + 8.0, oy + 17.0, k.height as f32 * 11.0 - 1.0);
    draw.fill([fx - 4.0, fy - 2.0, 88.0, fh + 4.0], 0xFF1D2024);
    draw.fill([fx - 3.0, fy - 2.0, 2.0, fh + 4.0], 0xFFAAB1B8);
    draw.fill([fx + 81.0, fy - 2.0, 2.0, fh + 4.0], 0xFF737A82);
    draw.sprite("juicetersgrid:gui/rack_modules", [if power > 0 { 84.0 } else { 0.0 }, k.face_y(), 80.0, fh], [fx, fy, 80.0, fh], None);
    util::crt_line(draw, &short_name(host, k), [fx + 4.0, fy + 2.0], if power > 0 { crt::BRIGHT } else { crt::DIM });
    draw_button(draw, o, P_BACK, &tr(host, "juicetersgrid.module.back", &[]), true, mouse);

    let flags = slot(data, D_FLAGS);
    let (_, first, second) = panel_buttons(k);
    let x = ox + 99.0;
    let mut y = oy + 20.0;
    let right = ox + CRT_X + CRT_W;
    match k.role {
        Role::Kvm => {
            draw_button(draw, o, first, &tr(host, "juicetersgrid.panel.terminal", &[]), false, mouse);
            let link = if flags & F_LINKED != 0 { "juicetersgrid.panel.link_one" } else { "juicetersgrid.panel.link_separate" };
            draw_button(draw, o, second, &tr(host, link, &[]), flags & F_SWITCH != 0, mouse);
            let n = slot(data, D_KVM_ROWS).clamp(0, MAX_ROWS as i32) as usize;
            let head = if flags & F_CLUSTER != 0 {
                "ONE UNIT: CLUSTER".to_owned()
            } else if flags & F_SWITCH != 0 {
                (if flags & F_LINKED != 0 { "LINKED: ONE UNIT" } else { "SWITCHED RACKS" }).to_owned()
            } else {
                format!("{n} CASE UNITS")
            };
            util::crt_line(draw, &format!("> {head}"), [x, y], if flags & F_TERMINAL != 0 { crt::BRIGHT } else { crt::AMBER });
            if n == 0 {
                util::crt_line(draw, "NO CASES RUNNING", [x, oy + ROW_Y], crt::DIM);
            }
            for r in 0..n {
                let [kind, a, b, c, compute, running, slots, role, _gpu] = kvm_row(data, r);
                let ry = oy + ROW_Y + r as f32 * 8.0;
                let x0 = right - 3.0 - 22.0;
                let jobs_right = x0 - 2.0;
                let compute_right = jobs_right - draw.text_width("12/12") * crt::SCALE - 2.0;
                let name = match kind {
                    ROW_CASE => {
                        let short = KINDS.get(b as usize).map(|k| short_name(host, k)).unwrap_or_default();
                        format!("U{} {short}", a + 1)
                    }
                    ROW_CLUSTER => format!("CLUSTER x{a}"),
                    _ if a == 0 && b == 0 && c == 0 => "THIS RACK".to_owned(),
                    _ => format!("RACK {} {} {}", signed(a), signed(b), signed(c)),
                };
                let color = if kind == ROW_CLUSTER {
                    crt::BRIGHT
                } else if role < 0 {
                    crt::DIM
                } else {
                    crt::GREEN
                };
                let comp = format!("{}c", count(compute as i64));
                let comp_w = draw.text_width(&comp) * crt::SCALE;
                let name = fit(draw, &name, compute_right - comp_w - 3.0 - x);
                util::crt_line(draw, &name, [x, ry], color);
                util::crt_line(draw, &comp, [compute_right - comp_w, ry], if compute == 0 { crt::DIM } else { color });
                if slots > 0 {
                    let jobs = format!("{}/{slots}", running.max(0));
                    let w = draw.text_width(&jobs) * crt::SCALE;
                    util::crt_line(draw, &jobs, [jobs_right - w, ry], color);
                }
                if role >= 0 {
                    let role = (role as usize).min(2);
                    let hovered = inside([mouse[0] + ox, mouse[1] + oy], [x0, ry - 1.0, 22.0, 8.0]);
                    draw.fill([x0, ry - 1.0, 22.0, 8.0], 0xFF0B140C);
                    outline(draw, [x0, ry - 1.0, 22.0, 8.0], ROLE_COLORS[role] & if hovered { 0xFFFFFFFF } else { 0x80FFFFFF });
                    util::crt_line(draw, ROLE_TAGS[role], [x0 + 3.0, ry], ROLE_COLORS[role]);
                }
            }
        }
        Role::Switch => {
            let managed = k.picks_ports();
            if managed {
                draw_button(draw, o, first, &tr(host, "juicetersgrid.panel.auto", &[]), true, mouse);
                draw_button(draw, o, second, &tr(host, "juicetersgrid.panel.floor_plan", &[]), false, mouse);
            }
            let ports = slot(data, D_PORTS);
            let linked = slot(data, D_LINKS);
            let mode = if managed {
                if flags & F_MANUAL != 0 { " PICKED" } else { " AUTO" }
            } else {
                " NEAREST"
            };
            util::crt_line(draw, &format!("> {linked}/{ports} PORTS{mode}"), [x, y], if linked > 0 { crt::BRIGHT } else { crt::AMBER });
            let n = slot(data, D_SWITCH_ROWS).clamp(0, MAX_ROWS as i32) as usize;
            if n == 0 {
                util::crt_line(draw, "NO OTHER SWITCHED RACKS", [x, oy + ROW_Y], crt::DIM);
            }
            for r in 0..n {
                let [dx, dy, dz, distance, port] = switch_row(data, r);
                let is_linked = (port > 0) as i32;
                let ry = oy + ROW_Y + r as f32 * 8.0;
                if managed && inside([mouse[0] + ox, mouse[1] + oy], [x - 2.0, ry - 1.0, right - 2.0 - (x - 2.0), 8.0]) {
                    draw.fill([x - 2.0, ry - 1.0, right - 2.0 - (x - 2.0), 8.0], 0x3038D860);
                }
                let color = if is_linked == 1 { crt::GREEN } else { crt::DIM };
                let mut name = format!("RACK {} {} {}", signed(dx), signed(dy), signed(dz));
                name.truncate(15);
                util::crt_line(draw, &name, [x, ry], color);
                util::crt_line(draw, &format!("{distance}m"), [x + 70.0, ry], color);
                if port > 0 {
                    util::crt_line(draw, &format!("P{port}"), [x + 98.0, ry], crt::BRIGHT);
                } else {
                    util::crt_line(draw, "--", [x + 98.0, ry], crt::DIM);
                }
            }
        }
        Role::Ups => {
            let fe = slot(data, D_UPS_FE + base) * 100;
            let pct = 100 * fe / UPS_CAPACITY;
            let flow = slot(data, D_UPS_FLOW);
            let state = if flow < 0 {
                "ON BATTERY"
            } else if flow > 0 {
                "CHARGING"
            } else if pct >= 100 {
                "FULL"
            } else {
                "STANDBY"
            };
            util::crt_line(draw, &format!("> {state}"), [x, y], if flow < 0 { crt::AMBER } else { crt::BRIGHT });
            y += 10.0;
            util::crt_line(draw, &format!("CHARGE {fe}/{UPS_CAPACITY} FE"), [x, y], crt::GREEN);
            y += 9.0;
            draw.fill([x, y, 118.0, 6.0], 0xFF0B140C);
            outline(draw, [x, y, 118.0, 6.0], 0xFF1F7A38);
            let w = 116.0 * pct.min(100) as f32 / 100.0;
            draw.fill([x + 1.0, y + 1.0, w, 4.0], if flow < 0 { crt::AMBER } else { crt::GREEN });
            y += 9.0;
            let what = if flow < 0 {
                format!("COVERING {} FE/t", -flow)
            } else if flow > 0 {
                format!("IN {flow} FE/t")
            } else {
                "IDLE".to_owned()
            };
            util::crt_line(draw, &what, [x, y], crt::GREEN);
            y += 8.0;
            for text in ["UP TO 400 FE/t OUT", "CHARGES 100 FE/t FROM", "SPARE GENERATION"] {
                util::crt_line(draw, text, [x, y], crt::DIM);
                y += 8.0;
            }
        }
        Role::Chiller => {
            let on = power > 0;
            util::crt_line(draw, if on { "> CHILLING" } else { "> NO POWER" }, [x, y], if on { crt::BRIGHT } else { crt::RED });
            y += 10.0;
            let temp = slot(data, 3) as i64;
            let lines = [
                (format!("ADDS {} COOLING", util::fixed1((30.0 * 10.0 * power as f32 / 100.0).round() as i64)), crt::GREEN),
                (format!("RACK {} COOLING", util::fixed1(slot(data, D_COOLING) as i64)), crt::GREEN),
                (format!("TEMP {} C", util::fixed1(temp)), if temp > 700 { crt::AMBER } else { crt::GREEN }),
                (format!("DRAW {} FE/t", (40.0 * power as f32 / 100.0).round() as i64), crt::GREEN),
            ];
            for (text, color) in lines {
                util::crt_line(draw, &text, [x, y], color);
                y += 8.0;
            }
        }
        _ => {
            util::crt_line(draw, "> ARRIVES LATER", [x, y], crt::AMBER);
            y += 10.0;
            for text in ["THIS PANEL WORKS IN A", "LATER MILESTONE OF THE", "HORIZON PORT"] {
                util::crt_line(draw, text, [x, y], crt::DIM);
                y += 8.0;
            }
        }
    }
}

// --- clicks ------------------------------------------------------------------------------------------

pub fn click(_host: &dyn ClientHost, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
    let data = event.data;
    let at = event.at;
    if at[1] >= TOP_H {
        return None;
    }
    match view(data) {
        View::Rack => {
            if event.right {
                return None;
            }
            if slot(data, 6) != 1 && inside(at, PARENT) {
                return Some(B_PARENT);
            }
            if inside(at, RESEARCH) {
                return Some(B_RESEARCH);
            }
            let u = u_at(at)?;
            let base = sr::base_of(&kinds(data), u)?;
            let k = kind_at(data, base)?;
            if slot(data, D_MANAGED) == 1 && k.is_case() && inside(at, tag_rect(base, k.height)) {
                return Some(B_PRIORITY + base as i32);
            }
            if k.opens() {
                go(View::Module(base));
                return Some(B_NOOP);
            }
            None
        }
        View::Module(base) => {
            let k = kind_at(data, base)?;
            if !k.slots.is_empty() {
                if let Some(i) = slot_under(at, k.slots.len()) {
                    let id = base as i32 * 32 + i as i32;
                    return Some(if event.right { B_SLOT_OUT } else { B_SLOT } + id);
                }
                if event.right {
                    return None;
                }
                if inside(at, M_BACK) {
                    go(View::Rack);
                    return Some(B_NOOP);
                }
                if slot(data, D_MANAGED) == 1 && k.is_case() && inside(at, M_PRIORITY) {
                    return Some(B_PRIORITY + base as i32);
                }
                return None;
            }
            if event.right {
                return None;
            }
            if inside(at, P_BACK) {
                go(View::Rack);
                return Some(B_NOOP);
            }
            let flags = slot(data, D_FLAGS);
            let (_, first, second) = panel_buttons(k);
            match k.role {
                Role::Kvm => {
                    if flags & F_SWITCH != 0 && inside(at, second) {
                        return Some(B_LINK + base as i32);
                    }
                    let n = slot(data, D_KVM_ROWS).clamp(0, MAX_ROWS as i32) as usize;
                    let x0 = CRT_X + CRT_W - 3.0 - 22.0;
                    (0..n)
                        .find(|r| kvm_row(data, *r)[7] >= 0 && inside(at, [x0, ROW_Y + *r as f32 * 8.0 - 1.0, 22.0, 8.0]))
                        .map(|r| B_ROW + base as i32 * 16 + r as i32)
                }
                Role::Switch if k.picks_ports() => {
                    if inside(at, first) {
                        return Some(B_AUTO + base as i32);
                    }
                    let n = slot(data, D_SWITCH_ROWS).clamp(0, MAX_ROWS as i32) as usize;
                    (0..n)
                        .find(|r| inside(at, [CRT_X, ROW_Y + *r as f32 * 8.0 - 1.0, CRT_W, 8.0]))
                        .map(|r| B_ROW + base as i32 * 16 + r as i32)
                }
                _ => None,
            }
        }
    }
}

// --- tooltips ----------------------------------------------------------------------------------------

pub fn tooltip(host: &dyn ClientHost, event: &mut ScreenTooltipEvent<'_>) {
    let data = event.data;
    let at = event.at;
    let mut lines: Vec<String> = Vec::new();
    match view(data) {
        View::Rack => {
            if slot(data, 6) != 1 && inside(at, PARENT) {
                lines.push(tr(host, "juicetersgrid.rack.parent_tooltip", &[]));
            } else if let Some(u) = u_at(at) {
                match sr::base_of(&kinds(data), u).and_then(|b| kind_at(data, b).map(|k| (b, k))) {
                    None => {
                        lines.push(format!("§7{}", tr(host, "juicetersgrid.rack.empty_u", &[(u + 1).to_string()])));
                        lines.push(format!("§8{}", tr(host, "juicetersgrid.rack.install_hint", &[])));
                    }
                    Some((base, k)) => {
                        lines.push(item_name(host, k.id));
                        let range = [(base + 1).to_string(), (base + k.height).to_string(), k.height.to_string()];
                        lines.push(format!("§7{}", tr(host, "juicetersgrid.rack.module_at", &range)));
                        if k.role != Role::Filler {
                            let power = power_at(data, base).to_string();
                            lines.push(format!("§7{}", tr(host, "juicetersgrid.rack.module_power", &[power])));
                            if slot(data, D_MANAGED) == 1 {
                                let p = priority_at(data, base);
                                let name = tr(host, &format!("juicetersgrid.priority.{p}"), &[]);
                                lines.push(format!("§3{}", tr(host, "juicetersgrid.rack.priority", &[name])));
                                lines.push(format!("§8{}", tr(host, "juicetersgrid.rack.priority_hint", &[])));
                            }
                        }
                        if k.opens() {
                            lines.push(format!("§8{}", tr(host, "juicetersgrid.rack.open_hint", &[])));
                        }
                        if k.later {
                            lines.push(format!("§8{}", tr(host, "juicetersgrid.milestone.later", &[])));
                        }
                    }
                }
            }
        }
        View::Module(base) => {
            let Some(k) = kind_at(data, base) else {
                return;
            };
            if !k.slots.is_empty() {
                if let Some(i) = slot_under(at, k.slots.len()) {
                    match part_at(data, base, i) {
                        Some(p) => {
                            let (path, stats) = PARTS[p];
                            lines.push(item_name(host, path));
                            lines.push(format!(
                                "§9Fits the {} slot ({} era)",
                                stats.kind.label(),
                                content::era_name(stats.era)
                            ));
                            lines.push("§8Click: take or swap. Right-click: to your inventory.".to_owned());
                        }
                        None => {
                            lines.push(format!("§7{} slot (empty)", k.slots[i].label()));
                            let era = content::era_name(k.era);
                            lines.push(format!("§8Takes {} parts of the {era} era or older", k.slots[i].label()));
                        }
                    }
                }
            } else {
                let flags = slot(data, D_FLAGS);
                let (_, first, second) = panel_buttons(k);
                match k.role {
                    Role::Kvm if inside(at, first) => {
                        lines.push(tr(host, "juicetersgrid.panel.terminal_tooltip", &[]));
                        lines.push(format!("§8{}", tr(host, "juicetersgrid.milestone.later", &[])));
                    }
                    Role::Kvm if inside(at, second) => lines.push(tr(host, "juicetersgrid.panel.link_tooltip", &[])),
                    Role::Kvm => {
                        let n = slot(data, D_KVM_ROWS).clamp(0, MAX_ROWS as i32) as usize;
                        let x0 = CRT_X + CRT_W - 3.0 - 22.0;
                        for r in 0..n {
                            let ry = ROW_Y + r as f32 * 8.0;
                            let row = kvm_row(data, r);
                            if row[7] >= 0 && inside(at, [x0, ry - 1.0, 22.0, 8.0]) {
                                let role = ROLES[(row[7] as usize).min(2)];
                                lines.push(tr(host, &format!("juicetersgrid.panel.role.{role}"), &[]));
                                lines.push(format!("§8{}", tr(host, "juicetersgrid.panel.role_hint", &[])));
                            } else if inside(at, [CRT_X, ry - 1.0, CRT_W, 8.0]) {
                                let (compute, gpu) = (row[4], row[8]);
                                lines.push(tr(host, "juicetersgrid.panel.cpu", &[(compute - gpu).to_string()]));
                                if gpu > 0 {
                                    lines.push(tr(host, "juicetersgrid.panel.gpu", &[gpu.to_string()]));
                                }
                            }
                        }
                    }
                    Role::Switch if k.picks_ports() && inside(at, first) => {
                        lines.push(tr(host, "juicetersgrid.panel.auto_tooltip", &[]))
                    }
                    Role::Switch if k.picks_ports() && inside(at, second) => {
                        lines.push(tr(host, "juicetersgrid.panel.floor_plan_tooltip", &[]));
                        lines.push(format!("§8{}", tr(host, "juicetersgrid.milestone.later", &[])));
                    }
                    Role::Switch => {
                        let n = slot(data, D_SWITCH_ROWS).clamp(0, MAX_ROWS as i32) as usize;
                        for r in 0..n {
                            if inside(at, [CRT_X, ROW_Y + r as f32 * 8.0 - 1.0, CRT_W, 8.0]) {
                                let distance = switch_row(data, r)[3];
                                lines.push(tr(host, "juicetersgrid.panel.cable", &[distance.to_string()]));
                                if k.picks_ports() {
                                    lines.push(format!("§8{}", tr(host, "juicetersgrid.panel.pick_hint", &[])));
                                }
                            }
                        }
                    }
                    _ => {}
                }
                let _ = flags;
            }
        }
    }
    event.lines.extend(lines.iter().flat_map(|line| wrap(line, TOOLTIP_CHARS)));
}

/// About 200 GUI pixels of tooltip text.
const TOOLTIP_CHARS: usize = 40;

/// `line` split at spaces into lines of at most `width` characters; each keeps the line's leading `§` colour.
fn wrap(line: &str, width: usize) -> Vec<String> {
    let mut colour = String::new();
    let mut rest = line;
    while rest.starts_with('§') && rest.chars().nth(1).is_some() {
        let code: String = rest.chars().take(2).collect();
        rest = &rest[code.len()..];
        colour += &code;
    }
    let mut out: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in rest.split(' ') {
        if !current.is_empty() && current.chars().count() + 1 + word.chars().count() > width {
            out.push(format!("{colour}{current}"));
            current.clear();
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current += word;
    }
    out.push(format!("{colour}{current}"));
    out
}

// --- buttons, on the server ------------------------------------------------------------------------

pub fn button(host: &mut dyn ServerHost, event: &mut MenuButtonEvent<'_>) {
    let id = event.context.id;
    let pos = event.context.pos;
    let Some(level) = util::level_now(host) else {
        return;
    };
    let mut list = load_modules(&event.entity.nbt);
    let at = |base: i32| list.iter().position(|m| m.base as i32 == base);
    match id {
        B_RESEARCH => crate::research_screen::open_for(host, event.context.player, pos),
        B_PARENT => {
            let now = level.game_time(&*host).unwrap_or(0).max(1);
            put(&mut event.entity.nbt, sr::keys_claim(), Tag::Long(now));
        }
        _ if (B_PRIORITY..B_PRIORITY + RACK_U as i32).contains(&id) => {
            let managed = list.iter().any(|m| m.kind().managed());
            if let Some(i) = at(id - B_PRIORITY)
                && managed
                && list[i].kind().is_case()
            {
                let p = list[i].priority;
                list[i].priority = if p == OFF { HIGH } else { p - 1 };
                put(&mut event.entity.nbt, sr::keys_modules(), modules_tag(&list));
            }
        }
        _ if (B_ROW..B_ROW + 16 * RACK_U as i32).contains(&id) => {
            let base = (id - B_ROW) / 16;
            let r = ((id - B_ROW) % 16) as usize;
            let Some(i) = at(base) else {
                return;
            };
            let kind = list[i].kind();
            let data = event.entity.data.clone();
            if kind.role == Role::Kvm && r < slot(&data, D_KVM_ROWS).max(0) as usize {
                let row = kvm_row(&data, r);
                match row[0] {
                    ROW_CASE => {
                        if let Some(j) = at(row[1]) {
                            list[j].role = (list[j].role + 1) % 3;
                            put(&mut event.entity.nbt, sr::keys_modules(), modules_tag(&list));
                        }
                    }
                    ROW_CLUSTER => {
                        let head = grid::units_at(level, pos).and_then(|units| {
                            units.into_iter().find(|u| u.kind == UnitKind::Cluster && u.racks.contains(&pos)).map(|u| u.racks[0])
                        });
                        if let Some(head) = head {
                            cycle_role(host, &mut event.entity.nbt, pos, head);
                        }
                    }
                    ROW_RACK if row[7] >= 0 => {
                        let target = [pos[0] + row[1], pos[1] + row[2], pos[2] + row[3]];
                        cycle_role(host, &mut event.entity.nbt, pos, target);
                    }
                    _ => {}
                }
            } else if kind.picks_ports() && r < slot(&data, D_SWITCH_ROWS).max(0) as usize {
                let row = switch_row(&data, r);
                let target = [pos[0] + row[0], pos[1] + row[1], pos[2] + row[2]];
                let ports: i32 = list.iter().map(|m| m.kind().ports).sum();
                let mut picks = read_picks(&event.entity.nbt);
                if picks.is_empty() {
                    // Start from the links the switch has now.
                    let mut linked: Vec<(i32, [i32; 3])> = (0..slot(&data, D_SWITCH_ROWS).max(0) as usize)
                        .map(|r| switch_row(&data, r))
                        .filter(|row| row[4] > 0)
                        .map(|row| (row[4], [pos[0] + row[0], pos[1] + row[1], pos[2] + row[2]]))
                        .collect();
                    linked.sort();
                    picks = linked.into_iter().map(|(_, p)| p).collect();
                }
                if let Some(j) = picks.iter().position(|p| *p == target) {
                    picks.remove(j);
                } else if (picks.len() as i32) < ports {
                    picks.push(target);
                } else {
                    return;
                }
                if picks.is_empty() {
                    picks.push(pos);
                }
                put(&mut event.entity.nbt, sr::keys_picks(), sr::picks_tag(&picks));
            }
        }
        _ if (B_LINK..B_LINK + RACK_U as i32).contains(&id) => {
            if sr::has_switch(&list) {
                let on = int(&event.entity.nbt, sr::keys_link()).unwrap_or(0) != 0;
                put(&mut event.entity.nbt, sr::keys_link(), Tag::Byte(!on as i8));
            }
        }
        _ if (B_AUTO..B_AUTO + RACK_U as i32).contains(&id) => {
            put(&mut event.entity.nbt, sr::keys_picks(), sr::picks_tag(&[]));
        }
        _ if (B_SLOT..B_SLOT_OUT + 32 * RACK_U as i32).contains(&id) => {
            let out = id >= B_SLOT_OUT;
            let code = id - if out { B_SLOT_OUT } else { B_SLOT };
            let (base, i) = (code / 32, (code % 32) as usize);
            let Some(index) = at(base) else {
                return;
            };
            if i >= MAX_SLOTS {
                return;
            }
            if click_part(host, &mut list[index], i, event.carried, out, event.context.player) {
                put(&mut event.entity.nbt, sr::keys_modules(), modules_tag(&list));
            }
        }
        _ => {}
    }
}

/// The next unit role of rack `target`'s own unit: this rack's, written here, or another's.
fn cycle_role(host: &mut dyn ServerHost, own: &mut mod_api::Compound, pos: [i32; 3], target: [i32; 3]) {
    if target == pos {
        let role = int(own, sr::keys_role()).unwrap_or(0);
        put(own, sr::keys_role(), Tag::Int((role + 1).rem_euclid(3)));
        return;
    }
    let Some((lower, data)) = sr::rack_data(host, target) else {
        return;
    };
    let role = int(&data, sr::keys_role()).unwrap_or(0);
    let mut write = mod_api::Compound::new();
    put(&mut write, sr::keys_role(), Tag::Int((role + 1).rem_euclid(3)));
    sr::write_rack(host, lower, write);
}

/// A click on part slot `i` of module `m` with `carried` on the cursor: put one in, take it out, or swap.
/// `out`: a right-click sends the part to the player's inventory.
fn click_part(
    host: &mut dyn ServerHost,
    m: &mut Racked,
    i: usize,
    carried: &mut Option<ItemStack>,
    out: bool,
    player: u128,
) -> bool {
    if i >= m.parts.len() {
        return false;
    }
    let kind = m.kind();
    let h: &dyn Host = &*host;
    let fits = carried
        .as_ref()
        .and_then(|c| content::part(&c.item().id(h)))
        .is_some_and(|p| modules::fits(kind, i, &p));
    let one = |c: &ItemStack| {
        let mut nbt = c.to_nbt(h)?;
        put(&mut nbt, "count", Tag::Int(1));
        Some(nbt)
    };
    if out {
        if carried.is_some() {
            return false;
        }
        let Some(part) = m.parts[i].take() else {
            return false;
        };
        let Some(stack) = ItemStack::from_nbt(h, &part) else {
            m.parts[i] = Some(part);
            return false;
        };
        if let Some(player) = host.player(player)
            && player.give_stack(host, stack).is_ok()
        {
            return true;
        }
        m.parts[i] = Some(part);
        return false;
    }
    match (carried.take(), m.parts[i].take()) {
        (Some(c), None) if fits => {
            m.parts[i] = one(&c);
            *carried = c.shrink(1);
        }
        (Some(c), Some(p)) if fits && c.count() == 1 => {
            m.parts[i] = one(&c);
            *carried = ItemStack::from_nbt(h, &p);
        }
        (None, Some(p)) => {
            *carried = ItemStack::from_nbt(h, &p);
            if carried.is_none() {
                m.parts[i] = Some(p);
                return false;
            }
        }
        (c, p) => {
            *carried = c;
            m.parts[i] = p;
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_data_fits_its_menu() {
        // A Horizon menu has at most 256 data slots.
        assert!(DATA_LEN <= 256, "{DATA_LEN}");
        assert!(PARTS.len() < 127);
        // No rack holds more part slots than the data has room for.
        let most = KINDS.iter().map(|k| k.slots.len() as f32 / k.height as f32).fold(0.0, f32::max);
        assert!(most * RACK_U as f32 <= MAX_PARTS as f32);
        assert_eq!(count(950), "950");
        assert_eq!(count(1234), "1.2k");
        assert_eq!(count(12_345), "12k");
    }

    #[test]
    fn the_screens_read_back_what_the_rack_packs() {
        let mut list = Vec::new();
        let mut base = 0;
        let parts = ["cpu_32bit", "cpu_32bit", "ddr_dimm", "ddr_dimm", "hard_drive", "fan_tray"];
        for (kind, parts) in [("rack_psu", &["server_psu", "server_psu"][..]), ("pizza_box", &parts), ("pizza_box", &parts)] {
            let mut m = sr::filled(kind, parts).unwrap();
            m.base = base;
            base += m.kind().height;
            list.push(m);
        }
        list[2].priority = HIGH;
        let mut ups: Vec<i32> = list.iter().map(|m| m.ups).collect();
        let r = sr::run(&sr::groups(&list), 0.0, 20.0, 1.0, &mut ups);
        let net = grid::RackNet::default();
        let x = Extras {
            pos: [0, 64, 0],
            run: &r,
            modules: &list,
            temperature: 30.0,
            outcome: None,
            net: &net,
            link_as_one: false,
            picks: &[],
            unit_role: 0,
            ups_in: 0,
            view: 16 + 3,
            stored_kb: 0,
            job_permille: -1,
        };
        let mut data = Vec::new();
        fill_data(&mut data, &x);
        assert_eq!(data.len(), DATA_LEN);
        let id = |p: Option<usize>| p.map(|p| PARTS[p].0);
        assert_eq!(id(part_at(&data, 0, 1)), Some("server_psu"));
        assert_eq!(id(part_at(&data, 2, 0)), Some("cpu_32bit"));
        assert_eq!(id(part_at(&data, 4, 5)), Some("fan_tray"));
        assert_eq!(kind_at(&data, 4).map(|k| k.id), Some("pizza_box"));
        assert_eq!((power_at(&data, 4), priority_at(&data, 4)), (100, HIGH));
        // One KVM row per case, its role and kind unpacked.
        assert_eq!(slot(&data, D_KVM_ROWS), 2);
        assert_eq!(kvm_row(&data, 1)[..4], [ROW_CASE, 4, 0, 0]);
        assert_eq!(kvm_row(&data, 1)[7], 0);
        assert_eq!(slot(&data, D_VIEW) & 15, 3);
    }

    #[test]
    fn long_tooltips_wrap_and_keep_their_colour() {
        assert_eq!(wrap("§8one two three", 7), vec!["§8one two", "§8three"]);
        assert_eq!(wrap("short", 40), vec!["short"]);
    }

    #[test]
    fn module_rows_stack_from_the_bottom() {
        assert_eq!(row_top(9), 17.0);
        assert_eq!(row_top(0), 116.0);
        assert_eq!(u_at([10.0, 18.0]), Some(9));
        assert_eq!(u_at([10.0, 126.0]), Some(0));
        assert_eq!(u_at([90.0, 18.0]), None);
    }
}
