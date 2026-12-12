//! `/jg rack ...`, `/jg network ...` and `/jg kit ...` (NeoForge `JGCommands`, `RackKits`): filling racks for
//! tests, reading them, and setting what their screens set.

use mod_api::{Command, Compound, Host, Identifier, ItemStack, PlayerRef, ServerHost, Tag, Text};

use crate::grid;
use crate::modules::{self, KINDS, RACK_U, Role, UPS_CAPACITY};
use crate::rack::heat;
use crate::rack_screen::{self, D_SWITCH_ROWS, power_at, switch_row};
use crate::server_rack::{
    self as sr, HIGH, OFF, PRIORITY_WORDS, ROLES, Racked, filled, load_modules, module_stack, modules_tag, put,
    read_picks, shown,
};
use crate::util;

pub fn usages() -> Vec<Command> {
    [
        "jg rack fill <pos:block_pos>",
        "jg rack fill <pos:block_pos> <kit:word>",
        "jg rack fill <pos:block_pos> <kit:word> <era:word>",
        "jg rack modules <pos:block_pos>",
        "jg rack eject <pos:block_pos> <u:integer>",
        "jg rack priority <pos:block_pos> <u:integer> <level:word>",
        "jg rack temp <pos:block_pos> <celsius:number>",
        "jg rack ups <pos:block_pos> <fe:integer>",
        "jg rack link <pos:block_pos> <state:word>",
        "jg rack ports <pos:block_pos>",
        "jg rack ports <pos:block_pos> auto",
        "jg rack ports <pos:block_pos> pick <target:block_pos>",
        "jg rack role <pos:block_pos> rack <role:word>",
        "jg rack role <pos:block_pos> <u:integer> <role:word>",
        "jg network units <pos:block_pos>",
        "jg network parent <pos:block_pos>",
        "jg kit <preset:word>",
    ]
    .into_iter()
    .map(|usage| Command::op(usage, 2))
    .collect()
}

/// What a command was given.
#[derive(Default)]
pub struct Args {
    pub pos: Option<[i32; 3]>,
    pub target: Option<[i32; 3]>,
    pub u: Option<i32>,
    pub fe: Option<i32>,
    pub celsius: Option<f64>,
    pub kit: Option<String>,
    pub era: Option<String>,
    pub level: Option<String>,
    pub state: Option<String>,
    pub role: Option<String>,
    pub preset: Option<String>,
}

fn lit(s: impl Into<String>) -> Text {
    Text::literal(s.into())
}

fn at(p: [i32; 3]) -> String {
    format!("{}, {}, {}", p[0], p[1], p[2])
}

fn name(id: &str) -> Text {
    Text::translate(format!("item.juicetersgrid.{id}"), Vec::new())
}

/// The command `literals` with `args`, or None when it isn't one of these.
pub fn run(host: &mut dyn ServerHost, literals: &[&str], args: &Args, player: Option<PlayerRef>) -> Option<Text> {
    let pos = args.pos;
    Some(match (literals, pos) {
        (["jg", "rack", "fill"], Some(p)) => fill(
            host,
            p,
            args.kit.as_deref().unwrap_or("rackmount"),
            args.era.as_deref() == Some("modern") || args.kit.as_deref() == Some("modern"),
        ),
        (["jg", "rack", "modules"], Some(p)) => list_modules(host, p),
        (["jg", "rack", "eject"], Some(p)) => eject(host, p, args.u.unwrap_or(0)),
        (["jg", "rack", "priority"], Some(p)) => priority(host, p, args.u.unwrap_or(0), args.level.as_deref().unwrap_or("")),
        (["jg", "rack", "temp"], Some(p)) => temp(host, p, args.celsius.unwrap_or(20.0)),
        (["jg", "rack", "ups"], Some(p)) => ups(host, p, args.fe.unwrap_or(0)),
        (["jg", "rack", "link"], Some(p)) => link(host, p, args.state.as_deref() == Some("on")),
        (["jg", "rack", "ports"], Some(p)) => ports(host, p),
        (["jg", "rack", "ports", "auto"], Some(p)) => auto_ports(host, p),
        (["jg", "rack", "ports", "pick"], Some(p)) => pick(host, p, args.target?),
        (["jg", "rack", "role", "rack"], Some(p)) => role(host, p, 0, args.role.as_deref().unwrap_or("")),
        (["jg", "rack", "role"], Some(p)) => role(host, p, args.u.unwrap_or(0), args.role.as_deref().unwrap_or("")),
        (["jg", "network", "units"], Some(p)) => units(host, p),
        (["jg", "network", "parent"], Some(p)) => parent(host, p),
        (["jg", "kit"], _) => kit(host, player, args.preset.as_deref().unwrap_or("")),
        _ => return None,
    })
}

fn not_server_rack() -> Text {
    lit("That's not a Server Rack.")
}

fn save(host: &mut dyn ServerHost, lower: [i32; 3], list: &[Racked]) -> bool {
    let mut c = Compound::new();
    put(&mut c, sr::keys_modules(), modules_tag(list));
    sr::write_rack(host, lower, c)
}

// --- kits (`RackKits`) -------------------------------------------------------------------------------

fn pizza_box() -> Racked {
    filled("pizza_box", &["cpu_32bit", "cpu_32bit", "ddr_dimm", "ddr_dimm", "hard_drive", "fan_tray"]).unwrap()
}
fn clear_case() -> Racked {
    filled(
        "clear_case",
        &["cpu_multicore", "cpu_multicore", "cpu_multicore", "hbm_stack", "hbm_stack", "nvme_drive", "nvme_drive", "liquid_cooling_loop"],
    )
    .unwrap()
}
fn rack_psu() -> Racked {
    filled("rack_psu", &["server_psu", "server_psu"]).unwrap()
}
fn managed_psu() -> Racked {
    filled("managed_psu", &["titanium_psu", "titanium_psu"]).unwrap()
}
fn training_rig(modern: bool) -> Racked {
    if modern {
        filled(
            "training_rig",
            &["cpu_chiplet", "hbm_stack", "hbm_stack", "nvme_drive", "gpu_tensor", "gpu_tensor", "gpu_tensor", "gpu_tensor", "liquid_cooling_loop", "liquid_cooling_loop"],
        )
    } else {
        filled(
            "training_rig",
            &["cpu_dual_core", "ddr_dimm", "ddr_dimm", "hard_drive", "gpu_pixel_pusher", "gpu_pixel_pusher", "gpu_pixel_pusher", "gpu_pixel_pusher", "fan_tray", "fan_tray"],
        )
    }
    .unwrap()
}
fn blade_chassis() -> Racked {
    let mut parts = vec!["cpu_multicore"; 8];
    parts.extend(["hbm_stack"; 4]);
    parts.extend(["nvme_drive", "liquid_cooling_loop"]);
    filled("blade_chassis", &parts).unwrap()
}
fn mainframe() -> Racked {
    let mut parts = vec!["cpu_multicore"; 8];
    parts.extend(["gpu_tensor"; 4]);
    parts.extend(["hbm_stack"; 4]);
    parts.extend(["nvme_drive"; 2]);
    parts.extend(["liquid_cooling_loop"; 4]);
    parts.extend(["titanium_psu"; 2]);
    filled("mainframe", &parts).unwrap()
}
fn plain(id: &str) -> Racked {
    filled(id, &[]).unwrap()
}
fn shelf(id: &str, part: &str, n: usize) -> Racked {
    filled(id, &vec![part; n]).unwrap()
}

fn fill(host: &mut dyn ServerHost, pos: [i32; 3], kit: &str, modern: bool) -> Text {
    let Some((lower, _)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    let psu = || if modern { managed_psu() } else { rack_psu() };
    let case = || if modern { clear_case() } else { pizza_box() };
    let kit_modules: Vec<Racked> = match kit {
        "rackmount" => vec![rack_psu(), pizza_box(), pizza_box(), pizza_box(), pizza_box()],
        "modern" => vec![managed_psu(), clear_case(), clear_case(), clear_case(), clear_case()],
        "cluster" => vec![rack_psu(), pizza_box(), pizza_box(), pizza_box(), plain("switch"), plain("kvm_drawer")],
        "training" => vec![psu(), training_rig(modern), case(), plain("sim_card"), plain("switch")],
        "blade" => vec![managed_psu(), blade_chassis(), plain("rack_chiller"), plain("switch")],
        "mainframe" => vec![mainframe()],
        "cold" => vec![
            psu(),
            shelf("tape_library", if modern { "lto_cartridge" } else { "dlt_tape" }, 10),
            plain("print_server"),
            plain("wiretap"),
            plain("kvm_drawer"),
        ],
        "jbod" => vec![
            psu(),
            case(),
            case(),
            shelf("jbod", if modern { "nvme_drive" } else { "raid_array" }, 6),
            plain("switch"),
            plain("blanking_panel"),
        ],
        "office" => vec![
            psu(),
            case(),
            shelf("router", if modern { "phased_array" } else { "yagi_antenna" }, 2),
            plain("print_server"),
            plain("kvm_drawer"),
        ],
        "security" => vec![
            psu(),
            plain("firewall"),
            plain("honeypot"),
            shelf("router", if modern { "phased_array" } else { "yagi_antenna" }, 2),
            case(),
            plain("kvm_drawer"),
        ],
        _ => {
            return lit(
                "Kits: rackmount, modern, cluster, training, blade, mainframe, cold, jbod, office, security (add modern for modern parts).",
            );
        }
    };
    // Whatever was in the rack is gone, not dropped.
    let mut list: Vec<Racked> = Vec::new();
    let mut base = 0;
    for mut m in kit_modules {
        if sr::can_install(&shown(&list), m.kind, base) {
            m.base = base;
            base += m.kind().height;
            list.push(m);
        }
    }
    save(host, lower, &list);
    let mut text = lit(format!("Filled Server Rack {} with ", at(lower)));
    for (i, m) in list.iter().enumerate() {
        if i > 0 {
            text = text.append(lit(", "));
        }
        text = text.append(name(m.kind().id));
    }
    text.append(lit("."))
}

// --- reading and setting a rack ----------------------------------------------------------------------

fn data_slots(host: &mut dyn ServerHost, lower: [i32; 3]) -> Vec<i32> {
    let Some(level) = util::level_now(host) else {
        return Vec::new();
    };
    host.block_entity(level, lower).and_then(|e| e.data_slots(&*host)).unwrap_or_default()
}

fn list_modules(host: &mut dyn ServerHost, pos: [i32; 3]) -> Text {
    let Some((lower, nbt)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    let list = load_modules(&nbt);
    let data = data_slots(host, lower);
    let d = |i: usize| util::slot(&data, i);
    let compute = (util::join(d(rack_screen::D_CPU), d(rack_screen::D_CPU + 1))
        + util::join(d(rack_screen::D_GPU), d(rack_screen::D_GPU + 1)))
        / 10;
    let managed = list.iter().any(|m| m.kind().managed());
    let mut lines = vec![format!(
        "Server Rack {}: {} module(s), PSU {} FE/t, {} cyc/t, {} job slot(s), {:.1} C",
        at(lower),
        list.len(),
        d(2),
        compute,
        d(18),
        d(3) as f32 / 10.0
    )];
    let shown = shown(&list);
    for u in (0..RACK_U).rev() {
        if let Some(m) = list.iter().find(|m| m.base + m.kind().height - 1 == u) {
            let k = m.kind();
            let range = if k.height == 1 { format!("U{}", m.base + 1) } else { format!("U{}-{}", m.base + 1, m.base + k.height) };
            let power = power_at(&data, m.base);
            let extra = if k.is_case() {
                let mut e = format!("  power {power}%");
                if managed {
                    e += &format!("  priority {}", PRIORITY_WORDS[m.priority.clamp(0, 3) as usize]);
                }
                e + &format!("  takes {}", ROLES[m.role.clamp(0, 2) as usize])
            } else if k.role == Role::Ups {
                format!("  {} / {UPS_CAPACITY} FE", m.ups)
            } else if k.own_draw > 0 {
                format!("  power {power}%")
            } else {
                String::new()
            };
            lines.push(format!("{range:<7} {}  {}/{} parts{extra}", k.id, m.filled(), k.slots.len()));
        } else if sr::base_of(&shown, u).is_none() {
            lines.push(format!("U{:<2}  (empty)", u + 1));
        }
    }
    lit(lines.join("\n"))
}

/// The module covering U `u` (1 to 10).
fn covering(list: &[Racked], u: i32) -> Option<usize> {
    if !(1..=RACK_U as i32).contains(&u) {
        return None;
    }
    let base = sr::base_of(&shown(list), (u - 1) as usize)?;
    list.iter().position(|m| m.base == base)
}

fn eject(host: &mut dyn ServerHost, pos: [i32; 3], u: i32) -> Text {
    let Some((lower, nbt)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    let mut list = load_modules(&nbt);
    let Some(i) = covering(&list, u) else {
        return lit("Nothing in that U.");
    };
    let m = list.remove(i);
    save(host, lower, &list);
    if let (Some(level), Some(stack)) = (util::level_now(host), module_stack(&m)) {
        let _ = level.spawn_item(host, lower[0] as f64 + 0.5, lower[1] as f64 + 1.0, lower[2] as f64 + 0.5, stack, 10);
    }
    lit("Ejected ").append(name(m.kind().id)).append(lit(format!(" from U{}.", m.base + 1)))
}

fn priority(host: &mut dyn ServerHost, pos: [i32; 3], u: i32, level: &str) -> Text {
    let Some(p) = PRIORITY_WORDS.iter().position(|w| *w == level) else {
        return lit("Priority is off, low, normal or high.");
    };
    let Some((lower, nbt)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    let mut list = load_modules(&nbt);
    let Some(i) = covering(&list, u) else {
        return lit("Nothing in that U.");
    };
    list[i].priority = (p as i32).clamp(OFF, HIGH);
    save(host, lower, &list);
    let managed = list.iter().any(|m| m.kind().managed());
    lit(format!(
        "U{} {} priority {level}.{}",
        list[i].base + 1,
        list[i].kind().id,
        if managed { "" } else { " (no Managed PSU in this rack: it has no effect yet)" }
    ))
}

/// Either kind of rack at `pos`: its lower half and saved data.
fn any_rack(host: &mut dyn ServerHost, pos: [i32; 3]) -> Option<([i32; 3], Compound)> {
    let level = util::level_now(host)?;
    let block = level.block(&*host, pos)?.id(&*host);
    if block != "juicetersgrid:server_rack" && block != "juicetersgrid:terminal_cabinet" {
        return None;
    }
    let lower = if level.block_property(&*host, pos, "half").as_deref() == Some("upper") { util::below(pos) } else { pos };
    let entity = host.block_entity(level, lower)?;
    Some((lower, entity.data(&*host)?))
}

fn temp(host: &mut dyn ServerHost, pos: [i32; 3], celsius: f64) -> Text {
    let Some((lower, _)) = any_rack(host, pos) else {
        return lit("That's not a rack.");
    };
    let t = celsius.clamp(-100.0, 300.0) as f32;
    let mut c = Compound::new();
    put(&mut c, sr::keys_temperature(), Tag::Float(t.to_bits()));
    sr::write_rack(host, lower, c);
    lit(format!("Rack {} set to {t:.1} C (throttle there: {:.0}%).", at(lower), heat::throttle(t) * 100.0))
}

fn ups(host: &mut dyn ServerHost, pos: [i32; 3], fe: i32) -> Text {
    let Some((lower, nbt)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    let mut list = load_modules(&nbt);
    let fe = fe.clamp(0, UPS_CAPACITY);
    let mut n = 0;
    for m in list.iter_mut().filter(|m| m.kind().role == Role::Ups) {
        m.ups = fe;
        n += 1;
    }
    if n == 0 {
        return lit("No UPS in that rack.");
    }
    save(host, lower, &list);
    lit(format!("Set {n} UPS module(s) to {fe} FE."))
}

fn link(host: &mut dyn ServerHost, pos: [i32; 3], on: bool) -> Text {
    let Some((lower, nbt)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    let list = load_modules(&nbt);
    let mut c = Compound::new();
    put(&mut c, sr::keys_link(), Tag::Byte(on as i8));
    sr::write_rack(host, lower, c);
    let what = if on { ": it and its switch's racks act as one unit" } else { ": its linked racks run separately" };
    let note = if !on {
        ""
    } else if !sr::has_switch(&list) {
        " (no switch in this rack: nothing links yet)"
    } else if !list.iter().any(|m| m.kind().role == Role::Kvm) {
        " (no KVM Drawer in this rack: the setting waits for one)"
    } else {
        ""
    };
    lit(format!("Rack {}{what}{note}", at(lower)))
}

fn ports(host: &mut dyn ServerHost, pos: [i32; 3]) -> Text {
    let Some((lower, nbt)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    let list = load_modules(&nbt);
    if !sr::has_switch(&list) {
        return lit("No switch in that rack, or it's not on a network.");
    }
    let data = data_slots(host, lower);
    let d = |i: usize| util::slot(&data, i);
    let ports: i32 = list.iter().map(|m| m.kind().ports).sum();
    let mode = if !list.iter().any(|m| m.kind().picks_ports()) {
        "nearest by cable"
    } else if read_picks(&nbt).is_empty() {
        "auto (nearest)"
    } else {
        "picked"
    };
    let n = d(D_SWITCH_ROWS).max(0) as usize;
    let mut lines = vec![format!("Rack {}: {ports} port(s), {} linked, {mode}", at(lower), d(rack_screen::D_LINKS))];
    if n == 0 {
        lines[0] += ": no other switched racks";
    }
    for r in 0..n {
        let [dx, dy, dz, distance, port] = switch_row(&data, r);
        let target = [lower[0] + dx, lower[1] + dy, lower[2] + dz];
        let port = if port > 0 { format!("port {port}") } else { "-".to_owned() };
        lines.push(format!(" {}  {distance} blocks of cable  {port}", at(target)));
    }
    lit(lines.join("\n"))
}

fn auto_ports(host: &mut dyn ServerHost, pos: [i32; 3]) -> Text {
    let Some((lower, _)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    let mut c = Compound::new();
    put(&mut c, sr::keys_picks(), sr::picks_tag(&[]));
    sr::write_rack(host, lower, c);
    lit("Ports back to the nearest racks by cable.")
}

fn pick(host: &mut dyn ServerHost, pos: [i32; 3], target: [i32; 3]) -> Text {
    let Some((lower, nbt)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    let Some((target, _)) = sr::rack_data(host, target) else {
        return lit("The target isn't a Server Rack.");
    };
    let list = load_modules(&nbt);
    if !list.iter().any(|m| m.kind().picks_ports()) {
        return lit("Only a Managed Switch picks its ports.");
    }
    let ports: usize = list.iter().map(|m| m.kind().ports.max(0) as usize).sum();
    let mut picks = read_picks(&nbt);
    if picks.is_empty() {
        let data = data_slots(host, lower);
        let mut linked: Vec<(i32, [i32; 3])> = (0..util::slot(&data, D_SWITCH_ROWS).max(0) as usize)
            .map(|r| switch_row(&data, r))
            .filter(|row| row[4] > 0)
            .map(|[dx, dy, dz, _, port]| (port, [lower[0] + dx, lower[1] + dy, lower[2] + dz]))
            .collect();
        linked.sort();
        picks = linked.into_iter().map(|(_, p)| p).collect();
    }
    let verb = if let Some(i) = picks.iter().position(|p| *p == target) {
        picks.remove(i);
        "Unpicked"
    } else if picks.len() < ports {
        picks.push(target);
        "Picked"
    } else {
        return lit(format!("Every port is taken ({ports}): unpick one first."));
    };
    if picks.is_empty() {
        picks.push(lower);
    }
    let mut c = Compound::new();
    put(&mut c, sr::keys_picks(), sr::picks_tag(&picks));
    sr::write_rack(host, lower, c);
    lit(format!("{verb} rack {} for {}'s ports.", at(target), at(lower)))
}

fn role(host: &mut dyn ServerHost, pos: [i32; 3], u: i32, role: &str) -> Text {
    let Some(r) = ROLES.iter().position(|w| *w == role) else {
        return lit("A role is any, research or machines.");
    };
    let Some((lower, nbt)) = sr::rack_data(host, pos) else {
        return not_server_rack();
    };
    if u == 0 {
        let mut c = Compound::new();
        put(&mut c, sr::keys_role(), Tag::Int(r as i32));
        sr::write_rack(host, lower, c);
        return lit(format!("Rack {}'s own unit (switched or a cluster's head) now takes {role} jobs.", at(lower)));
    }
    let mut list = load_modules(&nbt);
    let Some(i) = covering(&list, u).filter(|i| list[*i].kind().is_case()) else {
        return lit("No case in that U.");
    };
    list[i].role = r as i32;
    save(host, lower, &list);
    lit(format!("Case at U{} now takes {role} jobs.", list[i].base + 1))
}

fn network_member(host: &mut dyn ServerHost, pos: [i32; 3]) -> [i32; 3] {
    let Some(level) = util::level_now(host) else {
        return pos;
    };
    if level.block_property(&*host, pos, "half").as_deref() == Some("upper") { util::below(pos) } else { pos }
}

fn units(host: &mut dyn ServerHost, pos: [i32; 3]) -> Text {
    let member = network_member(host, pos);
    let Some(level) = util::level_now(host) else {
        return lit("No level.");
    };
    let Some(units) = grid::units_at(level, member) else {
        return lit("That's not a network block (rack, generator or cable).");
    };
    let slots: i64 = units.iter().map(|u| u.slots).sum();
    let mut lines = vec![format!(
        "{} compute unit(s), {slots} job slots, 0 running, 0 waiting:{}",
        units.len(),
        if units.is_empty() { " (none: no powered cases)" } else { "" }
    )];
    lines.extend(units.iter().enumerate().map(|(i, u)| sr::unit_line(i, u)));
    lit(lines.join("\n"))
}

fn parent(host: &mut dyn ServerHost, pos: [i32; 3]) -> Text {
    let Some((lower, _)) = any_rack(host, pos) else {
        return lit("That's not a rack.");
    };
    let Some(level) = util::level_now(host) else {
        return lit("No level.");
    };
    let now = level.game_time(&*host).unwrap_or(0).max(1);
    let mut c = Compound::new();
    put(&mut c, sr::keys_claim(), Tag::Long(now));
    sr::write_rack(host, lower, c);
    lit(format!("Rack {} is now its network's parent.", at(lower)))
}

// --- `/jg kit` -----------------------------------------------------------------------------------------

enum Gift {
    Items(&'static str, u32),
    Module(Racked),
}

fn kit(host: &mut dyn ServerHost, player: Option<PlayerRef>, preset: &str) -> Text {
    use Gift::{Items as I, Module as M};
    let Some(player) = player else {
        return lit("Only a player can take a kit.");
    };
    let gifts: Vec<Gift> = match preset {
        "rackmount" => vec![
            I("combustion_generator", 6),
            I("server_rack", 1),
            M(plain("pizza_box")),
            M(plain("pizza_box")),
            M(plain("pizza_box")),
            M(plain("pizza_box")),
            M(plain("rack_psu")),
            I("blanking_panel", 4),
            I("chip_fabricator", 1),
            I("poe_cable", 16),
            I("cpu_32bit", 8),
            I("ddr_dimm", 8),
            I("hard_drive", 4),
            I("server_psu", 2),
            I("fan_tray", 4),
            I("silicon", 16),
            I("copper_wire", 32),
            I("minecraft:gold_nugget", 16),
            I("minecraft:coal_block", 16),
        ],
        "modern" => vec![
            I("server_rack", 1),
            M(plain("clear_case")),
            M(plain("clear_case")),
            M(plain("clear_case")),
            M(plain("clear_case")),
            M(plain("managed_psu")),
            I("titanium_psu", 2),
            I("nano_fabricator", 1),
            I("fuel_cell", 3),
            I("poe_cable", 16),
            I("cpu_multicore", 12),
            I("hbm_stack", 8),
            I("nvme_drive", 8),
            I("blanking_panel", 2),
            I("liquid_cooling_loop", 4),
            I("o3_module", 1),
            I("silicon_wafer", 16),
            I("minecraft:amethyst_shard", 32),
            I("microchip", 16),
            I("minecraft:gold_ingot", 16),
            I("material_digitizer", 1),
            I("minecraft:coal_block", 32),
        ],
        "cluster" => vec![
            I("server_rack", 2),
            M(rack_psu()),
            M(rack_psu()),
            M(pizza_box()),
            M(pizza_box()),
            M(pizza_box()),
            M(pizza_box()),
            M(pizza_box()),
            I("switch", 2),
            I("kvm_drawer", 1),
            M(plain("ups")),
            I("blanking_panel", 1),
            I("combustion_generator", 8),
            I("poe_cable", 32),
            I("minecraft:coal_block", 32),
            I("hard_drive", 2),
        ],
        "training" => vec![
            I("server_rack", 1),
            M(rack_psu()),
            M(rack_psu()),
            M(training_rig(false)),
            M(pizza_box()),
            I("sim_card", 1),
            I("switch", 1),
            I("gpu_shader", 4),
            I("heat_pipe_cooler", 2),
            I("combustion_generator", 8),
            I("poe_cable", 16),
            I("minecraft:coal_block", 32),
            I("raid_array", 2),
        ],
        "mainframe" => vec![
            I("server_rack", 3),
            M(mainframe()),
            M(blade_chassis()),
            M(managed_psu()),
            I("rack_chiller", 1),
            I("switch", 2),
            M(training_rig(true)),
            M(managed_psu()),
            I("sim_card", 1),
            I("kvm_drawer", 1),
            I("cpu_chiplet", 8),
            I("fuel_cell", 8),
            I("poe_cable", 32),
            I("material_digitizer", 1),
            I("minecraft:coal_block", 64),
        ],
        _ => return lit("Kits: rackmount, modern, cluster, training, mainframe."),
    };
    for gift in gifts {
        let stacks: Vec<ItemStack> = match gift {
            Gift::Items(id, n) => {
                let full = if id.contains(':') { id.to_owned() } else { format!("juicetersgrid:{id}") };
                let h: &dyn Host = &*host;
                let Some(key) = Identifier::parse(&full).ok().and_then(|id| h.item_key(&id)) else {
                    continue;
                };
                // Items that don't stack come one at a time.
                if modules::kind(&full).is_some_and(stack_of_one) {
                    (0..n).filter_map(|_| ItemStack::new(key, 1)).collect()
                } else {
                    ItemStack::new(key, n).into_iter().collect()
                }
            }
            Gift::Module(m) => module_stack(&m).into_iter().collect(),
        };
        for stack in stacks {
            let _ = player.give_stack(host, stack);
        }
    }
    lit(format!("Datacenter kit ({preset}) given."))
}

/// Modules with part slots, the UPS and the Firewall stack to one (`JGItems.module`).
fn stack_of_one(kind: usize) -> bool {
    let k = &KINDS[kind];
    !k.slots.is_empty() || matches!(k.role, Role::Ups | Role::Firewall)
}
