//! JuicetersGrid for Horizon: the foundation, Server Racks, research and fabrication, and the first line of gear.
//!
//! The blocks, items, art, names, recipes and loot are the `assets/` and `data/` beside `src/` (generated
//! from the NeoForge mod by `tools/gen_content.py`). The code here is what those can't say:
//!
//! - [`power`]: the Combustion Generator, Solar Array, Geothermal Tap, Battery Bank, Fuel Cell and GE
//!   Bridge, each a ticking block entity with a buffer, a status and a screen;
//! - [`rack`]: the Terminal Cabinet, its eight part slots, compute, power draw, heat and throttle;
//! - [`server_rack`], [`modules`], [`rack_screen`], [`rack_commands`]: the Server Rack, its ten U of rack modules,
//!   their screens and panels, and the `/jg rack` commands;
//! - [`grid`]: rack networks joined by PoE Cable, the power they share each tick, compute units and switches;
//! - [`data`], [`research`], [`research_tree`], [`research_screen`], [`sniffer`]: data on drives, the research trees and
//!   their screen, the locked recipes, and the Packet Sniffer;
//! - [`fabricator`]: the Chip and Nano Fabricators;
//! - [`printer`], [`print_shapes`]: the Laser Printer, which makes new gear and keycaps;
//! - [`gear`], [`gear_item`], [`gear_model`], [`gear_panel`], [`patch_bay`]: what every line of gear shares, its settings
//!   screen, and the bench that upgrades, patches, charges and repairs it (see `docs/GEAR.md`);
//! - [`switchblade`], [`detached`]: the Switchblade line;
//! - [`microkernel`]: the Microkernel line;
//! - [`patch_cable`]: the Patch Cable line, and the cables drawn in the world;
//! - [`num_pad`], [`num_pad_panel`]: the Num Pad line: its keycaps, and their page of the Gear Panel;
//! - [`safe_boots`]: the Safe Boots line: the wearer's moves, and what protects them;
//! - [`blocks`]: facing on placement, the two-block-tall racks, part tooltips and slot rules.

mod blocks;
mod content;
mod data;
mod detached;
mod fabricator;
mod gear;
mod gear_item;
mod gear_model;
mod gear_panel;
mod grid;
mod json;
mod microkernel;
mod modules;
mod num_pad;
mod num_pad_panel;
mod patch_bay;
mod patch_cable;
mod power;
mod print_shapes;
mod printer;
mod rack;
mod rack_commands;
mod rack_screen;
mod research;
mod research_screen;
mod research_tree;
mod safe_boots;
mod server_rack;
mod sniffer;
mod switchblade;
mod util;

use mod_api::{
    GuiLayerPostEvent, ScreenKeyPressedPreEvent,
    self, BlockDropsEvent, Command, CommandArgumentValue, CommandSource, Flow, Hooks, HostSide, LevelHost, LevelTickPostEvent,
    ClientHost, ClientTickPostEvent, ComponentTypesEvent, CraftingRecipeChoiceEvent, ItemCraftedEvent, LoopContext, PlayerLoggedInEvent,
    LivingEntityUseItemFinishEvent, LivingEntityUseItemStartEvent, PlayerContainerCloseEvent, PlayerContainerOpenEvent,
    PlayerSaveToFileEvent, RegisterCommandsEvent, RegisterParticleProvidersEvent, Registrar, ScreenMouseButtonPressedPreEvent,
    ScreenMouseButtonReleasedPreEvent, ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent, ScreenRenderPostEvent,
    RegistrationContext, RunModCommandEvent, ServerHost, Text, WorldLifecycleEvent,
    AttackEntityEvent, BreakBlockEvent, GetEnchantmentLevelEvent, ItemAttributeModifierEvent, ItemModelRangePropertyEvent,
    LevelRandomHost, LivingDeathEvent, LivingIncomingDamageEvent, PlayerBreakSpeedEvent, PlayerDestroyedBlockEvent,
    RegisterRangeSelectItemModelPropertyEvent, RegisterSpecialModelRendererEvent, SweepAttackEvent,
    EntityJoinLevelEvent, LivingSpeedEvent, MovementInputEvent, PlayerTickPostEvent,
    Host, InteractionResult, LeftClickEmptyEvent, LivingChangeTargetEvent, RightClickBlockEvent, SubmitCustomGeometryEvent,
};

use crate::power::{PowerKind, PowerPart};

/// Machines that join networks but don't work until a later milestone.
const LATER_MACHINES: [&str; 4] = ["material_digitizer", "storage_terminal", "decompiler", "io_port"];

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
        registrar.block_part(cabinet, sniffer::UploadPart);
        registrar.menu_part(rack::MENU, rack::RackMenuPart);
        let cabinet_item = registrar.item_key(&id(rack::BLOCK));
        registrar.item_part(cabinet_item, blocks::TallItemPart);
        network.members.insert(cabinet, false);

        // The Server Rack: two blocks tall, modules slid into its front, its block entity on the lower half.
        let server_rack = registrar.block_key(&id(server_rack::BLOCK));
        registrar.block_container(&server_rack, server_rack::container());
        // Its own use answers first: modules in, modules out, a module's screen.
        registrar.block_part(server_rack, server_rack::ServerRackBlock);
        registrar.block_part(server_rack, sniffer::UploadPart);
        registrar.block_part(server_rack, blocks::TallPart);
        let entity = registrar.block_entity_type(server_rack::BLOCK).blocks(&[server_rack::BLOCK]).build();
        if let Err(error) = registrar.block_entity_part(&entity, server_rack::ServerRackPart) {
            context.refuse(&error.to_string());
        }
        registrar.menu_part(server_rack::MENU, blocks::ReadoutMenuPart);
        let server_rack_item = registrar.item_key(&id(server_rack::BLOCK));
        registrar.item_part(server_rack_item, blocks::TallItemPart);
        network.members.insert(server_rack, false);
        let mut module_items = Vec::new();
        for kind in &modules::KINDS {
            let item = registrar.item_key(&id(kind.id));
            registrar.item_part(item, server_rack::ModuleTooltip);
            module_items.push(item);
        }

        // The Chip and Nano Fabricators: four slots hoppers reach, a menu, and the part that runs them.
        for tier in [fabricator::CHIP, fabricator::NANO] {
            let name = fabricator::block(tier);
            let block = registrar.block_key(&id(name));
            registrar.block_container(&block, fabricator::container(tier));
            registrar.block_part(block, blocks::FacingPart);
            let entity = registrar.block_entity_type(name).blocks(&[name]).build();
            if let Err(error) = registrar.block_entity_part(&entity, fabricator::FabricatorPart { tier }) {
                context.refuse(&error.to_string());
            }
            registrar.menu_part(&fabricator::menu(tier), fabricator::FabricatorMenuPart { tier });
            network.members.insert(block, true);
        }
        fabricator::register(registrar);

        // The Laser Printer: two blocks tall, four slots hoppers reach, its block entity on the lower half.
        let laser = registrar.block_key(&id(printer::BLOCK));
        registrar.block_container(&laser, printer::container());
        registrar.block_part(laser, blocks::TallPart);
        let entity = registrar.block_entity_type(printer::BLOCK).blocks(&[printer::BLOCK]).build();
        if let Err(error) = registrar.block_entity_part(&entity, printer::PrinterPart) {
            context.refuse(&error.to_string());
        }
        registrar.menu_part(printer::MENU, printer::PrinterMenuPart);
        let laser_item = registrar.item_key(&id(printer::BLOCK));
        registrar.item_part(laser_item, blocks::TallItemPart);
        printer::register(registrar);
        network.members.insert(laser, true);

        // The Patch Bay: a slot for the gear, a slot for a spare part, and the part that charges and repairs.
        let bay = registrar.block_key(&id(patch_bay::BLOCK));
        registrar.block_container(&bay, patch_bay::container());
        registrar.block_part(bay, blocks::FacingPart);
        let entity = registrar.block_entity_type(patch_bay::BLOCK).blocks(&[patch_bay::BLOCK]).build();
        if let Err(error) = registrar.block_entity_part(&entity, patch_bay::PatchBayPart) {
            context.refuse(&error.to_string());
        }
        registrar.menu_part(patch_bay::MENU, patch_bay::PatchBayMenuPart);
        patch_bay::register(registrar);
        network.members.insert(bay, true);

        blocks::set_machines(network.members.keys().copied().collect());
        for machine in LATER_MACHINES {
            let block = registrar.block_key(&id(machine));
            registrar.block_part(block, blocks::FacingPart);
            network.members.insert(block, true);
        }

        network.cable = Some(registrar.block_key(&id("poe_cable")));
        grid::set_network_blocks(network);

        let mut part_items = Vec::new();
        for (name, _) in content::PARTS {
            let item = registrar.item_key(&id(name));
            registrar.item_part(item, blocks::PartTooltip);
            part_items.push(item);
        }
        // Research-locked recipes: a crafting kind that matches them, knowing every item they name.
        let items = research_tree::RECIPE_ITEMS.iter().map(|id| ((*id).to_owned(), registrar.item_key(id))).collect();
        registrar.register_crafting_recipe_serializer("researched_shaped", research::ResearchedShaped { items });
        let placeholder = registrar.item_key(&id("locked_recipe"));
        registrar.register_crafting_recipe_serializer("research_lock", research::ResearchLock { placeholder });
        registrar.item_part(placeholder, research::LockedRecipeItem);

        // The Packet Sniffer and Deep Packet Inspector, and the bits they pull in.
        for (name, spec) in sniffer::SNIFFERS {
            let item = registrar.item_key(&id(name));
            registrar.item_part(item, sniffer::SnifferItem { spec });
        }
        sniffer::set_particle_key(registrar.particle_key(sniffer::PARTICLE));
        research_screen::register(registrar);
        gear_item::register(registrar);
        switchblade::register(registrar);
        microkernel::register(registrar);
        patch_cable::register(registrar);
        num_pad::register(registrar);

        server_rack::set_keys(server_rack::Keys {
            parts: part_items,
            modules: module_items,
            display: registrar.block_key(&id("rack_module")),
            highlight: registrar.block_key(&id("rack_highlight")),
        });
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
        research::tick(host);
        grid::solve(host, event.level);
        let now = event.level.game_time(&*host).unwrap_or(0);
        research_screen::tick(host, now);
        gear_item::tick(host, event.level);
    }

    // --- gear (docs/GEAR.md) ---

    fn item_attribute_modifier(&self, event: &mut ItemAttributeModifierEvent<'_>) {
        gear_item::attributes(event);
    }

    fn get_enchantment_level(&self, event: &mut GetEnchantmentLevelEvent<'_>) {
        gear_item::enchantments(event);
    }

    fn player_break_speed(&self, host: HostSide, event: &mut PlayerBreakSpeedEvent) -> Flow {
        gear_item::dig_speed(host, event);
        Flow::Continue
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
        gear_item::break_block(host, event)
    }

    fn player_destroyed_block(&self, host: &mut dyn ServerHost, event: &mut PlayerDestroyedBlockEvent) {
        gear_item::destroyed(host, event);
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut AttackEntityEvent<'_>) -> Flow {
        gear_item::attack_entity(host, event);
        Flow::Continue
    }

    fn sweep_attack(&self, host: HostSide, event: &mut SweepAttackEvent<'_>) -> Flow {
        switchblade::sweep_attack(host, event);
        Flow::Continue
    }

    fn living_incoming_damage(&self, _level: &mut dyn LevelRandomHost, event: &mut LivingIncomingDamageEvent<'_>) -> Flow {
        if num_pad::shielded(event) || safe_boots::incoming_damage(event) == Flow::Cancel {
            return Flow::Cancel;
        }
        gear_item::incoming_damage(event);
        Flow::Continue
    }

    /// Dark Fiber: a mob it hit can't find its player.
    fn living_change_target(&self, host: &dyn Host, event: &mut LivingChangeTargetEvent<'_>) -> Flow {
        if num_pad::change_target(event) == Flow::Cancel {
            return Flow::Cancel;
        }
        patch_cable::change_target(host, event)
    }

    fn entity_join_level(&self, host: &mut dyn ServerHost, event: &mut EntityJoinLevelEvent<'_>) -> Flow {
        num_pad::joined(&*host, event)
    }

    /// A click that opens a machine is done with: it doesn't also put on the boots in your hand.
    fn right_click_block(&self, host: HostSide, event: &mut RightClickBlockEvent<'_>) -> Flow {
        match host {
            HostSide::Client(host) if blocks::opens(host, event.click) => {
                *event.cancellation_result = InteractionResult::Success;
                Flow::Cancel
            }
            _ => Flow::Continue,
        }
    }

    fn submit_custom_geometry(&self, host: &dyn ClientHost, event: &mut SubmitCustomGeometryEvent<'_>) {
        patch_cable::draw(host, event);
        printer::glow(event);
    }

    fn left_click_empty(&self, host: &mut dyn ClientHost, _event: &mut LeftClickEmptyEvent) {
        gear_item::swung(&*host);
    }

    fn living_death(&self, host: &mut dyn ServerHost, event: &mut LivingDeathEvent<'_>) -> Flow {
        if safe_boots::dying(host, event) == Flow::Cancel {
            return Flow::Cancel;
        }
        gear_item::died(host, event);
        num_pad::killed(host, event);
        Flow::Continue
    }

    fn movement_input(&self, _host: &dyn ClientHost, event: &mut MovementInputEvent) {
        safe_boots::input(event);
    }

    fn living_speed(&self, _context: &dyn LoopContext, event: &mut LivingSpeedEvent<'_>) {
        safe_boots::speed(event);
    }

    fn player_tick_post(&self, host: HostSide, event: &mut PlayerTickPostEvent) {
        match host {
            HostSide::Server(host) => {
                safe_boots::server_tick(host, event.player);
                num_pad::server_tick(host, event.player);
            }
            HostSide::Client(host) if host.local_player() == Some(event.player) => safe_boots::client_tick(host, event.player),
            HostSide::Client(_) => {}
        }
    }

    fn register_special_model_renderer(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterSpecialModelRendererEvent<'_>,
    ) {
        event.renderers.register(gear_model::SWITCHBLADE.into(), std::sync::Arc::new(gear_model::SwitchbladeRenderer));
        event.renderers.register(gear_model::BODY.into(), std::sync::Arc::new(gear_model::BodyRenderer));
        event.renderers.register(gear_model::MICROKERNEL.into(), std::sync::Arc::new(gear_model::MicrokernelRenderer));
    }

    fn register_range_select_item_model_property(
        &self,
        _context: &RegistrationContext,
        event: &mut RegisterRangeSelectItemModelPropertyEvent<'_>,
    ) {
        event.properties.push(gear_model::PROPERTY.into());
    }

    fn item_model_range_property(&self, host: &dyn ClientHost, event: &mut ItemModelRangePropertyEvent<'_>) {
        gear_model::property(host, event);
    }

    /// A grid holding a research-locked recipe: the recipe for a player who has the research, else the lock.
    fn crafting_recipe_choice(&self, context: &dyn LoopContext, event: &mut CraftingRecipeChoiceEvent<'_>) {
        research::choose(context.side(), event);
    }

    fn item_crafted(&self, host: &mut dyn ServerHost, event: &mut ItemCraftedEvent<'_>) {
        if event.recipe == research::LOCK_RECIPE {
            research::took_locked(host, event.player, event.inputs);
        }
    }

    fn player_container_open(&self, _host: &mut dyn ServerHost, event: &mut PlayerContainerOpenEvent<'_>) {
        sniffer::menu_opened(event.player);
    }

    fn player_container_close(&self, _host: &mut dyn ServerHost, event: &mut PlayerContainerCloseEvent<'_>) {
        sniffer::menu_closed(event.player);
    }

    /// The research screen (the mod's own screen): drawn over the world, its input taken here.
    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        research_screen::render(host, event);
        gear_panel::render(host, event);
    }

    fn screen_mouse_button_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
        match gear_panel::mouse_pressed(host, event) {
            Flow::Continue => research_screen::mouse_pressed(host, event),
            flow => flow,
        }
    }

    fn screen_key_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
        gear_panel::key_pressed(host, event)
    }

    /// Gear's heat, under the crosshair.
    fn gui_layer_post(&self, host: &dyn ClientHost, event: &mut GuiLayerPostEvent<'_>) {
        gear_panel::hud(host, event);
        num_pad::hud(host, event);
    }

    fn screen_mouse_button_released_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        research_screen::mouse_released(host, event)
    }

    fn screen_mouse_dragged_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseDraggedPreEvent<'_>) -> Flow {
        research_screen::mouse_dragged(host, event)
    }

    fn screen_mouse_scrolled_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseScrolledPreEvent<'_>) -> Flow {
        research_screen::mouse_scrolled(host, event)
    }

    /// A sniffer's hold-to-scan starts, unless the click opened a menu.
    fn living_entity_use_item_start(&self, host: HostSide, event: &mut LivingEntityUseItemStartEvent<'_>) -> Flow {
        match host {
            HostSide::Server(host) if !sniffer::start_scan(&*host, event.stack) => Flow::Cancel,
            _ => Flow::Continue,
        }
    }

    /// A sniffer's hold-to-scan ends: its scan counts.
    fn living_entity_use_item_finish(&self, host: HostSide, event: &mut LivingEntityUseItemFinishEvent<'_>) {
        if let HostSide::Server(host) = host {
            sniffer::finish_scan(host, event);
        }
    }

    fn register_particle_providers(&self, _context: &RegistrationContext, event: &mut RegisterParticleProvidersEvent<'_>) {
        event.providers.register(sniffer::PARTICLE.to_owned(), std::sync::Arc::new(sniffer::DataBit));
    }

    /// The Java mod's item components this port uses, and what gear remembers.
    fn component_types(&self, _context: &RegistrationContext, event: &mut ComponentTypesEvent<'_>) {
        event.types.push(data::STORED_KB.to_owned());
        event.types.push(gear::GEAR.to_owned());
        event.types.push(num_pad::USES.to_owned());
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, event: &mut PlayerLoggedInEvent<'_>) {
        research::player_joined(host, event.player);
    }

    fn player_save_to_file(&self, host: &mut dyn ServerHost, event: &mut PlayerSaveToFileEvent<'_>) {
        research::player_saved(host, event.player);
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        research::client_tick(host);
        research_screen::client_tick(host);
        gear_item::client_tick(host);
        num_pad::client_tick(host);
        gear_panel::client_tick(host);
    }

    /// A two-tall rack drops once, from its lower half: its upper half drops nothing (the loot tables can't
    /// say so with a `half` condition on this build).
    fn block_drops(&self, level: &dyn LevelHost, event: &mut BlockDropsEvent<'_>) -> Flow {
        let tall = matches!(
            level.state_block(event.state),
            Some("juicetersgrid:terminal_cabinet" | "juicetersgrid:server_rack" | "juicetersgrid:laser_printer")
        );
        if tall && level.state_property(event.state, "half") == Some("upper") {
            event.drops.clear();
        }
        microkernel::drops(level, event);
        Flow::Continue
    }

    /// A world opening or closing: networks start over, and the generators learn again what burns.
    fn world_lifecycle(&self, _host: &mut dyn ServerHost, _event: &mut WorldLifecycleEvent<'_>) {
        grid::clear();
        power::forget_fuels();
        research::forget_all();
        sniffer::forget_menus();
        research_screen::forget_all();
        gear_item::forget_all();
    }

    fn register_commands(&self, _host: &mut dyn ServerHost, event: &mut RegisterCommandsEvent<'_>) {
        event.commands.push(Command::op("jg info <pos:block_pos>", 2));
        event.commands.extend(rack_commands::usages());
        event.commands.extend(research::usages());
        event.commands.extend(sniffer::usages());
        event.commands.extend(gear_item::usages());
    }

    fn run_mod_command(&self, host: &mut dyn ServerHost, event: &mut RunModCommandEvent<'_>) -> Flow {
        let literals: Vec<&str> = event.command.literals.iter().map(String::as_str).collect();
        let block_pos = |name: &str| match event.command.argument(name) {
            Some(CommandArgumentValue::BlockPos(pos)) => Some(*pos),
            _ => None,
        };
        let integer = |name: &str| match event.command.argument(name) {
            Some(CommandArgumentValue::Integer(v)) => Some(*v),
            _ => None,
        };
        let word = |name: &str| match event.command.argument(name) {
            Some(CommandArgumentValue::String(v)) => Some(v.clone()),
            _ => None,
        };
        let pos = block_pos("pos");
        if let (["jg", "info"], Some(pos)) = (literals.as_slice(), pos) {
            let line = info_line(host, pos);
            let _ = host.commands().feedback(Text::literal(line));
            return Flow::Cancel;
        }
        let args = rack_commands::Args {
            pos,
            target: block_pos("target"),
            u: integer("u"),
            fe: integer("fe"),
            celsius: match event.command.argument("celsius") {
                Some(CommandArgumentValue::Number(v)) => Some(*v),
                _ => None,
            },
            kit: word("kit"),
            era: word("era"),
            level: word("level"),
            state: word("state"),
            role: word("role"),
            preset: word("preset"),
        };
        let player = match event.source {
            CommandSource::Player { player, .. } => Some(*player),
            _ => None,
        };
        let node = word("node");
        let player_name = word("player");
        let research_args = research::Args {
            node: node.as_deref(),
            player_name: player_name.as_deref(),
            pos,
            kb: integer("kb").map(i64::from),
            source: player.map(|p| p.uuid()),
        };
        let (kit, key) = (word("kit"), word("key"));
        if let Some(text) = gear_item::run(host, &literals, kit.as_deref(), key.as_deref(), integer("value"), player) {
            let _ = host.commands().feedback(text);
            return Flow::Cancel;
        }
        let sniffed = sniffer::run(host, &literals, integer("kb").map(i64::from), player.map(|p| p.uuid()));
        if let Some(text) = sniffed.or_else(|| research::run(host, &literals, &research_args)) {
            let _ = host.commands().feedback(text);
            return Flow::Cancel;
        }
        let Some(text) = rack_commands::run(host, &literals, &args, player) else {
            return Flow::Continue;
        };
        let _ = host.commands().feedback(text);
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
