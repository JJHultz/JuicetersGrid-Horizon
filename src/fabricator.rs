//! The Chip and Nano Fabricators (`ChipFabricatorBlockEntity`): three input slots and one output. With a recipe
//! loaded, room for the result and full power, a fabricator queues a machine job on its network and builds the
//! batch from the compute it gets. The Nano Fabricator is the same machine one tier up: it runs every recipe,
//! the Chip Fabricator the tier-0 ones. Hoppers fill the inputs from the top and sides (each different input
//! keeps to its own slot) and take from the bottom.
//!
//! It also makes gear (docs/GEAR.md): a Switchblade from a sword and a pickaxe, and each next version from the one
//! before, which keeps its name, enchantments, patches and habits. Those recipes wait for the research of whoever
//! opened the machine last.
//!
//! The network pays and runs jobs once a tick, after every member has reported, so a fabricator reads what
//! the last solve gave it (its power, its cycles) at the start of its tick and reports again at the end.

use std::sync::OnceLock;

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockEntityTicksEvent, BlockPart, CanPlaceItemEvent, ClientHost, Compound, Host,
    ItemKey, ItemStack, MenuContainer, MenuPart, MenuSlotRulesEvent, ModContainer, Registrar, Screen,
    ScreenDrawEvent, ScreenEvent, ServerHost, Tag,
};

use crate::grid::{self, JobRequest, Snapshot};
use crate::util::{self, MOD, Saved, crt, slot};
use crate::{gear, research};

pub const CHIP: u8 = 0;
pub const NANO: u8 = 1;
/// FE per tick while it works (`POWER`, `NANO_POWER`).
pub const POWER: i64 = 24;
pub const NANO_POWER: i64 = 64;
pub const OUTPUT: usize = 3;
const SLOTS: usize = 4;
pub const DATA_COUNT: usize = 8;

// What the screen says it's doing.
pub const IDLE: i32 = 0;
pub const RUNNING: i32 = 1;
pub const NO_POWER: i32 = 2;
pub const WAITING: i32 = 3;
pub const FULL: i32 = 4;
pub const NO_COMPUTE: i32 = 5;
pub const NO_RESEARCH: i32 = 6;

const KEY_PROGRESS: &str = "progress";
const KEY_PROGRESS_RECIPE: &str = "progress_recipe";
const KEY_QUEUED_AT: &str = "queued_at";
// Runtime state, kept with the rest so a reload doesn't lose a running batch's place.
const KEY_READY: &str = "ready";
const KEY_LAST_ADVANCED: &str = "last_advanced";
const KEY_LAST_SHARE: &str = "last_share";
/// Who opened it last, whose research its gear recipes go by.
const KEY_USER: &str = "user";

/// One fabricator recipe (`FabRecipe`): inputs taken from the three input slots in any arrangement, a stack
/// out, and the compute one batch costs.
pub struct Recipe {
    pub id: &'static str,
    pub inputs: &'static [(&'static str, u32)],
    pub output: &'static str,
    pub count: u32,
    pub cycles: i64,
    pub tier: u8,
    /// Gear: the node it needs. Its result keeps what its first input carries.
    pub research: Option<&'static str>,
}

/// `FabRecipes.ALL`, first match wins, then this port's gear. Tier 1 (Crystal Wafers, Nano Chips, version 3 gear)
/// needs the Nano Fabricator.
pub const RECIPES: [Recipe; 28] = [
    Recipe {
        id: "silicon_wafer",
        inputs: &[("juicetersgrid:silicon", 1)],
        output: "juicetersgrid:silicon_wafer",
        count: 4,
        cycles: 800,
        tier: CHIP,
        research: None,
    },
    Recipe {
        id: "microchip",
        inputs: &[("juicetersgrid:silicon_wafer", 1), ("juicetersgrid:copper_wire", 2), ("minecraft:gold_nugget", 1)],
        output: "juicetersgrid:microchip",
        count: 2,
        cycles: 4_000,
        tier: CHIP,
        research: None,
    },
    Recipe {
        id: "crystal_wafer",
        inputs: &[("juicetersgrid:silicon_wafer", 1), ("minecraft:amethyst_shard", 2)],
        output: "juicetersgrid:crystal_wafer",
        count: 2,
        cycles: 8_000,
        tier: NANO,
        research: None,
    },
    Recipe {
        id: "nano_chip",
        inputs: &[("juicetersgrid:crystal_wafer", 1), ("juicetersgrid:microchip", 2), ("minecraft:gold_ingot", 1)],
        output: "juicetersgrid:nano_chip",
        count: 2,
        cycles: 32_000,
        tier: NANO,
        research: None,
    },
    Recipe {
        id: "switchblade",
        inputs: &[("minecraft:iron_sword", 1), ("minecraft:iron_pickaxe", 1), ("juicetersgrid:microchip", 4)],
        output: "juicetersgrid:switchblade",
        count: 1,
        cycles: 8_000,
        tier: CHIP,
        research: Some("switchblade"),
    },
    Recipe {
        id: "managed_switchblade",
        inputs: &[("juicetersgrid:switchblade", 1), ("juicetersgrid:switch", 1), ("minecraft:diamond", 3)],
        output: "juicetersgrid:managed_switchblade",
        count: 1,
        cycles: 40_000,
        tier: CHIP,
        research: Some("managed_switchblade"),
    },
    Recipe {
        id: "core_switchblade",
        inputs: &[
            ("juicetersgrid:managed_switchblade", 1),
            ("juicetersgrid:nano_chip", 8),
            ("minecraft:netherite_ingot", 1),
        ],
        output: "juicetersgrid:core_switchblade",
        count: 1,
        cycles: 200_000,
        tier: NANO,
        research: Some("core_switchblade"),
    },
    Recipe {
        id: "microkernel",
        inputs: &[("minecraft:iron_axe", 1), ("minecraft:iron_shovel", 1), ("juicetersgrid:microchip", 4)],
        output: "juicetersgrid:microkernel",
        count: 1,
        cycles: 8_000,
        tier: CHIP,
        research: Some("microkernel"),
    },
    Recipe {
        id: "swiss_army_kernel",
        inputs: &[("juicetersgrid:microkernel", 1), ("juicetersgrid:switch", 1), ("minecraft:diamond", 3)],
        output: "juicetersgrid:swiss_army_kernel",
        count: 1,
        cycles: 40_000,
        tier: CHIP,
        research: Some("swiss_army_kernel"),
    },
    Recipe {
        id: "monolithic_kernel",
        inputs: &[
            ("juicetersgrid:swiss_army_kernel", 1),
            ("juicetersgrid:nano_chip", 8),
            ("minecraft:netherite_ingot", 1),
        ],
        output: "juicetersgrid:monolithic_kernel",
        count: 1,
        cycles: 200_000,
        tier: NANO,
        research: Some("monolithic_kernel"),
    },
    Recipe {
        id: "patch_cable",
        inputs: &[("juicetersgrid:poe_cable", 8), ("minecraft:lead", 1), ("juicetersgrid:microchip", 4)],
        output: "juicetersgrid:patch_cable",
        count: 1,
        cycles: 8_000,
        tier: CHIP,
        research: Some("patch_cable"),
    },
    Recipe {
        id: "cat_6_o_nine_tails",
        inputs: &[("juicetersgrid:patch_cable", 1), ("juicetersgrid:switch", 1), ("minecraft:diamond", 3)],
        output: "juicetersgrid:cat_6_o_nine_tails",
        count: 1,
        cycles: 40_000,
        tier: CHIP,
        research: Some("cat_6_o_nine_tails"),
    },
    Recipe {
        id: "fiber_optic",
        inputs: &[
            ("juicetersgrid:cat_6_o_nine_tails", 1),
            ("juicetersgrid:nano_chip", 8),
            ("minecraft:netherite_ingot", 1),
        ],
        output: "juicetersgrid:fiber_optic",
        count: 1,
        cycles: 200_000,
        tier: NANO,
        research: Some("fiber_optic"),
    },
    Recipe {
        id: "safe_boots",
        inputs: &[("minecraft:iron_boots", 1), ("minecraft:leather", 4), ("juicetersgrid:microchip", 4)],
        output: "juicetersgrid:safe_boots",
        count: 1,
        cycles: 8_000,
        tier: CHIP,
        research: Some("safe_boots"),
    },
    Recipe {
        id: "dual_boots",
        inputs: &[("juicetersgrid:safe_boots", 1), ("juicetersgrid:microchip", 12), ("minecraft:diamond", 4)],
        output: "juicetersgrid:dual_boots",
        count: 1,
        cycles: 40_000,
        tier: CHIP,
        research: Some("dual_boots"),
    },
    Recipe {
        id: "reboots",
        inputs: &[("juicetersgrid:dual_boots", 1), ("juicetersgrid:nano_chip", 8), ("minecraft:netherite_ingot", 1)],
        output: "juicetersgrid:reboots",
        count: 1,
        cycles: 200_000,
        tier: NANO,
        research: Some("reboots"),
    },
    Recipe {
        id: "num_pad",
        inputs: &[("minecraft:stone_button", 9), ("juicetersgrid:copper_wire", 4), ("juicetersgrid:microchip", 4)],
        output: "juicetersgrid:num_pad",
        count: 1,
        cycles: 8_000,
        tier: CHIP,
        research: Some("num_pad"),
    },
    Recipe {
        id: "macro_pad",
        inputs: &[("juicetersgrid:num_pad", 1), ("juicetersgrid:microchip", 12), ("minecraft:diamond", 4)],
        output: "juicetersgrid:macro_pad",
        count: 1,
        cycles: 40_000,
        tier: CHIP,
        research: Some("macro_pad"),
    },
    Recipe {
        id: "mechanical_keyboard",
        inputs: &[("juicetersgrid:macro_pad", 1), ("juicetersgrid:nano_chip", 8), ("minecraft:netherite_ingot", 1)],
        output: "juicetersgrid:mechanical_keyboard",
        count: 1,
        cycles: 200_000,
        tier: NANO,
        research: Some("mechanical_keyboard"),
    },
    Recipe {
        id: "keycap_shift",
        inputs: &[("minecraft:stone_button", 1), ("juicetersgrid:microchip", 2), ("minecraft:ender_pearl", 1)],
        output: "juicetersgrid:keycap_shift",
        count: 1,
        cycles: 4_000,
        tier: CHIP,
        research: Some("num_pad"),
    },
    Recipe {
        id: "keycap_caps_lock",
        inputs: &[("minecraft:stone_button", 1), ("juicetersgrid:microchip", 2), ("minecraft:note_block", 1)],
        output: "juicetersgrid:keycap_caps_lock",
        count: 1,
        cycles: 4_000,
        tier: CHIP,
        research: Some("num_pad"),
    },
    Recipe {
        id: "keycap_page_up",
        inputs: &[("minecraft:stone_button", 1), ("juicetersgrid:microchip", 2), ("minecraft:ladder", 8)],
        output: "juicetersgrid:keycap_page_up",
        count: 1,
        cycles: 4_000,
        tier: CHIP,
        research: Some("page_up"),
    },
    Recipe {
        id: "keycap_esc",
        inputs: &[("minecraft:stone_button", 1), ("juicetersgrid:microchip", 2), ("minecraft:feather", 4)],
        output: "juicetersgrid:keycap_esc",
        count: 1,
        cycles: 4_000,
        tier: CHIP,
        research: Some("page_up"),
    },
    Recipe {
        id: "keycap_home",
        inputs: &[("minecraft:stone_button", 1), ("juicetersgrid:microchip", 2), ("minecraft:compass", 1)],
        output: "juicetersgrid:keycap_home",
        count: 1,
        cycles: 4_000,
        tier: CHIP,
        research: Some("home_key"),
    },
    Recipe {
        id: "keycap_pause",
        inputs: &[("minecraft:stone_button", 1), ("juicetersgrid:microchip", 2), ("minecraft:packed_ice", 2)],
        output: "juicetersgrid:keycap_pause",
        count: 1,
        cycles: 12_000,
        tier: CHIP,
        research: Some("pause_key"),
    },
    Recipe {
        id: "keycap_alt_tab",
        inputs: &[("minecraft:stone_button", 1), ("juicetersgrid:microchip", 2), ("minecraft:ender_pearl", 2)],
        output: "juicetersgrid:keycap_alt_tab",
        count: 1,
        cycles: 12_000,
        tier: CHIP,
        research: Some("pause_key"),
    },
    Recipe {
        id: "keycap_ctrl_z",
        inputs: &[("minecraft:stone_button", 1), ("juicetersgrid:microchip", 2), ("minecraft:clock", 1)],
        output: "juicetersgrid:keycap_ctrl_z",
        count: 1,
        cycles: 12_000,
        tier: CHIP,
        research: Some("undo_key"),
    },
    Recipe {
        id: "keycap_print_screen",
        inputs: &[("minecraft:stone_button", 1), ("juicetersgrid:microchip", 2), ("minecraft:armor_stand", 1)],
        output: "juicetersgrid:keycap_print_screen",
        count: 1,
        cycles: 12_000,
        tier: CHIP,
        research: Some("undo_key"),
    },
];

/// The recipes' items, resolved at registration.
struct Keys {
    inputs: Vec<Vec<(ItemKey, u32)>>,
    outputs: Vec<ItemKey>,
}

static KEYS: OnceLock<Keys> = OnceLock::new();

fn keys() -> &'static Keys {
    KEYS.get().expect("fabricator recipes are resolved at registration")
}

pub fn register(registrar: &mut dyn Registrar) {
    let inputs = RECIPES
        .iter()
        .map(|r| r.inputs.iter().map(|(id, n)| (registrar.item_key(id), *n)).collect())
        .collect();
    let outputs = RECIPES.iter().map(|r| registrar.item_key(r.output)).collect();
    let _ = KEYS.set(Keys { inputs, outputs });
}

pub fn block(tier: u8) -> &'static str {
    if tier == NANO { "nano_fabricator" } else { "chip_fabricator" }
}

pub fn menu(tier: u8) -> String {
    format!("{MOD}:{}", block(tier))
}

/// Hoppers fill the inputs from the top and sides, and take the output from the bottom.
pub fn container(tier: u8) -> ModContainer {
    let inputs = vec![0, 1, 2];
    ModContainer {
        slots: SLOTS,
        faces: [vec![OUTPUT], inputs.clone(), inputs.clone(), inputs.clone(), inputs.clone(), inputs.clone()],
        inputs,
        outputs: vec![OUTPUT],
        menu: Some(menu(tier)),
    }
}

// --- recipes ---------------------------------------------------------------------------------------------

fn have(slots: &[Option<ItemStack>], item: ItemKey) -> u32 {
    slots.iter().flatten().filter(|s| s.item() == item).map(|s| s.count()).sum()
}

/// All of recipe `index`'s inputs are present across `slots`.
fn matches(index: usize, slots: &[Option<ItemStack>]) -> bool {
    keys().inputs[index].iter().all(|(item, n)| have(slots, *item) >= *n)
}

/// The first recipe of this tier or below whose inputs are all there.
pub fn find(slots: &[Option<ItemStack>], tier: u8) -> Option<usize> {
    (0..RECIPES.len()).find(|&i| RECIPES[i].tier <= tier && matches(i, slots))
}

/// Some recipe of this tier or below takes this item.
pub fn is_input(item: ItemKey, tier: u8) -> bool {
    (0..RECIPES.len()).any(|i| RECIPES[i].tier <= tier && keys().inputs[i].iter().any(|(k, _)| *k == item))
}

fn result(index: usize) -> Option<ItemStack> {
    ItemStack::new(keys().outputs[index], RECIPES[index].count)
}

/// Gear made from `from`: its name, its enchantments and everything gear remembers come along, its wear doesn't.
fn upgraded(index: usize, from: &ItemStack) -> Option<ItemStack> {
    let mut made = result(index)?;
    let Some(kind) = crate::gear_item::kind_in(&made) else {
        return Some(made);
    };
    let mut kept = from.components().map(|c| c.as_nbt().clone()).unwrap_or_default();
    kept.retain(|key, _| !matches!(key.to_string_lossy().as_str(), "minecraft:damage" | "minecraft:tool"));
    let _ = made.apply_components(&kept);
    let mut gear = gear::read(&made, kind);
    // A new version comes with a full battery, shut, and cool.
    gear.charge = gear.capacity(kind);
    (gear.form, gear.hot, gear.turbo, gear.detached, gear.heat) = (0, false, false, false, 0.0);
    gear::write(&mut made, gear, kind);
    Some(made)
}

fn output_fits(host: &dyn Host, index: usize, out: Option<&ItemStack>) -> bool {
    let Some(made) = result(index) else {
        return false;
    };
    match out {
        None => true,
        Some(out) => {
            let max = host.max_stack_size(out.item()).unwrap_or(64);
            out.is_stackable_with(&made) && out.count() + made.count() <= max
        }
    }
}

/// Takes one batch's inputs from the input slots, first slot first, and adds the result to the output.
fn craft(index: usize, items: &mut [Option<ItemStack>]) {
    let mut gear = None;
    for (i, (item, n)) in keys().inputs[index].iter().enumerate() {
        let mut left = *n;
        for slot in items.iter_mut().take(OUTPUT) {
            if left == 0 {
                break;
            }
            if let Some(stack) = slot.take() {
                if stack.item() != *item {
                    *slot = Some(stack);
                    continue;
                }
                if i == 0 && RECIPES[index].research.is_some() {
                    gear = Some(stack.clone());
                }
                let take = left.min(stack.count());
                left -= take;
                *slot = stack.shrink(take);
            }
        }
    }
    let Some(made) = gear.map_or_else(|| result(index), |from| upgraded(index, &from)) else {
        return;
    };
    items[OUTPUT] = match items[OUTPUT].take() {
        None => Some(made),
        Some(mut out) => {
            let _ = out.grow(made.count());
            Some(out)
        }
    };
}

/// `canPlaceItem`: inputs only, and each different input keeps to one slot so hoppers can't starve a recipe.
fn can_place(items: &[Option<ItemStack>], slot: usize, stack: &ItemStack, tier: u8) -> bool {
    if slot >= OUTPUT || !is_input(stack.item(), tier) {
        return false;
    }
    if let Some(here) = items.get(slot).and_then(|s| s.as_ref()) {
        return here.is_stackable_with(stack);
    }
    !(0..OUTPUT).any(|i| i != slot && items.get(i).and_then(|s| s.as_ref()).is_some_and(|s| s.is_stackable_with(stack)))
}

// --- the block entity ------------------------------------------------------------------------------------

pub struct FabricatorPart {
    pub tier: u8,
}

#[mod_api::horizon_part]
impl BlockPart for FabricatorPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for FabricatorPart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        Some(can_place(&event.entity.items, event.slot as usize, event.stack, self.tier))
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let Some(level) = util::level_now(host) else {
            return;
        };
        let pos = event.pos;
        let tier = self.tier;
        let now = level.game_time(&*host).unwrap_or(0);
        if event.entity.items.len() != SLOTS {
            event.entity.items.resize(SLOTS, None);
        }
        let mut saved = Saved::take(&mut event.entity.nbt);
        let mut progress = saved.double(KEY_PROGRESS);
        let mut progress_recipe = saved.string(KEY_PROGRESS_RECIPE);
        let mut queued_at = saved.long(KEY_QUEUED_AT);
        let mut ready = saved.int(KEY_READY) != 0;
        let mut last_advanced = if saved.has(KEY_LAST_ADVANCED) { saved.long(KEY_LAST_ADVANCED) } else { i64::MIN };
        let mut last_share = saved.double(KEY_LAST_SHARE);

        // What the last solve gave it: its power, and the cycles its job got.
        let outcome = grid::take_outcome(level, pos);
        let power_fraction = if ready { outcome.map_or(0.0, |o| o.fraction) } else { 0.0 };
        let cycles = grid::take_job_cycles(level, pos);
        let net = outcome.map(|o| o.net).unwrap_or_default();
        let host_ref: &dyn Host = &*host;

        // `advanceJob`: the cycles build the loaded recipe's batches.
        let mut items = std::mem::take(&mut event.entity.items);
        let user = saved.string(KEY_USER).and_then(|u| u128::from_str_radix(&u, 16).ok()).unwrap_or(0);
        let loaded = find(&items[..OUTPUT], tier);
        if loaded.map(|i| RECIPES[i].id) != progress_recipe.as_deref() {
            progress = 0.0;
            progress_recipe = loaded.map(|i| RECIPES[i].id.to_owned());
        }
        if let Some(r) = loaded
            && ready
            && cycles > 0.0
            && power_fraction >= 0.999
        {
            progress += cycles;
            last_advanced = now;
            last_share = cycles;
            let cost = RECIPES[r].cycles as f64;
            for _ in 0..64 {
                if progress < cost {
                    break;
                }
                progress -= cost;
                craft(r, &mut items);
                if !matches(r, &items[..OUTPUT]) || !output_fits(host_ref, r, items[OUTPUT].as_ref()) {
                    progress = 0.0;
                    ready = false;
                    break;
                }
            }
        }

        // `prepareTick`: what it's loaded with now, and whether it can run.
        let found = find(&items[..OUTPUT], tier);
        if found.map(|i| RECIPES[i].id) != progress_recipe.as_deref() {
            progress = 0.0;
            progress_recipe = found.map(|i| RECIPES[i].id.to_owned());
        }
        let allowed = found.is_none_or(|r| RECIPES[r].research.is_none_or(|node| research::server_knows(&*host, user, node)));
        let now_ready = allowed && found.is_some_and(|r| output_fits(host_ref, r, items[OUTPUT].as_ref()));
        if now_ready && !ready {
            queued_at = now;
        }
        ready = now_ready;
        event.entity.items = items;
        let demand = if ready { if tier == NANO { NANO_POWER } else { POWER } } else { 0 };
        grid::report(level, pos, Snapshot::machine(demand));
        if let Some(r) = found.filter(|_| ready) {
            let cost = RECIPES[r].cycles as f64;
            grid::report_job(
                level,
                pos,
                JobRequest {
                    research: false,
                    background: false,
                    queued_at,
                    wants: power_fraction >= 0.999,
                    node: None,
                    owner: 0,
                    permille: (progress * 1000.0 / cost).min(1000.0) as i32,
                    left: (cost - progress).max(0.0),
                },
            );
        }

        let running = last_advanced >= now - 1;
        let state = match found {
            None => IDLE,
            Some(_) if !allowed => NO_RESEARCH,
            Some(_) if !ready => FULL,
            Some(_) if power_fraction < 0.999 => NO_POWER,
            Some(_) if running => RUNNING,
            Some(_) if net.compute10 <= 0 => NO_COMPUTE,
            Some(_) => WAITING,
        };
        host.set_block_property(pos, "lit", if running { "true" } else { "false" });

        saved.set_double(KEY_PROGRESS, progress);
        saved.set_string(KEY_PROGRESS_RECIPE, progress_recipe.as_deref());
        saved.set_long(KEY_QUEUED_AT, queued_at);
        saved.set_int(KEY_READY, ready as i32);
        saved.set_long(KEY_LAST_ADVANCED, last_advanced);
        saved.set_double(KEY_LAST_SHARE, last_share);
        saved.put_back(&mut event.entity.nbt);

        // 0 progress permille, 1 recipe index + 1, 2 state, 3/4 compute share x10, 5 ETA seconds, 6 power %,
        // 7 tier.
        let share10 = if state == RUNNING { (last_share * 10.0).round() as i64 } else { 0 };
        let data = &mut event.entity.data;
        data.resize(DATA_COUNT, 0);
        data[0] = found.map_or(0, |r| (progress * 1000.0 / RECIPES[r].cycles as f64).min(1000.0) as i32);
        data[1] = found.map_or(0, |r| r as i32 + 1);
        data[2] = state;
        data[3] = util::lo(share10);
        data[4] = util::hi(share10);
        data[5] = match found {
            Some(r) if state == RUNNING && last_share > 0.0 => {
                ((RECIPES[r].cycles as f64 - progress) / last_share / 20.0).ceil().min(32767.0) as i32
            }
            _ => 0,
        };
        data[6] = (power_fraction * 100.0).round() as i32;
        data[7] = tier as i32;
    }

    fn screen(&self, _host: &dyn Host, _event: &mut ScreenEvent<'_>) -> Option<Screen> {
        Some(Screen {
            width: 176.0,
            height: 166.0,
            slots: IN_XY.iter().map(|xy| Some(*xy)).chain([Some(OUT_XY)]).collect(),
            inventory_y: 166.0 - 82.0,
            inventory_x: 8.0,
            own_labels: true,
            own_background: true,
            ..Default::default()
        })
    }

    fn screen_draw(&self, host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
        draw(host, event, self.tier);
    }
}

/// A player opened the machine at `pos`: its gear recipes go by their research now.
pub fn opened(host: &mut dyn ServerHost, player: u128, pos: [i32; 3]) {
    let Some(level) = host.player(player).and_then(|p| p.level(&*host)) else {
        return;
    };
    let Some(entity) = host.block_entity(level, pos) else {
        return;
    };
    let mut data = Compound::new();
    data.insert(KEY_USER.into(), Tag::String(format!("{player:x}").as_str().into()));
    let _ = entity.merge_data(host, data);
}

/// The menu's slots take what the hoppers may put in, and nothing goes into the output.
pub struct FabricatorMenuPart {
    pub tier: u8,
}

#[mod_api::horizon_part]
impl MenuPart for FabricatorMenuPart {
    fn menu_slot_rules(&self, _host: &dyn Host, event: &mut MenuSlotRulesEvent<'_>) {
        if event.container == MenuContainer::Main {
            event.may_place = event.may_place && event.slot < OUTPUT && is_input(event.stack.item(), self.tier);
        }
    }
}

// --- the screen (`ChipFabricatorScreen`) -----------------------------------------------------------------

const IN_XY: [[f32; 2]; 3] = [[20.0, 17.0], [20.0, 35.0], [20.0, 53.0]];
const OUT_XY: [f32; 2] = [80.0, 35.0];
const ARROW: [f32; 4] = [46.0, 35.0, 24.0, 16.0];
const CRT_X: f32 = 104.0;
const CRT_Y: f32 = 17.0;
/// How wide a line on it can be.
const CRT_TEXT: f32 = 60.0;

fn draw(host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>, tier: u8) {
    let [ox, oy] = event.origin;
    let data = event.data;
    let draw = &mut *event.draw;
    let tex = format!("{MOD}:gui/{}", block(tier));
    draw.sprite(&tex, [0.0, 0.0, 176.0, 166.0], [ox, oy, 176.0, 166.0], None);

    let permille = slot(data, 0);
    let recipe = usize::try_from(slot(data, 1) - 1).ok().and_then(|i| RECIPES.get(i));
    let state = slot(data, 2);
    let share = util::join(slot(data, 3), slot(data, 4));
    let eta = slot(data, 5);

    let [ax, ay, aw, ah] = ARROW;
    let w = (permille as f32 * aw / 1000.0).floor();
    if w > 0.0 {
        draw.sprite(&tex, [176.0, 0.0, w, ah], [ox + ax, oy + ay, w, ah], None);
    }

    let x = ox + CRT_X + 3.0;
    let mut y = oy + CRT_Y + 3.0;
    let (label, color) = match state {
        RUNNING => ("RUNNING", crt::BRIGHT),
        NO_POWER => ("NO POWER", crt::RED),
        WAITING => ("JOB QUEUED", crt::AMBER),
        FULL => ("OUTPUT FULL", crt::AMBER),
        NO_COMPUTE => ("NO COMPUTE", crt::AMBER),
        NO_RESEARCH => ("NO RESEARCH", crt::AMBER),
        _ => ("IDLE", crt::GREEN),
    };
    util::crt_line(draw, &format!("> {label}"), [x, y], color);
    y += crt::LINE + 2.0;
    match recipe {
        Some(r) => {
            let path = r.output.split(':').nth(1).unwrap_or(r.output);
            let mut name = crate::server_rack::tr(host, &format!("item.{MOD}.{path}"), &[]).to_uppercase();
            if let Some(node) = r.research {
                // Gear, one at a time: its name, and what to research first.
                for line in crate::research_screen::wrap_px(draw, &name, CRT_TEXT, "", 2) {
                    util::crt_line(draw, &line, [x, y], crt::GREEN);
                    y += crt::LINE;
                }
                if state == NO_RESEARCH {
                    let title = research::by_id(node).map(|n| crate::server_rack::tr(host, &n.name_key(), &[]));
                    let text = format!("NEEDS {}", title.unwrap_or_default().to_uppercase());
                    for line in crate::research_screen::wrap_px(draw, &text, CRT_TEXT, "", 2) {
                        util::crt_line(draw, &line, [x, y], crt::DIM);
                        y += crt::LINE;
                    }
                }
            } else {
                name = name.chars().take(11).collect();
                util::crt_line(draw, &format!("{name} x{}", r.count), [x, y], crt::GREEN);
                y += crt::LINE;
            }
            if state != NO_RESEARCH {
            let time = if state == RUNNING { format!("  {}:{:02}", eta / 60, eta % 60) } else { String::new() };
            util::crt_line(draw, &format!("{}%{time}", permille / 10), [x, y], crt::GREEN);
            y += crt::LINE;
            util::crt_line(draw, &format!("{}K CYC", java_double(r.cycles as f64 / 1000.0)), [x, y], crt::DIM);
            y += crt::LINE;
            if r.research.is_none() {
                util::crt_line(draw, &format!("{} cyc/t", util::fixed1(share)), [x, y], crt::DIM);
            }
            }
        }
        None => {
            for line in ["LOAD SILICON", "OR A WAFER,", "2 WIRE + GOLD", "OR GEAR"] {
                util::crt_line(draw, line, [x, y], crt::DIM);
                y += crt::LINE;
            }
        }
    }

    let title = crate::server_rack::tr(host, &format!("container.{MOD}.{}", block(tier)), &[]);
    draw.text(&title, [ox + 8.0, oy + 5.0], crt::LABEL, false);
    draw.text("Inventory", [ox + 8.0, oy + 166.0 - 94.0], crt::LABEL, false);
}

/// A double as Java's `String.valueOf` writes it here: "4.0", "0.8".
fn java_double(v: f64) -> String {
    if v.fract() == 0.0 { format!("{v:.1}") } else { format!("{v}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes_keep_the_java_numbers() {
        let by_id = |id: &str| RECIPES.iter().find(|r| r.id == id).unwrap();
        assert_eq!((by_id("silicon_wafer").count, by_id("silicon_wafer").cycles), (4, 800));
        assert_eq!((by_id("microchip").count, by_id("microchip").cycles), (2, 4_000));
        assert_eq!((by_id("crystal_wafer").tier, by_id("crystal_wafer").cycles), (NANO, 8_000));
        assert_eq!((by_id("nano_chip").tier, by_id("nano_chip").cycles), (NANO, 32_000));
        assert_eq!((POWER, NANO_POWER), (24, 64));
        // Gear: one at a time, from the version before, once it's researched.
        for next in gear::Kind::all().filter(|k| k.v > 1) {
            let (id, from) = (next.version().item, gear::Kind::new(next.line, next.v - 1).version().item);
            let r = by_id(id);
            assert_eq!((r.inputs[0], r.count), ((format!("{MOD}:{from}").as_str(), 1), 1));
            assert!(research::by_id(r.research.unwrap()).is_some_and(|n| n.unlocks.contains(&id)));
        }
    }

    #[test]
    fn java_formats_cycles_as_a_double() {
        // `r.cycles() / 1000.0 + "K CYC"`: Java prints a double with at least one decimal.
        assert_eq!(java_double(800.0 / 1000.0), "0.8");
        assert_eq!(java_double(4000.0 / 1000.0), "4.0");
        assert_eq!(java_double(32000.0 / 1000.0), "32.0");
    }
}
