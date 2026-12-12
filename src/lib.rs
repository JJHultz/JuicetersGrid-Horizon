//! JuicetersGrid for Horizon, milestone 1: "Foundation".
//!
//! The blocks, items, art, names, recipes and loot are the `assets/` and `data/` beside `src/` (generated
//! from the NeoForge mod by `tools/gen_content.py`). The code here is what those can't say:
//!
//! - [`power`]: the Combustion Generator, Solar Array, Geothermal Tap, Battery Bank, Fuel Cell and GE
//!   Bridge, each a ticking block entity with a buffer, a status and a screen;
//! - [`rack`]: the Terminal Cabinet, its eight part slots, compute, power draw, heat and throttle;
//! - [`grid`]: rack networks joined by PoE Cable, and the power they share each tick;
//! - [`blocks`]: facing on placement, the two-block-tall racks, part tooltips and slot rules.

mod blocks;
mod content;
mod grid;
mod power;
mod rack;
mod util;

use mod_api::{
    self, BlockDropsEvent, Command, CommandArgumentValue, Flow, Hooks, HostSide, LevelHost, LevelTickPostEvent,
    RegisterCommandsEvent, Registrar, RegistrationContext, RunModCommandEvent, ServerHost, Text,
    WorldLifecycleEvent,
};

use crate::power::{PowerKind, PowerPart};

/// Machines that join networks but don't work until a later milestone.
const LATER_MACHINES: [&str; 6] =
    ["chip_fabricator", "material_digitizer", "storage_terminal", "decompiler", "io_port", "nano_fabricator"];

#[derive(Default)]
struct Mod;

fn id(path: &str) -> String {
    format!("{}:{path}", util::MOD)
}

#[mod_api::horizon_mod]
impl Hooks for Mod {
    fn register(&self, registrar: &mut dyn Registrar, context: &RegistrationContext) {
        let mut network = grid::NetworkBlocks::default();

        // The power blocks: a container for their menu, an FE buffer other mods' cables see, and the part
        // that ticks them.
        for kind in PowerKind::ALL {
            let block = registrar.block_key(&id(kind.block()));
            registrar.block_container(&block, kind.container());
            registrar.block_energy(&block, kind.energy_buffer());
            registrar.block_part(block, blocks::FacingPart);
            let entity = registrar.block_entity_type(kind.block()).blocks(&[kind.block()]).build();
            if let Err(error) = registrar.block_entity_part(&entity, PowerPart { kind }) {
                context.refuse(&error.to_string());
            }
            network.members.insert(block, false);
        }
        registrar.menu_part("juicetersgrid:combustion_generator", blocks::FuelMenuPart);
        registrar.menu_part("juicetersgrid:power_block", blocks::ReadoutMenuPart);

        // The Terminal Cabinet: two blocks tall, its block entity on the lower half.
        let cabinet = registrar.block_key(&id(rack::BLOCK));
        registrar.block_container(&cabinet, rack::container());
        registrar.block_part(cabinet, blocks::TallPart);
        let entity = registrar.block_entity_type(rack::BLOCK).blocks(&[rack::BLOCK]).build();
        if let Err(error) = registrar.block_entity_part(&entity, rack::RackPart) {
            context.refuse(&error.to_string());
        }
        registrar.menu_part(rack::MENU, rack::RackMenuPart);
        let cabinet_item = registrar.item_key(&id(rack::BLOCK));
        registrar.item_part(cabinet_item, blocks::TallItemPart);
        network.members.insert(cabinet, false);

        // The Server Rack: placeable and two blocks tall, working from a later milestone.
        let server_rack = registrar.block_key(&id("server_rack"));
        registrar.block_part(server_rack, blocks::TallPart);
        let server_rack_item = registrar.item_key(&id("server_rack"));
        registrar.item_part(server_rack_item, blocks::TallItemPart);
        network.members.insert(server_rack, false);

        for machine in LATER_MACHINES {
            let block = registrar.block_key(&id(machine));
            registrar.block_part(block, blocks::FacingPart);
            network.members.insert(block, true);
        }

        network.cable = Some(registrar.block_key(&id("poe_cable")));
        grid::set_network_blocks(network);

        for (name, _) in content::PARTS {
            let item = registrar.item_key(&id(name));
            registrar.item_part(item, blocks::PartTooltip);
        }
    }

    /// The end of a level's tick: every network's power, paid once.
    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = host else {
            return;
        };
        if !event.level.in_place(host) {
            return;
        }
        power::learn_fuels(&*host);
        grid::solve(host, event.level);
    }

    /// A two-tall rack drops once, from its lower half: its upper half drops nothing (the loot tables can't
    /// say so with a `half` condition on this build).
    fn block_drops(&self, level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) -> Flow {
        let tall = matches!(
            level.state_block(event.state),
            Some("juicetersgrid:terminal_cabinet" | "juicetersgrid:server_rack")
        );
        if tall && level.state_property(event.state, "half") == Some("upper") {
            event.drops.clear();
        }
        Flow::Continue
    }

    /// A world opening or closing: networks start over, and the generators learn again what burns.
    fn world_lifecycle(&self, _host: &mut dyn ServerHost, _event: &mut WorldLifecycleEvent<'_>) {
        grid::clear();
        power::forget_fuels();
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        event.commands.push(Command::op("jg info <pos:block_pos>", 2));
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        let literals: Vec<&str> = event.command.literals.iter().map(String::as_str).collect();
        let pos = match event.command.argument("pos") {
            Some(CommandArgumentValue::BlockPos(pos)) => Some(*pos),
            _ => None,
        };
        let line = match (literals.as_slice(), pos) {
            (["jg", "info"], Some(pos)) => info_line(host, pos),
            _ => return Flow::Continue,
        };
        let _ = host.commands().feedback(Text::literal(line));
        Flow::Cancel
    }
}

/// `/jg info <pos>`: what a JuicetersGrid block there holds, and the numbers its screen shows.
fn info_line(host: &mut dyn ServerHost, pos: [i32; 3]) -> String {
    let Some(level) = util::level_now(host) else {
        return "No level.".to_owned();
    };
    let Some(block) = level.block(&*host, pos).map(|b| b.id(&*host)) else {
        return "Nothing loaded there.".to_owned();
    };
    let Some(entity) = host.block_entity(level, pos) else {
        return format!("{block}: no block entity.");
    };
    let data = entity.data_slots(&*host).unwrap_or_default();
    let mut nbt = entity.data(&*host).unwrap_or_default();
    let saved = util::Saved::take(&mut nbt);
    let mut fields = Vec::new();
    if saved.has("energy") {
        fields.push(format!("energy={} FE", saved.int("energy")));
    }
    if let Some(t) = saved.float("temperature") {
        fields.push(format!("temperature={t:.1} C"));
    }
    if saved.has("burn_time") {
        fields.push(format!("burn_time={}", saved.int("burn_time")));
    }
    format!("{block} at {pos:?}: {} | screen data {data:?}", fields.join(", "))
}
