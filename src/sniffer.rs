//! The Packet Sniffer and its upgrade, the Deep Packet Inspector (`PacketSnifferItem`): hold use on a mob, a
//! block or nothing at all (the biome underfoot) to sniff research data into the buffer, then use it on a rack
//! to upload the buffer into that network's drives and tapes. The buffer is the stack's
//! `juicetersgrid:stored_kb`, as a drive's data is.

use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};

use mod_api::{
    BlockPart, ClientHost, ClipBlock, ClipFluid, EntityRef, Hand, Host, HostSide, InteractionResult, ItemBarEvent,
    ItemPart, ItemStack, LevelRef, LivingEntityUseItemFinishEvent, ModParticle, OnUseTickEvent, ParticleKey,
    ParticleOptions, ParticleProvider, ServerHost, SoundSource, Text, TooltipEvent, UseAnimation,
    UseAnimationEvent, UseDurationEvent, UseItemOnEvent, UseOnEvent,
};

use crate::data;
use crate::research::{self, ScanKind};
use crate::util::{self, MOD};

/// `PacketSnifferItem.BAR_COLOR`.
const BAR_COLOR: u32 = 0x38D860;
pub const PARTICLE: &str = "juicetersgrid:data_bit";

/// A sniffer's numbers (`JGItems`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub buffer_kb: i64,
    pub scan_ticks: i32,
    pub range: f64,
    pub research: Option<&'static str>,
}

pub const SNIFFERS: [(&str, Spec); 2] = [
    ("packet_sniffer", Spec { buffer_kb: 64, scan_ticks: 20, range: 8.0, research: None }),
    ("deep_packet_inspector", Spec { buffer_kb: 256, scan_ticks: 10, range: 16.0, research: Some("deep_packet") }),
];

pub fn spec(item_id: &str) -> Option<Spec> {
    let name = item_id.strip_prefix(MOD)?.strip_prefix(':')?;
    SNIFFERS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

fn spec_of(host: &dyn Host, stack: &ItemStack) -> Option<Spec> {
    spec(&stack.item().id(host))
}

// --- what a scan finds --------------------------------------------------------------------------------

/// What a scan found: a key for the scan history, a name to show, where the bits come from.
pub struct Target {
    pub kind: ScanKind,
    pub key: String,
    pub name: Text,
    pub pos: [f64; 3],
    pub spread: f64,
}

fn add(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn scale(a: [f64; 3], s: f64) -> [f64; 3] {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

/// Where the segment from `from` to `to` enters the box, as `AABB.clip` finds it (none from inside).
pub fn clip_box(from: [f64; 3], to: [f64; 3], min: [f64; 3], max: [f64; 3]) -> Option<[f64; 3]> {
    let (mut enter, mut leave) = (0.0f64, 1.0f64);
    let mut from_inside = true;
    for i in 0..3 {
        let d = to[i] - from[i];
        if from[i] < min[i] || from[i] > max[i] {
            from_inside = false;
        }
        if d.abs() < 1e-12 {
            if from[i] < min[i] || from[i] > max[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((min[i] - from[i]) / d, (max[i] - from[i]) / d);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    (!from_inside && enter <= leave).then(|| add(from, scale([to[0] - from[0], to[1] - from[1], to[2] - from[2]], enter)))
}

fn translated(prefix: &str, id: &str) -> Text {
    let (ns, path) = id.split_once(':').unwrap_or(("minecraft", id));
    Text::translate(&format!("{prefix}.{ns}.{path}"), vec![])
}

/// `PacketSnifferItem.target`: the nearest living mob or block under the crosshair within `range`, else the
/// biome underfoot.
pub fn target(host: &dyn Host, level: LevelRef, player: EntityRef, range: f64) -> Option<Target> {
    let eye = player.eye_position(host)?;
    let look = player.view_vector(host)?;
    let end = add(eye, scale(look, range));
    let block = level.clip(host, eye, end, ClipBlock::Outline, ClipFluid::None).filter(|hit| !hit.miss);
    let mut best = block.as_ref().map_or(range * range, |hit| dist2(hit.location, eye));

    let mut found: Option<(EntityRef, [[f64; 3]; 2])> = None;
    if let Some([lo, hi]) = player.bounding_box(host) {
        let reach = scale(look, range);
        let min = [0, 1, 2].map(|i| lo[i] + reach[i].min(0.0) - 1.0);
        let max = [0, 1, 2].map(|i| hi[i] + reach[i].max(0.0) + 1.0);
        for e in level.entities_in(host, min, max).unwrap_or_default() {
            if e.id() == player.id() || host.living(e).is_none() {
                continue;
            }
            let Some([a, b]) = e.bounding_box(host) else {
                continue;
            };
            let grown = ([a[0] - 0.3, a[1] - 0.3, a[2] - 0.3], [b[0] + 0.3, b[1] + 0.3, b[2] + 0.3]);
            if let Some(at) = clip_box(eye, end, grown.0, grown.1) {
                let d = dist2(at, eye);
                if d < best {
                    best = d;
                    found = Some((e, [a, b]));
                }
            }
        }
    }
    if let Some((e, [a, b])) = found {
        let id = e.kind(host).map(|k| k.id(host)).unwrap_or_else(|| "minecraft:unknown".into());
        let center = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0];
        return Some(Target {
            kind: ScanKind::Mob,
            key: format!("mob:{id}"),
            name: translated("entity", &id),
            pos: center,
            spread: (b[0] - a[0]).max(0.4),
        });
    }
    if let Some(hit) = block {
        let id = level.block(host, hit.block)?.id(host);
        return Some(Target {
            kind: ScanKind::Block,
            key: format!("block:{id}"),
            name: translated("block", &id),
            pos: hit.location,
            spread: 0.5,
        });
    }
    let feet = player.position(host)?.map(|v| v.floor() as i32);
    let id = level.biome_at(host, feet).unwrap_or_else(|| "unknown".into());
    let name = if id.contains(':') { translated("biome", &id) } else { Text::literal(id.clone()) };
    Some(Target {
        kind: ScanKind::Biome,
        key: format!("biome:{id}"),
        name: Text::translate(&format!("{MOD}.sniffer.biome"), vec![name]),
        pos: add(eye, scale(look, 3.0)),
        spread: 2.5,
    })
}

// --- scanning (server) ---------------------------------------------------------------------------------

fn styled(text: Text, color: &str) -> Text {
    let mut style = mod_api::text::TextStyle::default();
    style.color = Some(color.to_owned());
    text.with_style(style)
}

fn tr(key: &str, args: Vec<Text>) -> Text {
    Text::translate(&format!("{MOD}.{key}"), args)
}

fn num(n: i64) -> Text {
    Text::literal(n.to_string())
}

/// Players with a menu open, other than their inventory: the block they clicked opened it (Horizon's block use
/// hooks run on the server alone, so the client went on to use the sniffer too). `container_menu` can't say:
/// it refuses the acting player inside these hooks.
static IN_MENU: Mutex<BTreeSet<u128>> = Mutex::new(BTreeSet::new());

pub fn menu_opened(player: u128) {
    IN_MENU.lock().unwrap_or_else(|e| e.into_inner()).insert(player);
}

pub fn menu_closed(player: u128) {
    IN_MENU.lock().unwrap_or_else(|e| e.into_inner()).remove(&player);
}

pub fn forget_menus() {
    IN_MENU.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

fn menu_open(player: mod_api::PlayerRef) -> bool {
    IN_MENU.lock().unwrap_or_else(|e| e.into_inner()).contains(&player.uuid())
}

/// A scan doesn't start behind a menu the same click opened.
pub fn start_scan(host: &dyn ServerHost, stack: &ItemStack) -> bool {
    if spec_of(host, stack).is_none() {
        return true;
    }
    host.players().acting_player().is_none_or(|p| !menu_open(p))
}

/// `PacketSnifferItem.scan`, when a hold-to-scan ends: credits the scan to the sniffer's buffer and the
/// player's scan history.
pub fn finish_scan(host: &mut dyn ServerHost, event: &mut LivingEntityUseItemFinishEvent<'_>) {
    let Some(spec) = spec_of(&*host, event.stack) else {
        return;
    };
    let Some(player) = host.players().acting_player() else {
        return;
    };
    if event.entity.is_some_and(|id| id as u32 != player.entity().id()) || menu_open(player) {
        return;
    }
    let Some(level) = player.level(&*host) else {
        return;
    };
    let Some(target) = target(&*host, level, player.entity(), spec.range) else {
        return;
    };
    let uuid = player.uuid();
    let before = research::of(host, uuid).scan_count(&target.key);
    let reward = research::reward(target.kind, before);
    let stored = data::stored_on(event.stack);
    let at = player.entity().position(&*host).unwrap_or_default().map(|v| v.floor() + 0.5);
    if reward <= 0 {
        let _ = player.action_bar(host, styled(tr("sniffer.nothing", vec![target.name]), "gray"));
        level.play_sound(host, "minecraft:block.note_block.bit", at, SoundSource::Players, 0.4, 0.6);
        return;
    }
    if stored >= spec.buffer_kb {
        let _ = player.action_bar(host, styled(tr("sniffer.full", vec![]), "yellow"));
        return;
    }
    let first = before == 0;
    let added = reward.min(spec.buffer_kb - stored);
    *event.result = Some(data::with_stored(event.stack.clone(), stored + added));
    let key = target.key.clone();
    research::update(host, uuid, |r| r.record_scan(&key));
    let line = tr(
        if first { "sniffer.new" } else { "sniffer.again" },
        vec![num(added), target.name, num(stored + added), num(spec.buffer_kb)],
    );
    let _ = player.action_bar(host, styled(line, if first { "green" } else { "dark_green" }));
    level.play_sound(host, "minecraft:block.note_block.bit", at, SoundSource::Players, 0.6, if first { 2.0 } else { 1.4 });
}

// --- uploading (server) --------------------------------------------------------------------------------

/// `PacketSnifferItem.upload`: moves a sniffer's buffer into the network of the rack at `lower`.
fn upload(host: &mut dyn ServerHost, player: u128, hand: Hand, stack: &ItemStack, lower: [i32; 3]) {
    let Some(p) = host.player(player) else {
        return;
    };
    let stored = data::stored_on(stack);
    if stored <= 0 {
        let _ = p.action_bar(host, styled(tr("sniffer.empty", vec![]), "gray"));
        return;
    }
    let moved = data::insert(host, lower, stored);
    if moved <= 0 {
        let _ = p.action_bar(host, styled(tr("sniffer.no_storage", vec![]), "yellow"));
        return;
    }
    if let Some(living) = host.living(p.entity()) {
        let _ = living.set_hand_item(host, hand, Some(data::with_stored(stack.clone(), stored - moved)));
    }
    let (net_stored, capacity) = data::network_totals(host, lower);
    let line = tr("sniffer.uploaded", vec![num(moved), num(net_stored), num(capacity)]);
    let _ = p.action_bar(host, styled(line, "green"));
    if let Some(level) = util::level_now(host) {
        let center = [lower[0] as f64 + 0.5, lower[1] as f64 + 0.5, lower[2] as f64 + 0.5];
        level.play_sound(host, "minecraft:block.note_block.bit", center, SoundSource::Blocks, 0.7, 1.0);
        level.play_sound(host, "minecraft:block.note_block.bit", center, SoundSource::Blocks, 0.7, 1.5);
    }
}

/// A rack used with a sniffer takes its buffer (`RackBlock.useItemOn`).
pub struct UploadPart;

#[mod_api::horizon_part]
impl BlockPart for UploadPart {
    fn use_item_on(&self, host: &mut dyn ServerHost, event: &mut UseItemOnEvent<'_>) -> Option<InteractionResult> {
        let click = event.click;
        let stack = click.stack?;
        spec_of(&*host, stack)?;
        let lower = research::rack_at(host, click.pos)?;
        upload(host, click.player, click.hand, stack, lower);
        Some(InteractionResult::Success)
    }
}

// --- the item ------------------------------------------------------------------------------------------

pub struct SnifferItem {
    pub spec: Spec,
}

static PARTICLE_KEY: OnceLock<ParticleKey> = OnceLock::new();

pub fn set_particle_key(key: ParticleKey) {
    let _ = PARTICLE_KEY.set(key);
}

/// A cheap random number in `[0, 1)` for particle spread.
fn random() -> f64 {
    static SEED: AtomicU64 = AtomicU64::new(0x9E37_79B9_7F4A_7C15);
    let mut x = SEED.load(Ordering::Relaxed);
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    SEED.store(x, Ordering::Relaxed);
    (x >> 11) as f64 / (1u64 << 53) as f64
}

/// Client: bits stream from the target into the sniffer in hand (`PacketSnifferItem.onUseTick`).
fn stream_bits(host: &mut dyn ClientHost, spec: &Spec, entity: Option<i32>, remaining: i32) {
    if remaining % 2 != 0 {
        return;
    }
    let Some(key) = PARTICLE_KEY.get().copied() else {
        return;
    };
    let Some(me) = host.local_player() else {
        return;
    };
    let body = me.entity();
    if entity.is_some_and(|id| id as u32 != body.id()) {
        return;
    }
    let host_ref: &dyn Host = &*host;
    let Some(level) = me.level(host_ref) else {
        return;
    };
    let Some(target) = target(host_ref, level, body, spec.range) else {
        return;
    };
    let (Some(eye), Some(look)) = (body.eye_position(host_ref), body.view_vector(host_ref)) else {
        return;
    };
    let main_hand = host_ref.living(body).and_then(|l| l.used_item_hand(host_ref)).unwrap_or(Hand::Main) == Hand::Main;
    let flat = (look[0] * look[0] + look[2] * look[2]).sqrt().max(1e-6);
    let right = [-look[2] / flat, 0.0, look[0] / flat];
    let side = if main_hand { 0.32 } else { -0.32 };
    let hand = add(add(add(eye, scale(look, 0.7)), scale(right, side)), [0.0, -0.28, 0.0]);
    let options = ParticleOptions::simple(key);
    for _ in 0..4 {
        let jitter = [0, 1, 2].map(|_| (random() - 0.5) * target.spread);
        let from = add(target.pos, jitter);
        let trip = [hand[0] - from[0], hand[1] - from[1], hand[2] - from[2]];
        let _ = host.add_particle(&options, from, trip);
    }
}

/// Whether the block at `pos` is a rack, read on the client.
fn rack_on_client(host: &dyn ClientHost, pos: [i32; 3]) -> bool {
    let Some(me) = host.local_player() else {
        return false;
    };
    let host: &dyn Host = host;
    let Some(level) = me.level(host) else {
        return false;
    };
    let Some(id) = level.block(host, pos).map(|b| b.id(host)) else {
        return false;
    };
    [crate::rack::BLOCK, crate::server_rack::BLOCK].iter().any(|b| id == format!("{MOD}:{b}"))
}

#[mod_api::horizon_part]
impl ItemPart for SnifferItem {
    /// On a rack the click is the rack's (an upload, on the server), not the start of a scan: the client
    /// claims it too, as `RackBlock.useItemOn` does on both sides.
    fn use_on(&self, host: HostSide, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        match host {
            HostSide::Client(host) if rack_on_client(&*host, event.pos) => Some(InteractionResult::Success),
            _ => None,
        }
    }

    fn use_duration(&self, _host: &dyn Host, event: &mut UseDurationEvent<'_>) {
        event.duration = self.spec.scan_ticks;
    }

    fn use_animation(&self, _host: &dyn ClientHost, event: &mut UseAnimationEvent<'_>) {
        *event.animation = UseAnimation::Bow;
    }

    fn on_use_tick(&self, host: HostSide, event: &mut OnUseTickEvent<'_>) {
        if let HostSide::Client(host) = host {
            stream_bits(host, &self.spec, event.entity, event.remaining);
        }
    }

    fn item_bar(&self, _host: &dyn ClientHost, event: &mut ItemBarEvent<'_>) {
        let stored = data::stored_on(event.stack);
        if stored > 0 {
            let width = (13.0 * (stored as f64 / self.spec.buffer_kb as f64).min(1.0)).round() as i32;
            *event.bar = Some((width, BAR_COLOR));
        }
    }

    fn tooltip(&self, _host: &dyn ClientHost, event: &mut TooltipEvent<'_>) {
        let s = &self.spec;
        let stored = data::stored_on(event.stack);
        let mut line = |text: Text, argb: u32| event.lines.push((text, util::tooltip_color(argb)));
        line(tr("sniffer.buffer", vec![num(stored), num(s.buffer_kb)]), 0xFF55FF55);
        let seconds = Text::literal(format!("{:.1}", s.scan_ticks as f32 / 20.0));
        line(tr("sniffer.range", vec![num(s.range as i64), seconds]), 0xFF00AAAA);
        line(tr("sniffer.how", vec![]), 0xFFAAAAAA);
        line(tr("sniffer.how_upload", vec![]), 0xFFAAAAAA);
        if let Some(node) = s.research {
            let name = Text::translate(&format!("{MOD}.research.{node}.name"), vec![]);
            line(tr("part.researched", vec![name]), 0xFFFFAA00);
        }
    }
}

// --- /jg sniffer fill ----------------------------------------------------------------------------------

pub fn usages() -> Vec<mod_api::Command> {
    vec![mod_api::Command::op("jg sniffer fill <kb:integer>", 2)]
}

/// `jg sniffer fill <kb>`: sets the held sniffer's buffer.
pub fn run(host: &mut dyn ServerHost, literals: &[&str], kb: Option<i64>, source: Option<u128>) -> Option<Text> {
    let ["jg", "sniffer", "fill"] = literals else {
        return None;
    };
    let hold = || Some(Text::literal("Hold a Packet Sniffer."));
    let Some(player) = source.and_then(|p| host.player(p)) else {
        return hold();
    };
    let Some(living) = host.living(player.entity()) else {
        return hold();
    };
    let Some(stack) = living.hand_item(&*host, Hand::Main) else {
        return hold();
    };
    let Some(spec) = spec_of(&*host, &stack) else {
        return hold();
    };
    let kb = kb.unwrap_or(0).clamp(0, spec.buffer_kb);
    let _ = living.set_hand_item(host, Hand::Main, Some(data::with_stored(stack, kb)));
    Some(Text::literal(format!("Sniffer buffer set to {kb} KB.")))
}

// --- the data bit particle (`DataBitParticle`) ---------------------------------------------------------

/// A glowing 0 or 1 that flies from a scanned thing into the sniffer: it covers its spawn velocity (the whole
/// trip) over its life, speeding up as it goes, and fades out on arrival.
pub struct DataBit;

fn hash(p: [f64; 3]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for v in p {
        h ^= v.to_bits();
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^ (h >> 29)
}

impl ParticleProvider for DataBit {
    fn tick(&self, particle: &mut ModParticle) {
        if particle.state[3] == 0.0 {
            let start = particle.previous;
            particle.state = [start[0], start[1], start[2], 1.0];
            let h = hash(start);
            particle.lifetime = 12 + (h % 5) as i32;
            particle.size = 0.07 + ((h >> 8) % 1000) as f32 / 1000.0 * 0.03;
            let b = 0.8 + ((h >> 20) % 1000) as f32 / 1000.0 * 0.2;
            particle.rgba = [b, b, b, 1.0];
            particle.frame = ((h >> 40) % 2) as u32;
        }
        let life = particle.age as f64 / particle.lifetime.max(1) as f64;
        let t = life * life.sqrt();
        let v = particle.velocity;
        let s = particle.state;
        particle.position =
            [s[0] + v[0] * t, s[1] + v[1] * t + (t * std::f64::consts::PI).sin() * 0.15, s[2] + v[2] * t];
        particle.rgba[3] = if life > 0.75 { ((1.0 - life) * 4.0).max(0.0) as f32 } else { 1.0 };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sniffers_keep_the_java_numbers() {
        let s = spec("juicetersgrid:packet_sniffer").unwrap();
        assert_eq!((s.buffer_kb, s.scan_ticks, s.range), (64, 20, 8.0));
        let d = spec("juicetersgrid:deep_packet_inspector").unwrap();
        assert_eq!((d.buffer_kb, d.scan_ticks, d.range, d.research), (256, 10, 16.0, Some("deep_packet")));
        assert!(spec("minecraft:paper").is_none());
    }

    #[test]
    fn segments_enter_boxes_from_outside() {
        let hit = clip_box([0.0, 0.5, 0.5], [4.0, 0.5, 0.5], [2.0, 0.0, 0.0], [3.0, 1.0, 1.0]).unwrap();
        assert!((hit[0] - 2.0).abs() < 1e-9);
        assert!(clip_box([0.0, 2.0, 0.5], [4.0, 2.0, 0.5], [2.0, 0.0, 0.0], [3.0, 1.0, 1.0]).is_none());
        assert!(clip_box([2.5, 0.5, 0.5], [4.0, 0.5, 0.5], [2.0, 0.0, 0.0], [3.0, 1.0, 1.0]).is_none());
        assert!(clip_box([0.0, 0.5, 0.5], [1.0, 0.5, 0.5], [2.0, 0.0, 0.0], [3.0, 1.0, 1.0]).is_none());
    }
}
