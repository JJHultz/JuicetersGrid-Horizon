//! The Switchblade line in the world (docs/GEAR.md): folding, digging, sweeping, and what its patches and forks do.
//!
//! - What it digs like is the `minecraft:tool` on its stack, changed with its shape ([`gear::write`]), so the game
//!   itself knows what it can harvest. Power, overclocking, heat and habits come on top, in [`dig_speed`].
//! - What it hits like is its attribute modifiers, which depend on the stack alone ([`attributes`]), and the
//!   bonuses of the moment, in [`incoming_damage`].
//! - What an action costs is settled at the end of the tick ([`tick`]): during a hit or a break the game holds its
//!   own copy of the stack and would write it back over ours.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Mutex, OnceLock};

use mod_api::{
    AttackEntityEvent, AttributeModifier, AttributeOperation, BlockFace, BreakBlockEvent, ClientHost, CrosshairTarget,
    DamageItemEvent, EntityRef, EquipmentSlotGroup, Flow, GetEnchantmentLevelEvent, Hand, Host, HostBlockStates,
    HostSide, IPayloadContext, Identifier, InteractionResult, InventoryTickEvent, ItemAttributeModifierEvent,
    ItemDecorationsEvent, ItemKey, TooltipEvent,
    ItemPart, ItemStack, KeyConflictContext, KeyRegistration, LevelRef, LivingDeathEvent, LivingIncomingDamageEvent,
    ParticleKey, ParticleOptions, PayloadCodec, PayloadId, PlayerBreakSpeedEvent, PlayerDestroyedBlockEvent,
    PlayerRef, Registrar, ServerHost, ShouldCauseBlockBreakResetEvent, ShouldCauseReequipAnimationEvent, SoundSource,
    SweepAttackEvent, Text, ToServer, UseItemEvent, UseOnEvent,
};

use crate::gear::{self, Gear};
use crate::util::{self, MOD};

const PICKAXE: &str = "minecraft:mineable/pickaxe";

static KEYS: OnceLock<[ItemKey; 3]> = OnceLock::new();
static SWEEP_PARTICLE: OnceLock<ParticleKey> = OnceLock::new();
static TO_SERVER: OnceLock<ToServer<Action>> = OnceLock::new();

/// The world's game time as of its last tick, for hooks that are told no level.
static NOW: AtomicI64 = AtomicI64::new(0);

pub fn now() -> i64 {
    NOW.load(Ordering::Relaxed)
}

// The keys Controls lists under this mod.
pub const KEY_FOLD: &str = "gear_fold";
pub const KEY_TURBO: &str = "gear_turbo";
pub const KEY_DETACH: &str = "gear_detach";
pub const KEY_PANEL: &str = "gear_panel";

pub fn register(registrar: &mut dyn Registrar) {
    let keys = [0, 1, 2].map(|i| registrar.item_key(&format!("{MOD}:{}", gear::VERSIONS[i].item)));
    for key in keys {
        registrar.item_part(key, SwitchbladePart);
    }
    let _ = KEYS.set(keys);
    let _ = SWEEP_PARTICLE.set(registrar.particle_key("minecraft:sweep_attack"));
    for (id, key) in [
        (KEY_FOLD, "key.keyboard.r"),
        (KEY_TURBO, "key.keyboard.v"),
        (KEY_DETACH, "key.keyboard.h"),
        (KEY_PANEL, "key.keyboard.k"),
    ] {
        let mapping = KeyRegistration::new(id, key).label(&format!("key.{MOD}.{id}")).context(KeyConflictContext::InGame);
        registrar.register_key_mapping(mapping);
    }
    let mut payloads = registrar.payload_handlers();
    let mut view = payloads.registrar("1");
    let _ = TO_SERVER.set(view.play_to_server_typed::<Action>(PayloadId(format!("{MOD}:gear_action")), on_action));
}

/// 1 to 3 for a Switchblade, whichever version it is.
pub fn version_in(stack: &ItemStack) -> Option<u8> {
    version_of(stack.item())
}

pub fn version_of(item: ItemKey) -> Option<u8> {
    KEYS.get()?.iter().position(|k| *k == item).map(|i| i as u8 + 1)
}

pub fn item(version: u8) -> Option<ItemKey> {
    KEYS.get().map(|k| k[usize::from(version.clamp(1, 3)) - 1])
}

/// A Switchblade in a hand: its stack, its version and what it remembers.
pub struct Held {
    pub stack: ItemStack,
    pub version: u8,
    pub gear: Gear,
}

impl Held {
    pub fn of(stack: ItemStack) -> Option<Held> {
        let version = version_in(&stack)?;
        let gear = gear::read(&stack, version);
        Some(Held { stack, version, gear })
    }

    pub fn shut_down(&self) -> bool {
        gear::shut_down(&self.stack, self.version)
    }

    /// Runs on power and has some, and isn't worn out.
    pub fn powered(&self) -> bool {
        self.gear.powered(self.version) && !self.shut_down()
    }
}

/// What `entity` holds in its main hand, if that's a Switchblade.
pub fn held_by(host: &dyn Host, entity: EntityRef) -> Option<Held> {
    Held::of(host.living(entity)?.hand_item(host, Hand::Main)?)
}

pub fn held(host: &dyn Host, player: PlayerRef) -> Option<Held> {
    held_by(host, player.entity())
}

/// Changes the Switchblade `player` holds, where it is. `change` says whether there's anything to write.
pub fn change(host: &mut dyn ServerHost, player: PlayerRef, change: impl FnOnce(&mut Gear, u8) -> bool) -> bool {
    let Some(mut held) = held(&*host, player) else {
        return false;
    };
    if !change(&mut held.gear, held.version) {
        return false;
    }
    let Some(slot) = player.selected_slot(&*host) else {
        return false;
    };
    let Held { mut stack, version, gear } = held;
    gear::write(&mut stack, gear, version);
    player.update_inventory_slot(host, slot as u32, stack).is_ok()
}

pub fn sound(host: &mut dyn ServerHost, player: PlayerRef, name: &str, volume: f32, pitch: f32) {
    if let (Some(level), Some(at)) = (player.level(&*host), player.entity().position(&*host)) {
        level.play_sound(host, name, at, SoundSource::Players, volume, pitch);
    }
}

pub fn say(host: &mut dyn ServerHost, player: PlayerRef, key: &str, args: Vec<Text>, color: &str) {
    let mut style = mod_api::text::TextStyle::default();
    style.color = Some(color.to_owned());
    let _ = player.action_bar(host, Text::translate(&format!("{MOD}.gear.{key}"), args).with_style(style));
}

/// The name of something a habit is about: `block:minecraft:stone`.
pub fn habit_name(key: &str) -> Text {
    let (kind, id) = key.split_once(':').unwrap_or(("block", key));
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    Text::translate(&format!("{}.{ns}.{path}", if kind == "mob" { "entity" } else { "block" }), vec![])
}

// --- what the player asks of it --------------------------------------------------------------------------

/// Something the player did with the gear in their hand.
#[derive(Clone, Debug, PartialEq, PayloadCodec)]
pub struct Action {
    pub action: i32,
    pub value: i32,
}

/// `value`: 0 turns it the other way, 1 opens it, 2 closes it.
pub const FOLD: i32 = 0;
pub const TURBO: i32 = 1;
pub const DETACH: i32 = 2;
pub const OVERCLOCK: i32 = 3;
pub const MODE: i32 = 4;
pub const LOOT: i32 = 5;
/// `value`: 1 when it should only fold by hand.
pub const MANUAL: i32 = 6;

fn on_action(value: Action, cx: &mut dyn IPayloadContext) -> Result<(), String> {
    let player = cx.player().map_err(|e| format!("{e:?}"))?;
    let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
    act(host, player, value.action, value.value);
    Ok(())
}

pub fn act(host: &mut dyn ServerHost, player: PlayerRef, action: i32, value: i32) {
    match action {
        FOLD => fold(
            host,
            player,
            match value {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            },
        ),
        TURBO => turbo(host, player),
        DETACH => crate::detached::start(player),
        OVERCLOCK => {
            change(host, player, |g, v| {
                let to = value.clamp(0, i32::from(gear::version(v).max_overclock)) as u8;
                let moved = g.overclock != to;
                g.overclock = to;
                moved
            });
        }
        MODE => {
            change(host, player, |g, v| {
                g.mode = value.clamp(0, 2) as u8;
                g.forked(v, gear::BATCH_JOB)
            });
        }
        LOOT => {
            change(host, player, |g, _| {
                g.loot = value.clamp(0, 2) as u8;
                g.has(gear::LOSSLESS_LOSSY)
            });
        }
        MANUAL => {
            change(host, player, |g, v| {
                g.manual = value != 0;
                v >= 2
            });
        }
        _ => {}
    }
}

/// Folds what `player` holds, open or closed (`None`: the other way round).
fn fold(host: &mut dyn ServerHost, player: PlayerRef, want: Option<bool>) {
    let now = now();
    let mut opened = None;
    change(host, player, |g, v| {
        let to = want.unwrap_or(!g.open);
        if to == g.open || g.folding(now) || g.detached {
            return false;
        }
        if g.has(gear::REGENERATIVE) && v >= 3 && now - g.fold_at >= 20 {
            g.charge = (g.charge + gear::REGEN_FOLD).min(g.capacity(v));
        }
        g.open = to;
        g.fold_at = now;
        g.snap = g.has(gear::OILED_HINGES);
        opened = Some((to, g.has(gear::OILED_HINGES)));
        true
    });
    if let Some((open, oiled)) = opened {
        let pitch = if oiled { 1.9 } else { 1.6 } + if open { 0.1 } else { -0.1 };
        sound(host, player, if open { "minecraft:block.iron_trapdoor.open" } else { "minecraft:block.iron_trapdoor.close" }, 0.5, pitch);
        if oiled {
            sound(host, player, "minecraft:entity.player.attack.sweep", 0.15, 2.0);
        }
    }
}

/// Turbo Button: five seconds with almost no attack cooldown.
fn turbo(host: &mut dyn ServerHost, player: PlayerRef) {
    let Some(held) = held(&*host, player) else {
        return;
    };
    if !held.gear.has(gear::TURBO_BUTTON) || held.version < 2 || held.gear.turbo {
        return;
    }
    let now = now();
    let ready = held.gear.turbo_at + gear::TURBO_TICKS + gear::TURBO_COOLDOWN;
    if now < ready {
        let seconds = ((ready - now) as f64 / 20.0).ceil() as i64;
        return say(host, player, "turbo_wait", vec![Text::literal(seconds.to_string())], "yellow");
    }
    if held.shut_down() || held.gear.charge < gear::TURBO_COST {
        return say(host, player, "no_charge", vec![], "red");
    }
    change(host, player, |g, _| {
        g.charge -= gear::TURBO_COST;
        g.turbo = true;
        g.turbo_at = now;
        true
    });
    say(host, player, "turbo", vec![], "green");
    sound(host, player, "minecraft:block.beacon.activate", 0.6, 2.0);
}

/// Blade Server, closed: a step and a thrust.
fn lunge(host: &mut dyn ServerHost, player: PlayerRef, held: &Held) -> bool {
    let body = player.entity();
    let Some(look) = body.view_vector(&*host) else {
        return false;
    };
    let now = now();
    let paid = change(host, player, |g, _| {
        g.charge = (g.charge - gear::LUNGE_COST).max(0);
        g.lunge_at = now;
        true
    });
    if !paid {
        return false;
    }
    let flat = (look[0] * look[0] + look[2] * look[2]).sqrt().max(0.2);
    let push = [look[0] / flat * 1.15, (look[1] * 0.6).clamp(-0.3, 0.45) + 0.18, look[2] / flat * 1.15];
    player.set_velocity(host, push);
    body.reset_fall_distance(host);
    let group = host.item_cooldown_group(&held.stack);
    player.set_item_cooldown(host, &group, gear::LUNGE_COOLDOWN);
    sound(host, player, "minecraft:item.trident.riptide_1", 0.5, 1.6);
    true
}

fn can_lunge(held: &Held, now: i64) -> bool {
    !held.gear.open && held.gear.forked(held.version, gear::BLADE_SERVER) && held.powered() && !held.gear.folding(now)
}

// --- fighting --------------------------------------------------------------------------------------------

/// What happened this tick, settled in [`tick`].
enum Event {
    /// A hit landed or was thrown: it costs power and heat, and uses up the fold's bonus.
    Hit { player: u128 },
    Sweep { player: u128, target: u32 },
    Mined { player: u128, block: String },
    Killed { player: u128, kind: String },
}

static EVENTS: Mutex<Vec<Event>> = Mutex::new(Vec::new());
/// Our own sweeps and detached blades are hurting things: their damage is already worked out.
static OURS: AtomicBool = AtomicBool::new(false);
/// A Batch Job is breaking its blocks: those breaks don't start jobs of their own.
static BATCH: AtomicBool = AtomicBool::new(false);

fn happened(event: Event) {
    EVENTS.lock().unwrap_or_else(|e| e.into_inner()).push(event);
}

/// Runs `work` with its hits marked as already worked out.
pub fn as_ours<T>(work: impl FnOnce() -> T) -> T {
    OURS.store(true, Ordering::Relaxed);
    let out = work();
    OURS.store(false, Ordering::Relaxed);
    out
}

pub fn attack_entity(host: &mut dyn ServerHost, event: &AttackEntityEvent<'_>) {
    let Some(player) = host.players().acting_player() else {
        return;
    };
    let Some(held) = held(&*host, player) else {
        return;
    };
    let uuid = player.uuid();
    happened(Event::Hit { player: uuid });
    let charged = player.attack_strength_scale(&*host, 0.5).unwrap_or(0.0) > 0.9;
    if held.gear.open && charged && !held.shut_down() && !held.gear.folding(now()) && !held.gear.detached {
        happened(Event::Sweep { player: uuid, target: event.entity as u32 });
    }
}

/// The game's own sweep is off: closed it hits one thing, and open it does its own, wider one.
pub fn sweep_attack(host: HostSide, event: &mut SweepAttackEvent<'_>) {
    let ours = match host {
        HostSide::Server(host) => host.players().acting_player().is_some_and(|p| held(&*host, p).is_some()),
        HostSide::Client(host) => host.local_player().is_some_and(|p| held(&*host, p).is_some()),
    };
    if ours {
        event.sweeping = false;
    }
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

pub fn middle([a, b]: [[f64; 3]; 2]) -> [f64; 3] {
    [0, 1, 2].map(|i| (a[i] + b[i]) / 2.0)
}

/// How far around the target an open Switchblade sweeps, and how far from the player it still reaches.
fn sweep_reach(wide: bool) -> (f64, f64) {
    if wide { (2.75, 4.5) } else { (1.75, 3.5) }
}

/// The open form's sweep: everything near the target and in front of the player.
fn sweep(host: &mut dyn ServerHost, level: LevelRef, player: PlayerRef, target: u32) {
    let Some(held) = held(&*host, player) else {
        return;
    };
    let body = player.entity();
    let (Some(target), Some(eye), Some(look)) =
        (host.entity(target), body.position(&*host), body.view_vector(&*host))
    else {
        return;
    };
    let Some(around) = target.bounding_box(&*host).map(middle) else {
        return;
    };
    let wide = held.gear.has(gear::WIDE_ARC);
    let (radius, reach) = sweep_reach(wide);
    let min = [around[0] - radius, around[1] - 1.25, around[2] - radius];
    let max = [around[0] + radius, around[1] + 1.25, around[2] + radius];
    let mut caught = Vec::new();
    for e in level.entities_in(&*host, min, max).unwrap_or_default() {
        if e == target || e == body || host.living(e).and_then(|l| l.alive(&*host)) != Some(true) {
            continue;
        }
        let (Some(kind), Some(at)) = (e.kind(&*host).map(|k| k.id(&*host)), e.position(&*host)) else {
            continue;
        };
        // Other players, armour stands and the player's own animals are let be.
        let mine = host.living(e).and_then(|l| l.owner(&*host)) == Some(player.uuid());
        if mine || kind == "minecraft:player" || kind == "minecraft:armor_stand" {
            continue;
        }
        let way = [at[0] - eye[0], at[2] - eye[2]];
        if dist2(at, eye) <= reach * reach && way[0] * look[0] + way[1] * look[2] > -0.2 {
            caught.push((e, kind));
        }
    }
    let grows = held.gear.forked(held.version, gear::BLADE_SERVER) && held.powered();
    let growth = if grows { (gear::SWEEP_GROWTH * caught.len() as f32).min(gear::SWEEP_GROWTH_MAX) } else { 0.0 };
    let base = host.living(body).and_then(|l| l.attribute_value(&*host, "minecraft:attack_damage")).unwrap_or(1.0) as f32;
    let share = if wide { 1.0 } else { 0.5 };
    let now = now();
    as_ours(|| {
        for (e, kind) in &caught {
            let amount = base * share * (1.0 + growth) * held.gear.hit_factor(kind, now);
            e.hurt(host, "minecraft:player_attack", amount, Some(body), Some(body));
        }
        // The one that was aimed at has had its hit; the crowd makes that one harder too.
        if growth > 0.0 {
            target.set_damage_cooldown_time(host, 0);
            target.hurt(host, "minecraft:player_attack", base * growth, Some(body), Some(body));
        }
    });
    let turn = if wide { 0.8 } else { 1.0 };
    sound(host, player, "minecraft:entity.player.attack.sweep", 1.0, turn);
    if let Some(key) = SWEEP_PARTICLE.get() {
        let options = ParticleOptions::simple(*key);
        let flat = (look[0] * look[0] + look[2] * look[2]).sqrt().max(1e-6);
        let ahead = [look[0] / flat, look[2] / flat];
        let sides: &[f64] = if wide { &[-1.0, 0.0, 1.0] } else { &[0.0] };
        for side in sides {
            let at = [
                eye[0] + ahead[0] * 1.2 - ahead[1] * side * 1.1,
                eye[1] + 1.0,
                eye[2] + ahead[1] * 1.2 + ahead[0] * side * 1.1,
            ];
            level.send_particles(host, &options, None, at, [0.0; 3], 0.0, 1);
        }
    }
}

/// A Switchblade's hit is about to land: the fold's bonus, a lunge, habits.
pub fn incoming_damage(event: &mut LivingIncomingDamageEvent<'_>) {
    if OURS.load(Ordering::Relaxed) || event.source.damage_type != "minecraft:player_attack" {
        return;
    }
    let Some((weapon, version)) = event.weapon.and_then(|w| version_in(w).map(|v| (w, v))) else {
        return;
    };
    if gear::shut_down(weapon, version) {
        return;
    }
    let gear = gear::read(weapon, version);
    let _ = event.container.scale_original(gear.hit_factor(event.kind, now()));
    if gear.turbo {
        // Mobs shrug off a second hit for half a second, which would waste the turbo.
        event.container.set_post_attack_invulnerability_ticks(14);
    }
}

fn player_with_entity(host: &dyn ServerHost, entity: i32) -> Option<PlayerRef> {
    host.players().server_players().into_iter().find(|p| p.entity().id() == entity as u32)
}

pub fn died(host: &mut dyn ServerHost, event: &LivingDeathEvent<'_>) {
    if event.source.causing == 0 || event.source.damage_type != "minecraft:player_attack" {
        return;
    }
    if let Some(player) = player_with_entity(&*host, event.source.causing)
        && held(&*host, player).is_some()
    {
        happened(Event::Killed { player: player.uuid(), kind: event.kind.to_owned() });
    }
}

// --- digging ---------------------------------------------------------------------------------------------

/// What its power, heat, habits and half-open blades do to how fast it digs.
pub fn dig_speed(host: HostSide, event: &mut PlayerBreakSpeedEvent) {
    let (host, now): (&dyn Host, i64) = match host {
        HostSide::Server(host) => (&*host, now()),
        HostSide::Client(host) => {
            let now = host.clock().map_or(0, |c| c.game_time);
            (&*host, now)
        }
    };
    let Some(entity) = host.entity(event.player) else {
        return;
    };
    let Some(held) = held_by(host, entity) else {
        return;
    };
    if held.shut_down() {
        event.new_speed = event.new_speed.min(0.5);
        return;
    }
    if !held.gear.digs() {
        return;
    }
    let Some(block) = entity.level(host).and_then(|l| l.block(host, event.pos)) else {
        return;
    };
    if host.block_in_tag(block, PICKAXE) == Some(true) {
        event.new_speed *= held.gear.dig_factor(held.version, &block.id(host), now);
        if held.gear.detached {
            // Just the hilt.
            event.new_speed *= 0.5;
        }
    }
}

fn is_ore(host: &dyn Host, block: mod_api::BlockKey, id: &str) -> bool {
    host.block_in_tag(block, "c:ores") == Some(true) || id.ends_with("_ore") || id == "minecraft:ancient_debris"
}

/// A vein is one ore, in stone or in deepslate.
fn vein_name(id: &str) -> String {
    id.replace("deepslate_", "")
}

const VEIN_MAX: usize = 48;

/// The other blocks a Batch Job takes along with the one at `pos`, nearest first.
fn job(host: &dyn ServerHost, level: LevelRef, player: PlayerRef, pos: [i32; 3], mode: u8) -> Vec<[i32; 3]> {
    let hardness = |p: [i32; 3]| level.block_state(host, p).and_then(|s| host.block_states().destroy_speed(s));
    let Some(block) = level.block(host, pos) else {
        return Vec::new();
    };
    let id = block.id(host);
    if host.block_in_tag(block, PICKAXE) != Some(true) {
        return Vec::new();
    }
    if mode == gear::MODE_VEIN {
        if !is_ore(host, block, &id) {
            return Vec::new();
        }
        let name = vein_name(&id);
        let mut found = vec![pos];
        let mut next = 0;
        while next < found.len() && found.len() < VEIN_MAX {
            let [x, y, z] = found[next];
            next += 1;
            for (dx, dy, dz) in (-1..=1).flat_map(|a| (-1..=1).flat_map(move |b| (-1..=1).map(move |c| (a, b, c)))) {
                let p = [x + dx, y + dy, z + dz];
                if found.len() < VEIN_MAX
                    && !found.contains(&p)
                    && level.block(host, p).is_some_and(|b| vein_name(&b.id(host)) == name)
                {
                    found.push(p);
                }
            }
        }
        found.remove(0);
        return found;
    }
    // 3x3, flat against the face being dug.
    let Some(hit) = player.entity().pick(host, 7.0).filter(|h| !h.miss) else {
        return Vec::new();
    };
    let (a, b) = match hit.face {
        BlockFace::Up | BlockFace::Down => ([1, 0, 0], [0, 0, 1]),
        BlockFace::North | BlockFace::South => ([1, 0, 0], [0, 1, 0]),
        _ => ([0, 0, 1], [0, 1, 0]),
    };
    // Nothing much harder than what was dug: no obsidian for the price of stone.
    let limit = hardness(pos).unwrap_or(0.0).max(1.0) * 2.0 + 0.5;
    let mut out = Vec::new();
    for (i, j) in (-1..=1).flat_map(|i| (-1..=1).map(move |j| (i, j))) {
        if (i, j) == (0, 0) {
            continue;
        }
        let p = [0, 1, 2].map(|k| pos[k] + a[k] * i + b[k] * j);
        let fits = level.block(host, p).is_some_and(|b| host.block_in_tag(b, PICKAXE) == Some(true))
            && hardness(p).is_some_and(|h| (0.0..=limit).contains(&h));
        if fits {
            out.push(p);
        }
    }
    out
}

/// A block is about to break: a Batch Job brings its neighbours, and Direct Memory Access sends what drops
/// straight to the player.
pub fn break_block(host: &mut dyn ServerHost, event: &mut BreakBlockEvent<'_>) -> Flow {
    if BATCH.load(Ordering::Relaxed) {
        return Flow::Continue;
    }
    let Some(player) = host.players().acting_player() else {
        return Flow::Continue;
    };
    let (Some(held), Some(level)) = (held(&*host, player), player.level(&*host)) else {
        return Flow::Continue;
    };
    let (v, g) = (held.version, &held.gear);
    if g.detached {
        if let Some(block) = level.block(&*host, event.pos).filter(|b| host.block_in_tag(*b, PICKAXE) == Some(true)) {
            crate::detached::dug(player.uuid(), &block.id(&*host), event.pos);
        }
        return Flow::Continue;
    }
    if !g.open || !held.powered() {
        return Flow::Continue;
    }
    let direct = g.has(gear::DIRECT_MEMORY);
    let alone = !g.forked(v, gear::BATCH_JOB)
        || g.mode == gear::MODE_SINGLE
        || player.entity().is_shift_key_down(&*host) == Some(true);
    let mut blocks = if alone { Vec::new() } else { job(&*host, level, player, event.pos, g.mode) };
    if blocks.is_empty() && !direct {
        return Flow::Continue;
    }
    // Only as many as it has the power and the life left for.
    let afford = (g.charge / g.action_cost(v)).max(1) as usize;
    let life = gear::version(v).durability.saturating_sub(held.stack.damage() + 1) as usize;
    blocks.truncate(afford.min(life).saturating_sub(1));
    BATCH.store(true, Ordering::Relaxed);
    player.destroy_block(host, event.pos, direct);
    for pos in blocks {
        player.destroy_block(host, pos, direct);
    }
    BATCH.store(false, Ordering::Relaxed);
    Flow::Cancel
}

/// A detached blade breaks a block for its player: it drops, wears and counts as if they had.
pub fn break_for(host: &mut dyn ServerHost, player: PlayerRef, pos: [i32; 3], direct: bool) {
    BATCH.store(true, Ordering::Relaxed);
    player.destroy_block(host, pos, direct);
    BATCH.store(false, Ordering::Relaxed);
}

pub fn destroyed(host: &mut dyn ServerHost, event: &PlayerDestroyedBlockEvent) {
    if let Some(player) = host.players().acting_player()
        && held(&*host, player).is_some()
    {
        happened(Event::Mined { player: player.uuid(), block: event.state.block().id(&*host) });
    }
}

// --- the end of the tick ---------------------------------------------------------------------------------

/// The end of a level's tick: what its players did with their gear is paid for and remembered.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    if let Some(time) = level.game_time(&*host) {
        NOW.store(time, Ordering::Relaxed);
    }
    let now = now();
    let mut here: Vec<(PlayerRef, Vec<Event>)> = Vec::new();
    let all = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(|e| e.into_inner()));
    for event in all {
        let uuid = match &event {
            Event::Hit { player } | Event::Sweep { player, .. } | Event::Mined { player, .. } | Event::Killed { player, .. } => *player,
        };
        let Some(player) = host.player(uuid) else {
            continue;
        };
        // A player in another level waits for that level's tick.
        if player.level(&*host) != Some(level) {
            happened(event);
            continue;
        }
        match here.iter_mut().find(|(p, _)| *p == player) {
            Some((_, events)) => events.push(event),
            None => here.push((player, vec![event])),
        }
    }
    for (player, events) in here {
        for event in &events {
            if let Event::Sweep { target, .. } = event {
                sweep(host, level, player, *target);
            }
        }
        // What the sweep finished off belongs to this tick too.
        let mut events = events;
        let mut later = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
        let (mine, rest): (Vec<Event>, Vec<Event>) =
            std::mem::take(&mut *later).into_iter().partition(|e| matches!(e, Event::Killed { player: p, .. } if *p == player.uuid()));
        *later = rest;
        drop(later);
        events.extend(mine);
        settle(host, player, &events, now);
    }
    crate::detached::tick(host, level, now);
}

fn settle(host: &mut dyn ServerHost, player: PlayerRef, events: &[Event], now: i64) {
    let mut learned: Vec<String> = Vec::new();
    let mut overheated = false;
    change(host, player, |g, v| {
        let mut work = 0;
        for event in events {
            match event {
                Event::Hit { .. } => {
                    work += 1;
                    g.snap = false;
                }
                Event::Mined { block, .. } => {
                    work += 1;
                    let key = format!("block:{block}");
                    if g.practise(&key, 1) {
                        learned.push(key);
                    }
                }
                Event::Killed { kind, .. } => {
                    let key = format!("mob:{kind}");
                    if g.practise(&key, 1) {
                        learned.push(key);
                    }
                    if v >= 3 && g.has(gear::REGENERATIVE) {
                        g.charge = (g.charge + gear::REGEN_KILL).min(g.capacity(v));
                    }
                }
                Event::Sweep { .. } => {}
            }
        }
        overheated = g.work(v, work, now);
        true
    });
    if overheated {
        say(host, player, "overheated", vec![], "red");
        sound(host, player, "minecraft:block.fire.extinguish", 0.6, 1.2);
    }
    if let Some(key) = learned.first() {
        say(host, player, "learned", vec![habit_name(key)], "aqua");
        sound(host, player, "minecraft:block.note_block.chime", 0.7, 1.4);
    }
}

pub fn forget_all() {
    EVENTS.lock().unwrap_or_else(|e| e.into_inner()).clear();
    crate::detached::forget_all();
}

// --- what the stack alone decides ------------------------------------------------------------------------

/// Its attack damage and speed. Worn out, it hits as a bare hand does.
pub fn attributes(event: &mut ItemAttributeModifierEvent<'_>) {
    let Some(version) = version_in(event.stack) else {
        return;
    };
    let id = |name: &str| Identifier::parse(name).ok();
    let (Some(damage), Some(speed), Some(base_damage), Some(base_speed)) = (
        id("minecraft:attack_damage"),
        id("minecraft:attack_speed"),
        id("minecraft:base_attack_damage"),
        id("minecraft:base_attack_speed"),
    ) else {
        return;
    };
    event.modifiers.remove_all_for(&damage);
    event.modifiers.remove_all_for(&speed);
    if gear::shut_down(event.stack, version) {
        return;
    }
    let gear = gear::read(event.stack, version);
    // A player has 1 damage and 4 attacks a second with nothing in hand.
    let add = |id: Identifier, amount: f64| AttributeModifier::new(id, amount, AttributeOperation::AddValue);
    event.modifiers.replace(damage, add(base_damage, gear.damage(version) - 1.0), EquipmentSlotGroup::MainHand);
    event.modifiers.replace(speed, add(base_speed, gear.attack_speed(version) - 4.0), EquipmentSlotGroup::MainHand);
}

/// Lossless / Lossy: Silk Touch or Fortune while it digs, without an enchantment.
pub fn enchantments(event: &mut GetEnchantmentLevelEvent<'_>) {
    let Some(version) = version_in(event.stack) else {
        return;
    };
    let gear = gear::read(event.stack, version);
    if !gear.has(gear::LOSSLESS_LOSSY) || gear.loot == gear::LOOT_PLAIN || !gear.open || !gear.powered(version) {
        return;
    }
    let (Ok(silk), Ok(fortune)) = (Identifier::parse("minecraft:silk_touch"), Identifier::parse("minecraft:fortune")) else {
        return;
    };
    if gear.loot == gear::LOOT_LOSSLESS {
        event.enchantments.set(silk, 1);
        event.enchantments.set(fortune, 0);
    } else {
        let level = event.enchantments.level(&fortune).max(3);
        event.enchantments.set(silk, 0);
        event.enchantments.set(fortune, level);
    }
}

// --- the item --------------------------------------------------------------------------------------------

pub struct SwitchbladePart;

const GREEN: u32 = 0xFF55FF55;
const AQUA: u32 = 0xFF55FFFF;
const GRAY: u32 = 0xFFAAAAAA;
const GOLD: u32 = 0xFFFFAA00;
const RED: u32 = 0xFFFF5555;

fn tr(key: &str, args: Vec<Text>) -> Text {
    Text::translate(&format!("{MOD}.gear.{key}"), args)
}

fn num(n: impl ToString) -> Text {
    Text::literal(n.to_string())
}

pub fn patch_name(patch: usize) -> Text {
    tr(&format!("patch.{}", gear::PATCHES[patch].id), vec![])
}

pub fn part_name(name: &str) -> Text {
    Text::translate(&format!("item.{MOD}.{name}"), vec![])
}

/// The name of a key from its id (`key.keyboard.r`): the language's, else the letter it ends in.
fn key_name(id: &str, translated: &str) -> String {
    if translated != id {
        return translated.to_owned();
    }
    id.rsplit('.').next().unwrap_or(id).to_uppercase()
}

/// The key one of our bindings is on now. (A `keybind` text finds only the game's own bindings: it shows a mod's by
/// name, not by key.)
fn bound(host: &dyn ClientHost, binding: &str) -> Text {
    let Some((id, held)) = host.mod_key(MOD, binding) else {
        return Text::translate(&format!("key.{MOD}.{binding}"), vec![]);
    };
    let translated = host.text_string(&Text::translate(&id, vec![])).unwrap_or_else(|_| id.clone());
    let with: String = [(1, "Shift + "), (2, "Ctrl + "), (4, "Alt + ")]
        .iter()
        .filter(|(bit, _)| held.bits & bit != 0)
        .map(|(_, name)| *name)
        .collect();
    Text::literal(with + &key_name(&id, &translated))
}

/// The tooltip's lines: what it is, what it runs on, what's been fitted, and what it has learned.
fn describe(host: &dyn ClientHost, held: &Held) -> Vec<(Text, u32)> {
    let (g, v) = (&held.gear, held.version);
    let mut lines = vec![(
        tr("version", vec![Text::literal(g.version_text(v)), tr(if g.open { "open" } else { "closed" }, vec![])]),
        GREEN,
    )];
    if held.shut_down() {
        lines.push((tr("worn_out", vec![]), RED));
    }
    if v >= 2 {
        let fe = |n: i32| Text::literal(util::fe(i64::from(n)));
        lines.push((tr("charge", vec![fe(g.charge), fe(g.capacity(v))]), if g.charge > 0 { AQUA } else { RED }));
        lines.push((tr("overclock", vec![num(g.overclock), num(gear::version(v).max_overclock)]), AQUA));
        let parts: Vec<&String> = g.parts.iter().filter(|p| !p.is_empty()).collect();
        for part in parts {
            lines.push((tr("part", vec![part_name(part)]), GRAY));
        }
    }
    let key = |id: &str| bound(host, id);
    for i in (0..gear::PATCHES.len()).filter(|i| g.has(*i)) {
        lines.push(match i {
            gear::TURBO_BUTTON => (tr("patch_key", vec![patch_name(i), key(KEY_TURBO)]), GOLD),
            gear::DETACHED => (tr("patch_key", vec![patch_name(i), key(KEY_DETACH)]), GOLD),
            _ => (tr("patch", vec![patch_name(i)]), GOLD),
        });
    }
    for (key, _) in g.habits() {
        lines.push((tr("habit", vec![habit_name(key)]), AQUA));
    }
    lines.push((tr("how", vec![key(KEY_FOLD)]), GRAY));
    if v >= 2 {
        lines.push((tr("panel", vec![key(KEY_PANEL)]), GRAY));
    }
    lines
}

impl SwitchbladePart {
    /// A right click: crouching folds it, and a closed Blade Server lunges.
    fn used(&self, host: HostSide, hand: Hand, player: u128) -> Option<InteractionResult> {
        if hand != Hand::Main {
            return None;
        }
        match host {
            HostSide::Server(host) => {
                let player = host.player(player)?;
                if player.entity().is_shift_key_down(&*host) == Some(true) {
                    fold(host, player, None);
                    return Some(InteractionResult::Consume);
                }
                let held = held(&*host, player)?;
                // Not a swing: that would start the attack's cooldown over, and the thrust is meant to land hard.
                (can_lunge(&held, now()) && lunge(host, player, &held)).then_some(InteractionResult::Consume)
            }
            HostSide::Client(host) => {
                let me = host.local_player()?;
                if me.entity().is_shift_key_down(&*host) == Some(true) {
                    return Some(InteractionResult::Consume);
                }
                let now = host.clock().map_or(0, |c| c.game_time);
                can_lunge(&held(&*host, me)?, now).then_some(InteractionResult::Consume)
            }
        }
    }
}

#[mod_api::horizon_part]
impl ItemPart for SwitchbladePart {
    fn use_item(&self, host: HostSide, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        self.used(host, event.hand, event.player)
    }

    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        self.used(host, event.hand, event.player)
    }

    /// It never breaks: the wear stops one short, and it shuts down until it's repaired.
    fn damage_item(&self, _host: &mut dyn ServerHost, event: &mut DamageItemEvent<'_>) -> Flow {
        if let Some(version) = version_in(event.stack) {
            let left = gear::version(version).durability as i32 - 1 - event.stack.damage() as i32;
            event.amount = event.amount.min(left.max(0));
        }
        Flow::Continue
    }

    /// Things that run out by themselves: the turbo, the overheating, the detached blades.
    fn inventory_tick(&self, host: &mut dyn ServerHost, event: &mut InventoryTickEvent<'_>) {
        let Some(version) = version_in(event.stack) else {
            return;
        };
        let mut gear = gear::read(event.stack, version);
        if !(gear.hot || gear.turbo || gear.detached) {
            return;
        }
        let now = now();
        let cooled = gear.hot && gear.heat_now(now) <= gear::COOL_ENOUGH;
        let turbo_over = gear.turbo && !(0..gear::TURBO_TICKS).contains(&(now - gear.turbo_at));
        let blades_back = gear.detached && !(0..gear::DETACH_TICKS).contains(&(now - gear.detach_at));
        if !(cooled || turbo_over || blades_back) {
            return;
        }
        gear.hot &= !cooled;
        gear.turbo &= !turbo_over;
        gear.detached &= !blades_back;
        let (Some(player), Ok(slot)) = (host.players().acting_player(), u32::try_from(event.slot)) else {
            return;
        };
        let mut stack = event.stack.clone();
        gear::write(&mut stack, gear, version);
        let _ = player.update_inventory_slot(host, slot, stack);
        if cooled && event.selected {
            say(host, player, "cooled", vec![], "green");
        }
        if turbo_over && event.selected {
            sound(host, player, "minecraft:block.beacon.deactivate", 0.4, 2.0);
        }
    }

    fn tooltip(&self, host: &dyn ClientHost, event: &mut TooltipEvent<'_>) {
        if let Some(held) = Held::of(event.stack.clone()) {
            for (text, argb) in describe(host, &held) {
                event.lines.push((text, util::tooltip_color(argb)));
            }
        }
    }

    /// Its charge, as a second bar just above the one the game draws for wear.
    fn item_decorations(&self, _host: &dyn ClientHost, event: &mut ItemDecorationsEvent<'_>) {
        let Some(version) = version_in(event.stack) else {
            return;
        };
        let gear = gear::read(event.stack, version);
        let capacity = gear.capacity(version);
        if capacity > 0 && gear.charge < capacity {
            let width = (13.0 * gear.charge as f32 / capacity as f32).ceil();
            event.draw.fill([event.x + 2.0, event.y + 11.0, 13.0, 2.0], 0xFF000000);
            event.draw.fill([event.x + 2.0, event.y + 11.0, width, 1.0], if gear.hot { 0xFFFF5540 } else { 0xFF40C8FF });
        }
    }

    /// Folding, charging and heating don't lower the hand: it's the same thing in it.
    fn should_cause_reequip_animation(&self, _host: &dyn ClientHost, event: &mut ShouldCauseReequipAnimationEvent<'_>) {
        if !event.slot_changed && event.old.is_some_and(|old| old.item() == event.stack.item()) {
            event.reequip = false;
        }
    }

    /// Nor do they start the block being dug over.
    fn should_cause_block_break_reset(&self, _host: &dyn ClientHost, event: &mut ShouldCauseBlockBreakResetEvent<'_>) {
        if event.held.is_some_and(|held| held.item() == event.stack.item()) {
            event.reset = false;
        }
    }
}

// --- the client ------------------------------------------------------------------------------------------

/// Actions waiting for the next client tick (screens can't send).
static PENDING: Mutex<Vec<Action>> = Mutex::new(Vec::new());

pub fn queue(action: i32, value: i32) {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).push(Action { action, value });
}

/// How long the crosshair has asked for the other shape, and when a fold was last asked for.
static WANTS: Mutex<(u32, i64)> = Mutex::new((0, 0));

pub fn client_tick(host: &mut dyn ClientHost) {
    for (id, action) in [(KEY_FOLD, FOLD), (KEY_TURBO, TURBO), (KEY_DETACH, DETACH)] {
        if host.consume_click(MOD, id) {
            queue(action, 0);
        }
    }
    if let Some(open) = wanted_shape(&*host) {
        queue(FOLD, if open { 1 } else { 2 });
    }
    let actions = std::mem::take(&mut *PENDING.lock().unwrap_or_else(|e| e.into_inner()));
    // The Gear Panel's come while its screen is open, so this can't ask `playing`.
    if actions.is_empty() || host.local_player().is_none() {
        return;
    }
    if let Some(token) = TO_SERVER.get() {
        for a in actions {
            let _ = token.send(host, &a);
        }
    }
}

/// The shape a Managed Switchblade should take for what its player is looking at, when it isn't in it: open for
/// rock being dug and for a crowd, closed for one enemy.
fn wanted_shape(host: &dyn ClientHost) -> Option<bool> {
    let me = host.local_player()?;
    let held = held(host, me)?;
    let now = host.clock()?.game_time;
    let g = &held.gear;
    if held.version < 2 || g.manual || !held.powered() || g.folding(now) || g.detached {
        return None;
    }
    let attacking = matches!(host.mapping("key.attack"), Ok(Some(key)) if key.down);
    let want = match host.crosshair_target()? {
        CrosshairTarget::Block { state, .. } => {
            (attacking && host.block_in_tag(state.block(), PICKAXE) == Some(true)).then_some(true)
        }
        CrosshairTarget::Entity { entity, .. } => {
            // A client can't ask a mob whether it's alive (`living` is the local player's alone there).
            let hostile = |e: EntityRef| e.kind(host).is_some_and(|k| host.entity_type_is_enemy(&k.id(host)));
            hostile(entity).then(|| {
                let Some(at) = entity.position(host) else {
                    return false;
                };
                let (lo, hi) = (at.map(|v| v - 2.5), at.map(|v| v + 2.5));
                let near = me.level(host).and_then(|l| l.entities_in(host, lo, hi)).unwrap_or_default();
                near.into_iter().filter(|e| hostile(*e)).count() >= 3
            })
        }
        _ => None,
    };
    let mut wants = WANTS.lock().unwrap_or_else(|e| e.into_inner());
    match want {
        Some(open) if open != g.open => {
            wants.0 += 1;
            // Two ticks of looking at it, and time for the server to answer the last one.
            if wants.0 >= 2 && !(0..10).contains(&(now - wants.1)) {
                *wants = (0, now);
                return Some(open);
            }
            None
        }
        _ => {
            wants.0 = 0;
            None
        }
    }
}

// --- /jg gear --------------------------------------------------------------------------------------------

pub fn usages() -> Vec<mod_api::Command> {
    ["jg gear info", "jg gear set <key:word> <value:integer>", "jg gear fit <key:word>", "jg gear part <kit:word>",
     "jg gear practise <kit:word> <key:word> <value:integer>"]
        .map(|usage| mod_api::Command::op(usage, 2))
        .to_vec()
}

/// `jg gear ...`: reads or sets what the held gear remembers.
pub fn run(
    host: &mut dyn ServerHost,
    literals: &[&str],
    kit: Option<&str>,
    key: Option<&str>,
    value: Option<i32>,
    player: Option<PlayerRef>,
) -> Option<Text> {
    let ["jg", "gear", what] = literals else {
        return None;
    };
    let hold = Some(Text::literal("Hold a Switchblade."));
    let Some(player) = player else {
        return hold;
    };
    if held(&*host, player).is_none() {
        return hold;
    }
    let mut problem = None;
    let (value, now) = (value.unwrap_or(0), now());
    if *what != "info" {
        change(host, player, |g, v| {
            match (*what, key.unwrap_or("")) {
                ("set", "charge") => g.charge = value.clamp(0, g.capacity(v)),
                ("set", "heat") => {
                    (g.heat, g.heat_at) = (value.clamp(0, 100) as f32, now);
                    g.hot = value >= 100;
                }
                ("set", "overclock") => g.overclock = value.clamp(0, i32::from(gear::version(v).max_overclock)) as u8,
                ("set", "mode") => g.mode = value.clamp(0, 2) as u8,
                ("set", "loot") => g.loot = value.clamp(0, 2) as u8,
                ("set", "manual") => g.manual = value != 0,
                ("set", "ready") => (g.turbo_at, g.detach_at) = (-10_000, -10_000),
                ("fit", id) => match gear::patch_by_id(id) {
                    Some(patch) => g.fit(patch),
                    None => problem = Some(format!("No patch called {id}.")),
                },
                ("part", _) => {
                    let name = kit.unwrap_or("");
                    let kind = crate::content::part(&format!("{MOD}:{name}")).map(|p| p.kind);
                    match gear::PART_KINDS.iter().position(|k| Some(*k) == kind) {
                        Some(slot) => g.parts[slot] = name.to_owned(),
                        None => problem = Some(format!("{name} doesn't fit.")),
                    }
                }
                ("practise", name) => {
                    g.practise(&format!("{}:minecraft:{name}", kit.unwrap_or("block")), value);
                }
                (_, key) => problem = Some(format!("Nothing called {key}.")),
            }
            true
        });
    }
    let held = held(&*host, player)?;
    let (g, v) = (&held.gear, held.version);
    Some(Text::literal(problem.unwrap_or_else(|| {
        format!(
            "v{} {} | wear {}/{} | {}/{} FE | heat {:.0}{} cooling {:.1}/s | overclock {} (counts {}) | damage {} speed {:.2} | \
             mode {} loot {} manual {} | parts {:?} | patches {} | turbo {} detached {} | counts {:?} | habits {:?}",
            g.version_text(v),
            if g.open { "open" } else { "closed" },
            held.stack.damage(),
            gear::version(v).durability,
            g.charge,
            g.capacity(v),
            g.heat_now(now),
            if g.hot { " HOT" } else { "" },
            g.cooling(),
            g.overclock,
            g.step(v),
            g.damage(v),
            g.attack_speed(v),
            g.mode,
            g.loot,
            g.manual,
            g.parts,
            (0..gear::PATCHES.len()).filter(|&i| g.has(i)).map(|i| gear::PATCHES[i].id).collect::<Vec<_>>().join(" "),
            g.turbo,
            g.detached,
            g.counts,
            g.habits(),
        )
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ores_in_stone_and_deepslate_are_one_vein() {
        assert_eq!(vein_name("minecraft:deepslate_iron_ore"), vein_name("minecraft:iron_ore"));
        assert_ne!(vein_name("minecraft:gold_ore"), vein_name("minecraft:iron_ore"));
    }

    #[test]
    fn keys_are_named_by_the_language_or_their_letter() {
        assert_eq!(key_name("key.keyboard.r", "key.keyboard.r"), "R");
        assert_eq!(key_name("key.keyboard.space", "Space"), "Space");
        assert_eq!(key_name("key.keyboard.unknown", "Not Bound"), "Not Bound");
    }

    #[test]
    fn a_wide_arc_reaches_a_block_further() {
        let (near, far) = (sweep_reach(false), sweep_reach(true));
        assert_eq!((far.0 - near.0, far.1 - near.1), (1.0, 1.0));
    }
}
