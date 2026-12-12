//! The Terminal Cabinet (NeoForge `RackBlockEntity` for `RackKind.TERMINAL`): eight part slots, the cycles
//! its CPUs compute, the power it draws, the heat it makes and the throttle heat puts on it.

use mod_api::{
    BlockEntityEvent, BlockEntityPart, BlockEntityTickEvent, BlockEntityTickReply, BlockEntityTicksEvent,
    BlockPart, ClientHost, Compound, Host, LevelRef, LevelSide, MenuButtonEvent, MenuContainer, MenuPart,
    MenuSlotRulesEvent, ModContainer, Screen, ScreenClickEvent, ScreenDrawEvent, ScreenEvent, ServerHost,
    StatefulBlockEntityEvent, Text,
};

use crate::content::{self, PartStats, PartType};
use crate::grid::{self, Snapshot};
use crate::util::{self, Saved, crt, slot};

pub const BLOCK: &str = "terminal_cabinet";
pub const MENU: &str = "juicetersgrid:terminal_cabinet";

/// The slots' kinds, in slot order (`RackKind.TERMINAL`).
pub const SLOTS: [PartType; 8] = [
    PartType::Cpu,
    PartType::Cpu,
    PartType::Ram,
    PartType::Ram,
    PartType::Storage,
    PartType::Psu,
    PartType::Cooling,
    PartType::Cooling,
];
const SLOT_XY: [[f32; 2]; 8] =
    [[8.0, 18.0], [26.0, 18.0], [8.0, 36.0], [26.0, 36.0], [8.0, 54.0], [26.0, 54.0], [8.0, 72.0], [26.0, 72.0]];
/// The terminal era: parts of this era or older fit.
const ERA: u8 = 0;
const GUI_W: f32 = 176.0;
const GUI_H: f32 = 184.0;
const CRT_X: f32 = 50.0;
const CRT_Y: f32 = 17.0;
const CRT_W: f32 = 118.0;
const CRT_H: f32 = 68.0;
const BUTTON_PARENT: i32 = 0;
const BUTTON_RESEARCH: i32 = 1;
const PARENT_BUTTON: [f32; 4] = [CRT_X + CRT_W - 52.0 - 2.0 - 42.0, CRT_Y + CRT_H + 3.0, 42.0, 12.0];
const RESEARCH_BUTTON: [f32; 4] = [CRT_X + CRT_W - 52.0, CRT_Y + CRT_H + 3.0, 52.0, 12.0];

pub fn container() -> ModContainer {
    // Players only: no hopper reaches the parts.
    ModContainer {
        slots: SLOTS.len(),
        faces: std::array::from_fn(|_| Vec::new()),
        inputs: Vec::new(),
        outputs: Vec::new(),
        menu: Some(MENU.to_owned()),
    }
}

/// Whether `stats` goes in slot `slot` (`RackBlockEntity.fits`): the slot's kind, and an era no newer.
pub fn fits(slot: usize, stats: &PartStats) -> bool {
    SLOTS.get(slot).is_some_and(|kind| *kind == stats.kind) && stats.era <= ERA
}

// --- heat (`HeatModel`) ------------------------------------------------------------------------------

pub mod heat {
    pub const PASSIVE: f32 = 0.5;
    pub const TIME_CONSTANT: f32 = 30.0;
    pub const THROTTLE_START: f32 = 70.0;
    pub const THROTTLE_END: f32 = 100.0;
    pub const THROTTLE_FLOOR: f32 = 0.25;
    pub const BIOME_SCALE: f32 = 25.0;

    /// One second of heating and cooling toward the equilibrium.
    pub fn step(temperature: f32, heat_per_second: f32, cooling: f32, ambient: f32) -> f32 {
        let target = equilibrium(heat_per_second, cooling, ambient);
        target + (temperature - target) * (-(PASSIVE + cooling) / TIME_CONSTANT).exp()
    }

    pub fn equilibrium(heat_per_second: f32, cooling: f32, ambient: f32) -> f32 {
        ambient + TIME_CONSTANT * heat_per_second / (PASSIVE + cooling)
    }

    /// Full speed to 70 C, then slower to a quarter at 100 C.
    pub fn throttle(temperature: f32) -> f32 {
        if temperature <= THROTTLE_START {
            1.0
        } else if temperature >= THROTTLE_END {
            THROTTLE_FLOOR
        } else {
            let t = (temperature - THROTTLE_START) / (THROTTLE_END - THROTTLE_START);
            1.0 - t * (1.0 - THROTTLE_FLOOR)
        }
    }
}

pub fn ambient(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> f32 {
    level
        .biome_at(host, pos)
        .and_then(|biome| level.biome_properties(host, &biome))
        .map_or(0.8, |biome| biome.temperature)
        * heat::BIOME_SCALE
}

// --- the cabinet's numbers ---------------------------------------------------------------------------

/// What the parts add up to (`RackBlockEntity.groupSpec`): CPUs run only as far as the RAM reaches.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spec {
    pub cpus: i32,
    pub running_cpus: i32,
    pub compute: f32,
    pub memory: i32,
    pub jobs: i32,
    pub storage_kb: i64,
    pub psu_fe_t: i32,
    pub cooling: f32,
    pub cpu_draw: f32,
    pub cpu_heat: f32,
    pub other_draw: f32,
    pub other_heat: f32,
}

pub fn spec(parts: &[Option<PartStats>]) -> Spec {
    let mut s = Spec::default();
    for (index, part) in parts.iter().enumerate() {
        let Some(p) = part.filter(|p| fits(index, p)) else {
            continue;
        };
        if p.kind == PartType::Cpu {
            s.cpus += 1;
            continue;
        }
        s.memory += p.memory;
        s.jobs += p.jobs;
        s.storage_kb += p.storage_kb;
        s.psu_fe_t += p.psu_fe_t;
        s.cooling += p.cooling;
        s.other_draw += p.draw_fe_t as f32;
        s.other_heat += p.heat;
    }
    for (index, part) in parts.iter().enumerate() {
        if s.running_cpus >= s.memory {
            break;
        }
        let Some(p) = part.filter(|p| fits(index, p) && p.kind == PartType::Cpu) else {
            continue;
        };
        s.running_cpus += 1;
        s.compute += p.compute as f32;
        s.cpu_draw += p.draw_fe_t as f32;
        s.cpu_heat += p.heat;
    }
    s
}

/// One tick's result for a cabinet with `spec` at `temperature`, paid `fraction` of its last demand
/// (`prepareTick` / `finishTick`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Run {
    pub throttle: f32,
    pub demand: i64,
    pub power: f32,
    pub compute: f32,
    pub heat: f32,
    pub cooling: f32,
    pub job_slots: i64,
}

pub fn run(spec: &Spec, temperature: f32, fraction: f32) -> Run {
    let throttle = heat::throttle(temperature);
    let raw = spec.cpu_draw * throttle + spec.other_draw;
    let psu = spec.psu_fe_t as f32;
    let demand = if psu <= 0.0 || raw <= 0.0 { 0 } else { raw.min(psu).ceil() as i64 };
    let power = if psu <= 0.0 {
        0.0
    } else if raw <= 0.0 {
        1.0
    } else {
        let cap = raw.min(psu);
        let budget = cap * if demand > 0 { fraction } else { 1.0 };
        (budget / raw).min(1.0)
    };
    let compute = spec.compute * throttle * power;
    Run {
        throttle,
        demand,
        power,
        compute,
        heat: (spec.cpu_heat * throttle + spec.other_heat) * power,
        cooling: spec.cooling * power,
        job_slots: if compute > 0.0 { 1 + spec.jobs as i64 } else { 0 },
    }
}

const KEY_TEMPERATURE: &str = "temperature";
const KEY_PLACED: &str = "placed_at";
const KEY_CLAIM: &str = "parent_claim";

/// The Terminal Cabinet's block entity, on its lower half.
pub struct RackPart;

#[mod_api::horizon_part]
impl BlockPart for RackPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for RackPart {
    /// Only the lower half holds the cabinet.
    fn stateful_block_entity(&self, _host: &dyn Host, event: &mut StatefulBlockEntityEvent<'_>) {
        event.stateful = true;
    }

    fn block_entity(&self, level: LevelSide, event: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        let level = match level {
            LevelSide::Server(level) | LevelSide::Client(level) => level,
        };
        (level.state_property(event.state, "half") != Some("upper")).then(Compound::new)
    }

    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let Some(level) = util::level_now(host) else {
            *event.reply = BlockEntityTickReply::Unchanged;
            return;
        };
        let pos = event.pos;
        if event.entity.items.len() != SLOTS.len() {
            event.entity.items.resize(SLOTS.len(), None);
        }
        let parts: Vec<Option<PartStats>> = event
            .entity
            .items
            .iter()
            .map(|stack| stack.as_ref().and_then(|s| content::part(&s.item().id(&*host))))
            .collect();
        let spec = spec(&parts);
        let game_time = level.game_time(&*host).unwrap_or(0);

        let mut saved = Saved::take(&mut event.entity.nbt);
        let mut temperature = saved.float(KEY_TEMPERATURE).unwrap_or_else(|| ambient(&*host, level, pos));
        let mut placed = saved.long(KEY_PLACED);
        if placed == 0 {
            placed = game_time.max(1);
            saved.set_long(KEY_PLACED, placed);
        }
        let claim = saved.long(KEY_CLAIM);

        let outcome = grid::take_outcome(level, pos);
        let fraction = outcome.map_or(0.0, |o| o.fraction);
        let run = run(&spec, temperature, fraction);
        if game_time % 20 == 0 {
            temperature = heat::step(temperature, run.heat, run.cooling, ambient(&*host, level, pos));
        }
        saved.set_float(KEY_TEMPERATURE, temperature);
        saved.put_back(&mut event.entity.nbt);
        let job_permille = crate::research::tick_job(host, level, pos, &mut event.entity.nbt);
        let (stored_kb, capacity_kb) =
            crate::data::totals(crate::data::cabinet_parts(&*host, &event.entity.items).into_iter());

        // Both halves show the cabinet's state: dark, running, or running hot.
        let status = if run.compute <= 0.0 {
            "off"
        } else if temperature > heat::THROTTLE_START {
            "hot"
        } else {
            "on"
        };
        if level.block_property(&*host, pos, "status").as_deref() != Some(status) {
            host.set_block_property(pos, "status", status);
            host.set_block_property(util::above(pos), "status", status);
        }

        let compute10 = (run.compute * 10.0).round() as i64;
        grid::report(level, pos, Snapshot::rack(run.demand, compute10, run.job_slots, placed, claim));
        // Every cabinet on a network is one compute unit (`TERMINALS`); RAM's job slots count while it has power.
        grid::report_rack(
            level,
            pos,
            grid::RackReport {
                compute: run.compute,
                jobs: if run.power > 0.0 { spec.jobs as i64 } else { 0 },
                placed,
                stored_kb,
                capacity_kb,
                ..Default::default()
            },
        );

        let net = outcome.map(|o| o.net).unwrap_or_default();
        let parent = outcome.is_some_and(|o| o.parent);
        let data = &mut event.entity.data;
        data.resize(20, 0);
        data[0] = compute10.min(32767) as i32;
        data[1] = run.demand.min(32767) as i32;
        data[2] = spec.psu_fe_t.min(32767);
        data[3] = (temperature * 10.0).round() as i32;
        data[4] = (run.throttle * 100.0).round() as i32;
        data[5] = (run.power * 100.0).round() as i32;
        data[6] = parent as i32;
        data[7] = net.racks.max(1) as i32;
        data[8] = net.sources as i32;
        data[9] = util::lo(net.compute10);
        data[10] = util::hi(net.compute10);
        data[11] = spec.running_cpus.min(63) * 64 + spec.cpus.min(63);
        data[12] = util::lo(stored_kb);
        data[13] = util::hi(stored_kb);
        data[14] = util::lo(spec.storage_kb);
        data[15] = util::hi(spec.storage_kb);
        data[16] = job_permille;
        data[17] = net.jobs_running.min(32767) as i32;
        data[18] = net.job_slots.max(if outcome.is_some() { 0 } else { 1 }) as i32;
        data[19] = net.machines as i32;
    }

    fn menu_button(&self, host: &mut dyn ServerHost, event: &mut MenuButtonEvent<'_>) {
        if event.context.id == BUTTON_RESEARCH {
            crate::research_screen::open_for(host, event.context.player, event.context.pos);
            return;
        }
        if event.context.id != BUTTON_PARENT {
            return;
        }
        let Some(level) = util::level_now(host) else {
            return;
        };
        let now = level.game_time(&*host).unwrap_or(0).max(1);
        let mut saved = Saved::take(&mut event.entity.nbt);
        saved.set_long(KEY_CLAIM, now);
        saved.put_back(&mut event.entity.nbt);
    }

    fn screen(&self, _host: &dyn Host, _event: &mut ScreenEvent<'_>) -> Option<Screen> {
        Some(Screen {
            width: GUI_W,
            height: GUI_H,
            slots: SLOT_XY.iter().map(|xy| Some(*xy)).collect(),
            inventory_y: GUI_H - 82.0,
            inventory_x: 8.0,
            own_labels: true,
            own_background: true,
            ..Default::default()
        })
    }

    fn screen_draw(&self, _host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
        draw(event);
    }

    fn screen_click(&self, _host: &dyn ClientHost, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
        let [x, y] = event.at;
        let hit = |[bx, by, bw, bh]: [f32; 4]| !event.right && x >= bx && x < bx + bw && y >= by && y < by + bh;
        if hit(RESEARCH_BUTTON) {
            return Some(BUTTON_RESEARCH);
        }
        let is_parent = slot(event.data, 6) == 1;
        (!is_parent && hit(PARENT_BUTTON)).then_some(BUTTON_PARENT)
    }
}

/// The cabinet's slots take only parts that fit them, one each.
pub struct RackMenuPart;

#[mod_api::horizon_part]
impl MenuPart for RackMenuPart {
    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container != MenuContainer::Main {
            return;
        }
        let fits = content::part(&event.stack.item().id(host)).is_some_and(|stats| fits(event.slot, &stats));
        event.may_place = event.may_place && fits;
        event.max_stack = 1;
    }
}

fn draw(event: &mut ScreenDrawEvent<'_>) {
    let [ox, oy] = event.origin;
    let data = event.data;
    let draw = &mut *event.draw;
    draw.sprite("juicetersgrid:gui/terminal_cabinet", [0.0, 0.0, GUI_W, GUI_H], [ox, oy, GUI_W, GUI_H], None);

    let compute = slot(data, 0) as i64;
    let demand = slot(data, 1);
    let psu = slot(data, 2);
    let temp = slot(data, 3) as i64;
    let throttle = slot(data, 4);
    let power = slot(data, 5);
    let parent = slot(data, 6) == 1;
    let racks = slot(data, 7);
    let gens = slot(data, 8);
    let net_compute = util::join(slot(data, 9), slot(data, 10));
    let cpu_running = slot(data, 11) / 64;
    let cpus = slot(data, 11) % 64;
    let stored_kb = util::join(slot(data, 12), slot(data, 13));
    let storage = util::join(slot(data, 14), slot(data, 15));
    let job = slot(data, 16);
    let jobs_running = slot(data, 17);
    let job_slots = slot(data, 18);
    let machines = slot(data, 19);

    let (state, state_color) = if psu <= 0 {
        ("NO PSU".to_owned(), crt::AMBER)
    } else if cpus == 0 {
        ("NO CPU".to_owned(), crt::AMBER)
    } else if cpu_running < cpus {
        let text = if cpu_running == 0 { "NO RAM".to_owned() } else { format!("RAM {cpu_running}/{cpus} CPU") };
        (text, crt::AMBER)
    } else if power == 0 {
        ("NO POWER".to_owned(), crt::RED)
    } else if power < 100 && demand > 0 {
        (format!("LOW POWER {power}%"), crt::AMBER)
    } else if job >= 0 {
        (format!("TRAINING {}%", job / 10), if throttle < 100 { crt::AMBER } else { crt::BRIGHT })
    } else if throttle < 100 {
        (format!("THROTTLED {throttle}%"), crt::AMBER)
    } else {
        ("RUNNING".to_owned(), crt::BRIGHT)
    };

    let x = ox + CRT_X + 3.0;
    let mut y = oy + CRT_Y + 3.0;
    util::crt_line(draw, &format!("> {state}"), [x, y], state_color);
    y += crt::LINE + 1.0;
    util::crt_line(draw, &format!("COMPUTE {} cyc/t", util::fixed1(compute)), [x, y], crt::GREEN);
    y += crt::LINE;
    let short = power < 100 && demand > 0;
    util::crt_line(
        draw,
        &format!("POWER   {demand}/{psu} FE/t {power}%"),
        [x, y],
        if short { crt::AMBER } else { crt::GREEN },
    );
    y += crt::LINE;
    util::crt_line(
        draw,
        &format!("TEMP    {} C", util::fixed1(temp)),
        [x, y],
        if temp > 700 { crt::AMBER } else { crt::GREEN },
    );
    y += crt::LINE;
    util::crt_line(draw, &format!("STORAGE {}", util::data_pair(stored_kb, storage)), [x, y], crt::GREEN);
    y += crt::LINE;
    let full = jobs_running >= job_slots && job_slots > 0;
    util::crt_line(
        draw,
        &format!("JOBS    {jobs_running}/{job_slots}"),
        [x, y],
        if full { crt::AMBER } else { crt::GREEN },
    );
    y += crt::LINE + 1.0;
    util::crt_line(
        draw,
        &format!("NET {racks}R {gens}P {machines}M  {} cyc/t", util::fixed1(net_compute)),
        [x, y],
        crt::DIM,
    );
    if parent {
        util::crt_line(draw, "* PARENT RACK", [x, oy + CRT_Y + CRT_H - 8.0], crt::BRIGHT);
    }

    if !parent {
        let [bx, by, bw, bh] = PARENT_BUTTON;
        let _ = draw.widget_button([ox + bx, oy + by, bw, bh], &Text::literal("Parent".to_owned()), true, false);
    }
    let [bx, by, bw, bh] = RESEARCH_BUTTON;
    let _ = draw.widget_button([ox + bx, oy + by, bw, bh], &Text::literal("Research".to_owned()), true, false);

    draw.text("Terminal Cabinet", [ox + 8.0, oy + 5.0], crt::LABEL, false);
    draw.text("Inventory", [ox + 8.0, oy + GUI_H - 94.0], crt::LABEL, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(ids: &[Option<&str>]) -> Vec<Option<PartStats>> {
        ids.iter().map(|id| id.and_then(|id| content::part(&format!("juicetersgrid:{id}")))).collect()
    }

    #[test]
    fn a_starter_cabinet_runs_one_cpu_per_memory() {
        let s = spec(&parts(&[
            Some("cpu_8bit"),
            Some("cpu_8bit"),
            Some("core_memory"),
            None,
            Some("tape_drive"),
            Some("bench_psu"),
            Some("desk_fan"),
            None,
        ]));
        assert_eq!((s.cpus, s.running_cpus), (2, 1));
        assert_eq!(s.compute, 8.0);
        assert_eq!(s.psu_fe_t, 32);
        let r = run(&s, 20.0, 1.0);
        // 8 (CPU) + 1 (RAM) + 1 (tape) + 1 (fan) FE/t.
        assert_eq!(r.demand, 11);
        assert_eq!(r.compute, 8.0);
        let half = run(&s, 20.0, 0.5);
        assert!((half.compute - 4.0).abs() < 1e-4);
    }

    #[test]
    fn parts_out_of_their_slot_or_era_do_nothing() {
        let s = spec(&parts(&[Some("core_memory"), Some("cpu_32bit"), None, None, None, None, None, None]));
        assert_eq!(s, Spec::default());
    }

    #[test]
    fn heat_throttles_between_70_and_100() {
        assert_eq!(heat::throttle(70.0), 1.0);
        assert!((heat::throttle(85.0) - 0.625).abs() < 1e-6);
        assert_eq!(heat::throttle(120.0), 0.25);
        let warm = heat::step(20.0, 1.0, 1.0, 20.0);
        assert!(warm > 20.0 && warm < heat::equilibrium(1.0, 1.0, 20.0));
    }
}
