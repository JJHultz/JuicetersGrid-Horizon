//! How the mod's blocks sit in the world: facing the player who placed them, the two-block-tall racks,
//! and the item side of things (part tooltips, what slots take).

use std::sync::OnceLock;

use mod_api::{
    BlockClick, BlockKey, BlockPart, BlockUpdateFlags, ClientHost, Host, InteractionResult, ItemPart, LevelHost, LevelTicksHost,
    MenuContainer, MenuPart, MenuSlotRulesEvent, OnBlockPlacedByEvent, OnDestroyedByPlayerEvent, PistonPushReactionEvent, PushReaction,
    ServerHost, StateForPlacementEvent, Text, TooltipEvent, UpdateShapeEvent, UseWithoutItemEvent,
};

use crate::content;
use crate::util;

/// A machine that faces the player who placed it.
pub struct FacingPart;

#[mod_api::horizon_part]
impl BlockPart for FacingPart {
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<mod_api::BlockState>> {
        let facing = util::facing_toward_placer(event.context.yaw);
        Some(Some(level.state_with_property(event.state, "facing", facing).unwrap_or(event.state)))
    }

    /// A machine with a block entity opens its screen.
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        open_menu_at(host, event.click.player, event.click.pos)
    }

    fn piston_push_reaction(&self, _event: &mut PistonPushReactionEvent) -> Option<PushReaction> {
        Some(PushReaction::Immoveable)
    }
}

/// Opens the menu of the block entity at `pos` for `player` (a declared container's menu doesn't open on
/// its own when the block is used).
fn open_menu_at(host: &mut dyn ServerHost, player: u128, pos: [i32; 3]) -> Option<InteractionResult> {
    let level = util::level_now(host)?;
    let entity = host.block_entity(level, pos)?;
    let player = host.player(player)?;
    match player.open_menu(host, entity) {
        Ok(true) => Some(InteractionResult::Success),
        _ => None,
    }
}

/// The machines that open a screen when they're used.
static MACHINES: OnceLock<Vec<BlockKey>> = OnceLock::new();

pub fn set_machines(blocks: Vec<BlockKey>) {
    let _ = MACHINES.set(blocks);
}

/// On the client: whether this click opens one of them. Only the server runs their use, so the game's client takes the
/// click for unused and uses the held item as well (boots are put on, food is eaten) unless it's told otherwise.
pub fn opens(host: &dyn ClientHost, click: &BlockClick<'_>) -> bool {
    let Some(me) = host.local_player().map(|p| p.entity()) else {
        return false;
    };
    let block = me.level(host).and_then(|level| level.block(host, click.pos));
    click.stack.is_some()
        && me.is_shift_key_down(host) != Some(true)
        && block.is_some_and(|block| MACHINES.get().is_some_and(|m| m.contains(&block)))
}

/// A two-block-tall rack (`RackBlock`): placed only with room above, its upper half added after it, and
/// both halves gone when either goes, as a door's are.
pub struct TallPart;

fn is_air(level: &dyn LevelHost, state: mod_api::BlockState) -> bool {
    matches!(level.state_block(state), Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air"))
}

fn replaceable(level: &dyn LevelHost, pos: [i32; 3]) -> bool {
    let Some(state) = level.block_state(pos) else {
        return false;
    };
    is_air(level, state) || level.block_in_tag(state.block(), "minecraft:replaceable").unwrap_or(false)
}

#[mod_api::horizon_part]
impl BlockPart for TallPart {
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<mod_api::BlockState>> {
        let pos = event.context.pos;
        let up = [pos.x, pos.y + 1, pos.z];
        if up[1] >= level.min_y() + level.height() || !replaceable(level, up) {
            return Some(None);
        }
        let facing = util::facing_toward_placer(event.context.yaw);
        let state = level.state_with_property(event.state, "facing", facing).unwrap_or(event.state);
        Some(level.state_with_property(state, "half", "lower"))
    }

    /// A half whose other half went turns to air, and so breaks (with its drop, from the lower half).
    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<mod_api::BlockState> {
        let half = level.state_property(event.state, "half")?;
        let partner = match (half, event.direction) {
            ("lower", mod_api::Direction::Up) => "upper",
            ("upper", mod_api::Direction::Down) => "lower",
            _ => return None,
        };
        let same_block = event.neighbour.block() == event.state.block();
        if same_block && level.state_property(event.neighbour, "half") == Some(partner) {
            return None;
        }
        level.block_state_id("minecraft:air")
    }

    /// A player breaking the upper half breaks the lower half, which holds the drop and the parts: as a
    /// player's own break, with their tool, so it drops what it would have (nothing in creative). Left
    /// to the neighbour update, the lower half would go without its loot.
    fn on_destroyed_by_player(
        &self,
        host: &mut dyn ServerHost,
        event: &mut OnDestroyedByPlayerEvent<'_>,
    ) -> Option<bool> {
        let level = util::level_now(host)?;
        if level.block_property(&*host, event.pos, "half").as_deref() != Some("upper") {
            return None;
        }
        let lower = util::below(event.pos);
        let destroyed = level.destroy_block(host, lower, event.will_harvest, event.tool, false);
        // The lower half's loss took the upper half with it; if the lower half wasn't there, let the
        // game remove the upper half as usual.
        matches!(destroyed, Ok(Some(_))).then_some(true)
    }

    /// Either half opens the cabinet, which lives in the lower half.
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let level = util::level_now(host)?;
        let pos = event.click.pos;
        let upper = level.block_property(&*host, pos, "half").as_deref() == Some("upper");
        open_menu_at(host, event.click.player, if upper { util::below(pos) } else { pos })
    }

    fn piston_push_reaction(&self, _event: &mut PistonPushReactionEvent) -> Option<PushReaction> {
        Some(PushReaction::Immoveable)
    }
}

/// The rack's item: after the lower half is placed, the upper half goes above it.
pub struct TallItemPart;

#[mod_api::horizon_part]
impl ItemPart for TallItemPart {
    fn on_block_placed_by(&self, host: &mut dyn ServerHost, event: &mut OnBlockPlacedByEvent<'_>) {
        let Some(level) = util::level_now(host) else {
            return;
        };
        let states = mod_api::HostBlockStates::block_states(&*host);
        let Ok(upper) = event.state.with(&states, "half", "upper") else {
            return;
        };
        let _ = level.set_block(host, util::above(event.pos), upper, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
    }
}

/// A rack part's numbers on its tooltip (`RackPartItem.appendHoverText`).
pub struct PartTooltip;

const GRAY: u32 = util::tooltip_color(0xFFAAAAAA);
const GREEN: u32 = util::tooltip_color(0xFF55FF55);
const BLUE: u32 = util::tooltip_color(0xFF5555FF);

#[mod_api::horizon_part]
impl ItemPart for PartTooltip {
    fn tooltip(&self, host: &dyn ClientHost, event: &mut TooltipEvent<'_>) {
        let host: &dyn Host = host;
        let Some(p) = content::part(&event.stack.item().id(host)) else {
            return;
        };
        let mut line = |text: String, color: u32| event.lines.push((Text::literal(text), color));
        line(format!("Fits the {} slot ({} era)", p.kind.label(), content::era_name(p.era)), BLUE);
        match p.kind {
            content::PartType::Cpu => line(format!("Compute: {} cycles/t", p.compute), GRAY),
            content::PartType::Gpu => line(format!("Training: {} cycles/t", p.compute), GRAY),
            content::PartType::Ram => {
                line(format!("Runs {} CPU", p.memory), GRAY);
                if p.jobs > 0 {
                    line(format!("Runs {} more job(s) at once", p.jobs), GRAY);
                }
            }
            content::PartType::Storage | content::PartType::Tape => {
                line(format!("Holds {}", util::data_size(p.storage_kb)), GRAY);
                let stored = crate::data::stored_on(event.stack);
                if p.storage_kb > 0 && stored > 0 {
                    line(format!("Data: {} / {}", util::data_size(stored), util::data_size(p.storage_kb)), GREEN);
                }
            }
            content::PartType::Psu => line(format!("Supplies up to {} FE/t", p.psu_fe_t), GRAY),
            content::PartType::Cooling => line(format!("Cooling: {}", p.cooling), GRAY),
            content::PartType::Antenna => line(format!("Range: +{} blocks", p.compute), GRAY),
        }
        if p.draw_fe_t > 0 {
            line(format!("Draws {} FE/t", p.draw_fe_t), GRAY);
        }
        if p.heat > 0.0 {
            line(format!("Heat: {}", p.heat), GRAY);
        }
    }
}

/// The generator's slot takes fuel only.
pub struct FuelMenuPart;

#[mod_api::horizon_part]
impl MenuPart for FuelMenuPart {
    fn menu_slot_rules(&self, host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container == MenuContainer::Main {
            event.may_place = event.may_place && host.item_burn_time(event.stack.item()).unwrap_or(0) > 0;
        }
    }
}

/// The readout screens' one slot is hidden and takes nothing.
pub struct ReadoutMenuPart;

#[mod_api::horizon_part]
impl MenuPart for ReadoutMenuPart {
    fn menu_slot_rules(&self, _host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container == MenuContainer::Main {
            event.may_place = false;
        }
    }
}
