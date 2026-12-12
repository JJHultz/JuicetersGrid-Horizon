//! The power blocks (NeoForge `PowerBlockEntity`, `CombustionGeneratorBlockEntity`): what each makes per
//! tick, its buffer, its status and its screen.

use std::collections::HashSet;
use std::sync::RwLock;

use mod_api::{
    BlockEntityPart, BlockEntityTickEvent, BlockEntityTickReply, BlockEntityTicksEvent, BlockPart,
    CanPlaceItemEvent, ClientHost, Host, ItemKey, LevelRef, LightLayer, MenuButtonEvent, ModContainer,
    ModEnergyBuffer, Screen, ScreenClickEvent, ScreenDrawEvent, ScreenEvent, ServerHost, Text,
};

use crate::grid::{self, Snapshot};
use crate::util::{self, Saved, crt, slot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PowerKind {
    Combustion,
    Solar,
    Geothermal,
    Battery,
    Bridge,
    FuelCell,
}

pub const COMBUSTION_OUTPUT: i64 = 40;
pub const SOLAR_PEAK: i64 = 12;
pub const GEO_OUTPUT: i64 = 60;
pub const GEO_NETHER: i64 = 90;
pub const IMPORT: i32 = 0;
pub const EXPORT: i32 = 1;

impl PowerKind {
    pub const ALL: [PowerKind; 6] = [
        PowerKind::Combustion,
        PowerKind::Solar,
        PowerKind::Geothermal,
        PowerKind::Battery,
        PowerKind::Bridge,
        PowerKind::FuelCell,
    ];

    pub fn block(self) -> &'static str {
        match self {
            PowerKind::Combustion => "combustion_generator",
            PowerKind::Solar => "solar_array",
            PowerKind::Geothermal => "geothermal_tap",
            PowerKind::Battery => "battery_bank",
            PowerKind::Bridge => "ge_bridge",
            PowerKind::FuelCell => "fuel_cell",
        }
    }

    pub fn capacity(self) -> i64 {
        match self {
            PowerKind::Combustion => 20_000,
            PowerKind::Solar => 1_000,
            PowerKind::Geothermal => 4_000,
            PowerKind::Battery => 500_000,
            PowerKind::Bridge => 10_000,
            PowerKind::FuelCell => 200_000,
        }
    }

    /// FE in or out per tick: a battery's limit both ways, the bridge's and the fuel cell's output.
    pub fn rate(self) -> i64 {
        match self {
            PowerKind::Battery => 2_000,
            PowerKind::Bridge => 1_000,
            PowerKind::FuelCell => 400,
            _ => 0,
        }
    }

    /// The `PowerKind` ordinal the screens read (the generator has its own screen).
    fn ordinal(self) -> i32 {
        match self {
            PowerKind::Solar => 0,
            PowerKind::Geothermal => 1,
            PowerKind::Battery => 2,
            PowerKind::Bridge => 3,
            PowerKind::FuelCell => 4,
            PowerKind::Combustion => 5,
        }
    }

    pub fn menu(self) -> &'static str {
        match self {
            PowerKind::Combustion => "juicetersgrid:combustion_generator",
            _ => "juicetersgrid:power_block",
        }
    }

    pub fn container(self) -> ModContainer {
        match self {
            // The fuel slot: hoppers feed it from every side and take the empty buckets back.
            PowerKind::Combustion => ModContainer {
                slots: 1,
                faces: std::array::from_fn(|_| vec![0]),
                inputs: vec![0],
                outputs: vec![0],
                menu: Some(self.menu().to_owned()),
            },
            // A readout: one hidden slot (a menu needs one), nothing reaches it.
            _ => ModContainer {
                slots: 1,
                faces: std::array::from_fn(|_| Vec::new()),
                inputs: Vec::new(),
                outputs: Vec::new(),
                menu: Some(self.menu().to_owned()),
            },
        }
    }

    /// The FE buffer other mods' cables see: generators give, a battery gives and takes.
    pub fn energy_buffer(self) -> ModEnergyBuffer {
        let capacity = self.capacity() as i32;
        let battery = self == PowerKind::Battery;
        let limit = if self.rate() > 0 { self.rate() as i32 } else { capacity };
        ModEnergyBuffer {
            capacity,
            max_insert: if battery { limit } else { 0 },
            max_extract: limit,
            insert_faces: [battery; 6],
            extract_faces: [true; 6],
        }
    }

    fn is_buffer(self, mode: i32) -> bool {
        self == PowerKind::Battery || (self == PowerKind::Bridge && mode == EXPORT)
    }

    fn draw_order(self, mode: i32) -> u8 {
        if self.is_buffer(mode) {
            2
        } else if matches!(self, PowerKind::FuelCell | PowerKind::Combustion) {
            1
        } else {
            0
        }
    }
}

/// `PowerStatus`: a label and its tone (0 green, 1 bright, 2 amber, 3 red, 4 dim).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    Idle,
    Sunlight,
    Night,
    NoSky,
    Full,
    Tapping,
    TappingNether,
    NoLava,
    Charging,
    Discharging,
    Empty,
    NoGoudatry,
    NoPorts,
    Importing,
    Exporting,
    Burning,
    NoFuel,
}

impl Status {
    const ALL: [Status; 17] = [
        Status::Idle,
        Status::Sunlight,
        Status::Night,
        Status::NoSky,
        Status::Full,
        Status::Tapping,
        Status::TappingNether,
        Status::NoLava,
        Status::Charging,
        Status::Discharging,
        Status::Empty,
        Status::NoGoudatry,
        Status::NoPorts,
        Status::Importing,
        Status::Exporting,
        Status::Burning,
        Status::NoFuel,
    ];

    fn from(ordinal: i32) -> Status {
        Status::ALL[ordinal.clamp(0, Status::ALL.len() as i32 - 1) as usize]
    }

    fn label(self) -> &'static str {
        match self {
            Status::Idle => "IDLE",
            Status::Sunlight => "SUNLIGHT",
            Status::Night => "NO SUN",
            Status::NoSky => "NO SKY ABOVE",
            Status::Full => "BUFFER FULL",
            Status::Tapping => "TAPPING LAVA",
            Status::TappingNether => "TAPPING LAVA x1.5",
            Status::NoLava => "NO LAVA BELOW",
            Status::Charging => "CHARGING",
            Status::Discharging => "DISCHARGING",
            Status::Empty => "EMPTY",
            Status::NoGoudatry => "NEEDS GOUDATRY",
            Status::NoPorts => "NO GE BLOCK IN REACH",
            Status::Importing => "IMPORTING GE",
            Status::Exporting => "EXPORTING FE",
            Status::Burning => "CONVERTING FUEL",
            Status::NoFuel => "NO FUEL ON THE DRIVES",
        }
    }

    fn tone(self) -> i32 {
        match self {
            Status::Idle => 4,
            Status::Sunlight | Status::Tapping | Status::TappingNether | Status::Charging => 1,
            Status::Importing | Status::Exporting | Status::Burning => 1,
            Status::Night | Status::Discharging | Status::NoPorts | Status::NoFuel => 2,
            Status::NoSky | Status::NoLava | Status::Empty | Status::NoGoudatry => 3,
            Status::Full => 0,
        }
    }
}

/// Every item that burns, learned on a world's first tick: hoppers fill the generator with fuel only,
/// and the hook that asks has no host to ask for burn times. `None` until learned.
static FUELS: RwLock<Option<HashSet<ItemKey>>> = RwLock::new(None);

/// A world opened or closed: its data packs may burn other things.
pub fn forget_fuels() {
    *FUELS.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = None;
}

pub fn learn_fuels(host: &dyn Host) {
    if FUELS.read().unwrap_or_else(|poisoned| poisoned.into_inner()).is_some() {
        return;
    }
    let burns: HashSet<ItemKey> =
        host.item_keys().into_iter().filter(|item| host.item_burn_time(*item).unwrap_or(0) > 0).collect();
    *FUELS.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(burns);
}

/// Whether hoppers may put `item` in a generator: not before the fuels are known (the hopper tries again),
/// and anything if the game named no fuel at all.
fn burns(item: ItemKey) -> Option<bool> {
    match &*FUELS.read().unwrap_or_else(|poisoned| poisoned.into_inner()) {
        None => Some(false),
        Some(fuels) if fuels.is_empty() => None,
        Some(fuels) => Some(fuels.contains(&item)),
    }
}

const KEY_ENERGY: &str = "energy";
const KEY_BURN_TIME: &str = "burn_time";
const KEY_BURN_TOTAL: &str = "burn_total";
const KEY_BURN_FE: &str = "burn_fe";
const KEY_MODE: &str = "mode";

/// The menu button that flips the GE Bridge between import and export.
const BUTTON_MODE: i32 = 0;

pub struct PowerPart {
    pub kind: PowerKind,
}

#[mod_api::horizon_part]
impl BlockPart for PowerPart {}

#[mod_api::horizon_part]
impl BlockEntityPart for PowerPart {
    fn block_entity_ticks(&self, _host: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks = true;
    }

    /// Hoppers feed the generator fuel only (`CombustionGeneratorBlockEntity.canPlaceItem`).
    fn can_place_item(&self, event: &mut CanPlaceItemEvent<'_>) -> Option<bool> {
        if self.kind == PowerKind::Combustion { burns(event.stack.item()) } else { None }
    }

    fn block_entity_tick(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickEvent<'_>) {
        let Some(level) = util::level_now(host) else {
            *event.reply = BlockEntityTickReply::Unchanged;
            return;
        };
        let pos = event.pos;
        let kind = self.kind;
        if event.entity.items.len() != 1 {
            event.entity.items.resize(1, None);
        }
        let mut saved = Saved::take(&mut event.entity.nbt);
        let capacity = kind.capacity();
        let mut energy = saved.int(KEY_ENERGY) as i64;
        let mode = saved.int(KEY_MODE);

        // What the network did with this block on its last solve.
        let outcome = grid::take_outcome(level, pos).unwrap_or_default();
        energy = (energy - outcome.extracted + outcome.received).clamp(0, capacity);

        let room = capacity - energy;
        let mut made = 0;
        let mut extra = 0;
        let mut burn_permille = 0;
        let status = match kind {
            PowerKind::Combustion => {
                learn_fuels(&*host);
                let mut burn_time = saved.int(KEY_BURN_TIME) as i64;
                let mut burn_total = saved.int(KEY_BURN_TOTAL) as i64;
                if burn_time <= 0
                    && energy <= capacity - COMBUSTION_OUTPUT
                    && let Some(fuel) = event.entity.items[0].clone()
                {
                    let duration = host.item_burn_time(fuel.item()).unwrap_or(0).max(0) as i64;
                    if duration > 0 {
                        burn_time = duration;
                        burn_total = duration;
                        let remainder = host.item_crafting_remainder(&fuel);
                        event.entity.items[0] = fuel.shrink(1).or(remainder);
                    }
                }
                let burning = burn_time > 0 && energy < capacity;
                if burning {
                    burn_time -= 1;
                    made = COMBUSTION_OUTPUT.min(room);
                    energy += made;
                }
                burn_permille = if burn_total > 0 { burn_time * 1000 / burn_total } else { 0 };
                saved.set_int(KEY_BURN_TIME, burn_time as i32);
                saved.set_int(KEY_BURN_TOTAL, burn_total as i32);
                if burning {
                    Status::Burning
                } else if energy >= capacity {
                    Status::Full
                } else {
                    Status::NoFuel
                }
            }
            PowerKind::Solar => match sun_signal(&*host, level, pos) {
                None => Status::NoSky,
                Some(signal) => {
                    extra = signal * 100 / 15;
                    let out = ((SOLAR_PEAK as f32) * signal.clamp(0, 15) as f32 / 15.0).round() as i64;
                    made = room.min(out);
                    energy += made;
                    if out == 0 {
                        Status::Night
                    } else if made < out {
                        Status::Full
                    } else {
                        Status::Sunlight
                    }
                }
            },
            PowerKind::Geothermal => {
                if !has_lava(&*host, level, pos) {
                    Status::NoLava
                } else {
                    let nether = host.dimension() == "minecraft:the_nether";
                    let out = if nether { GEO_NETHER } else { GEO_OUTPUT };
                    made = room.min(out);
                    energy += made;
                    if made < out {
                        Status::Full
                    } else if nether {
                        Status::TappingNether
                    } else {
                        Status::Tapping
                    }
                }
            }
            PowerKind::Battery => {
                extra = outcome.received;
                if outcome.received > 0 {
                    Status::Charging
                } else if outcome.extracted > 0 {
                    Status::Discharging
                } else if energy >= capacity {
                    Status::Full
                } else if energy == 0 {
                    Status::Empty
                } else {
                    Status::Idle
                }
            }
            // GoudaTry, the GE mod it bridges to, has no Horizon port: the bridge waits for it.
            PowerKind::Bridge => Status::NoGoudatry,
            // The fuel cell burns digitized fuel off the network's drives, which arrive with the
            // Material Digitizer in a later milestone.
            PowerKind::FuelCell => {
                let burn_fe = saved.int(KEY_BURN_FE) as i64;
                extra = burn_fe / kind.rate() / 20;
                if room < kind.rate() { Status::Full } else { Status::NoFuel }
            }
        };
        energy = energy.clamp(0, capacity);
        saved.set_int(KEY_ENERGY, energy as i32);
        saved.put_back(&mut event.entity.nbt);

        // The block's look: lit while making power (a battery while charging or discharging), and a
        // battery's charge bars.
        let lit = if kind == PowerKind::Battery {
            matches!(status, Status::Charging | Status::Discharging)
        } else {
            made > 0
        };
        host.set_block_property(pos, "lit", if lit { "true" } else { "false" });
        if kind == PowerKind::Battery {
            host.set_block_property(pos, "charge", &charge_level(energy, capacity).to_string());
        }

        grid::report(
            level,
            pos,
            Snapshot::source(energy, capacity, kind.rate(), kind.draw_order(mode), kind.is_buffer(mode), made),
        );

        let net = outcome.net;
        let data = &mut event.entity.data;
        if kind == PowerKind::Combustion {
            data.resize(6, 0);
            data[0] = (energy / 10) as i32;
            data[1] = (capacity / 10) as i32;
            data[2] = burn_permille as i32;
            data[3] = outcome.extracted.min(32767) as i32;
            data[4] = net.racks.min(32767) as i32;
            data[5] = net.demand.min(32767) as i32;
        } else {
            data.resize(14, 0);
            data[0] = kind.ordinal();
            data[1] = status as i32;
            data[2] = made as i32;
            data[3] = outcome.extracted.min(32767) as i32;
            data[4] = util::lo(energy);
            data[5] = util::hi(energy);
            data[6] = util::lo(capacity);
            data[7] = util::hi(capacity);
            data[8] = net.generation.min(32767) as i32;
            data[9] = net.demand.min(32767) as i32;
            data[10] = util::lo(net.stored);
            data[11] = util::hi(net.stored);
            data[12] = extra.min(32767) as i32;
            data[13] = mode;
        }
    }

    fn menu_button(&self, _host: &mut dyn ServerHost, event: &mut MenuButtonEvent<'_>) {
        if self.kind == PowerKind::Bridge && event.context.id == BUTTON_MODE {
            let mut saved = Saved::take(&mut event.entity.nbt);
            let mode = saved.int(KEY_MODE);
            saved.set_int(KEY_MODE, if mode == IMPORT { EXPORT } else { IMPORT });
            saved.put_back(&mut event.entity.nbt);
        }
    }

    fn screen(&self, _host: &dyn Host, _event: &mut ScreenEvent<'_>) -> Option<Screen> {
        Some(match self.kind {
            // 176 x 166, the fuel slot at (130, 53).
            PowerKind::Combustion => Screen {
                width: 176.0,
                height: 166.0,
                slots: vec![Some([130.0, 53.0])],
                inventory_y: 84.0,
                inventory_x: 8.0,
                own_labels: true,
                own_background: true,
                ..Default::default()
            },
            // The readout panel (176 x 104) over the generator panel's inventory half.
            _ => Screen {
                width: 176.0,
                height: READOUT_HEIGHT + INVENTORY_PANEL_HEIGHT,
                slots: vec![None],
                inventory_y: READOUT_HEIGHT + 8.0,
                inventory_x: 8.0,
                own_labels: true,
                own_background: true,
                ..Default::default()
            },
        })
    }

    fn screen_draw(&self, _host: &dyn ClientHost, event: &mut ScreenDrawEvent<'_>) {
        if self.kind == PowerKind::Combustion {
            draw_generator(event);
        } else {
            draw_readout(event);
        }
    }

    fn screen_click(&self, _host: &dyn ClientHost, event: &mut ScreenClickEvent<'_>) -> Option<i32> {
        let [x, y] = event.at;
        let [bx, by, bw, bh] = MODE_BUTTON;
        (self.kind == PowerKind::Bridge && !event.right && x >= bx && x < bx + bw && y >= by && y < by + bh)
            .then_some(BUTTON_MODE)
    }
}

/// `BatteryBankBlock.chargeLevel`: 0 empty, else 1 to 4 bars.
fn charge_level(energy: i64, capacity: i64) -> i64 {
    if energy <= 0 || capacity <= 0 {
        0
    } else {
        ((energy * 4 + capacity - 1) / capacity).clamp(1, 4)
    }
}

/// A daylight detector's reading at the block above: `None` when the sky is out of sight, else 0 to 15
/// (`PowerBlockEntity.sunSignal`).
fn sun_signal(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> Option<i64> {
    let up = util::above(pos);
    if !level.can_see_sky(host, up).unwrap_or(false) {
        return None;
    }
    let sky = level.brightness(host, LightLayer::Sky, up).unwrap_or(0);
    let target = (sky - level.get_sky_darken(host).unwrap_or(0)).max(0) as f64;
    if target <= 0.0 {
        return Some(0);
    }
    // The sun's angle from the time of day (vanilla's celestial angle).
    let day = level.day_time(host).unwrap_or(6000).rem_euclid(24_000) as f64;
    let d = (day / 24_000.0 - 0.25).rem_euclid(1.0);
    let celestial = (d * 2.0 + (0.5 - (d * std::f64::consts::PI).cos() / 2.0)) / 3.0;
    let mut angle = celestial * std::f64::consts::TAU;
    let offset = if angle < std::f64::consts::PI { 0.0 } else { std::f64::consts::TAU };
    angle += (offset - angle) * 0.2;
    Some(((target * angle.cos()).round() as i64).clamp(0, 15))
}

/// A lava source right below (`PowerBlockEntity.hasLava`).
fn has_lava(host: &dyn Host, level: LevelRef, pos: [i32; 3]) -> bool {
    level.fluid_state(host, util::below(pos)).is_some_and(|fluid| {
        fluid.source && fluid.fluid.id(host).ends_with("lava")
    })
}

// --- screens ----------------------------------------------------------------------------------------

const READOUT_HEIGHT: f32 = 100.0;
/// The generator panel from its inventory gap down: the beige inventory half the readout panel lacks.
const INVENTORY_PANEL_TOP: f32 = 76.0;
const INVENTORY_PANEL_HEIGHT: f32 = 166.0 - INVENTORY_PANEL_TOP;
const CRT_X: f32 = 8.0;
const CRT_Y: f32 = 17.0;
const CRT_W: f32 = 160.0;
/// The bridge's mode button, below the CRT.
const MODE_BUTTON: [f32; 4] = [CRT_X + CRT_W - 72.0, 88.0, 72.0, 12.0];

fn draw_readout(event: &mut ScreenDrawEvent<'_>) {
    let [ox, oy] = event.origin;
    let data = event.data;
    let draw = &mut *event.draw;
    draw.sprite("juicetersgrid:gui/power_block", [0.0, 0.0, 176.0, READOUT_HEIGHT], [ox, oy, 176.0, READOUT_HEIGHT], None);
    draw.sprite(
        "juicetersgrid:gui/combustion_generator",
        [0.0, INVENTORY_PANEL_TOP, 176.0, INVENTORY_PANEL_HEIGHT],
        [ox, oy + READOUT_HEIGHT, 176.0, INVENTORY_PANEL_HEIGHT],
        None,
    );

    let kind = slot(data, 0);
    let status = Status::from(slot(data, 1));
    let made = slot(data, 2);
    let out = slot(data, 3);
    let energy = util::join(slot(data, 4), slot(data, 5));
    let capacity = util::join(slot(data, 6), slot(data, 7)).max(1);
    let net_gen = slot(data, 8);
    let net_use = slot(data, 9);
    let net_stored = util::join(slot(data, 10), slot(data, 11));
    let extra = slot(data, 12);
    let export = slot(data, 13) == EXPORT;

    // The charge gauge (sprite at 176,0 in the texture).
    let (gx, gy, gw, gh) = (150.0, 20.0, 14.0, 62.0);
    let fill = ((energy as f64) * gh as f64 / capacity as f64).floor() as f32;
    if fill > 0.0 {
        draw.sprite(
            "juicetersgrid:gui/power_block",
            [176.0, gh - fill, gw, fill],
            [ox + gx, oy + gy + gh - fill, gw, fill],
            None,
        );
    }

    let x = ox + CRT_X + 3.0;
    let mut y = oy + CRT_Y + 3.0;
    let line = |draw: &mut dyn mod_api::DrawContext, text: &str, y: f32, color: u32| {
        util::crt_line(draw, text, [x, y], color)
    };
    line(draw, &format!("> {}", status.label()), y, crt::tone(status.tone()));
    y += crt::LINE + 2.0;
    match kind {
        0 => {
            line(draw, &format!("SUN    {extra}%"), y, crt::GREEN);
            y += crt::LINE;
            line(draw, &format!("OUTPUT {made} FE/t"), y, crt::GREEN);
        }
        1 => {
            line(draw, &format!("OUTPUT {made} FE/t"), y, crt::GREEN);
            y += crt::LINE;
            let none = status == Status::NoLava;
            line(draw, if none { "LAVA   none below" } else { "LAVA   source below" }, y, if none { crt::AMBER } else { crt::DIM });
        }
        2 => {
            line(draw, &format!("IN     {extra} FE/t"), y, crt::GREEN);
            y += crt::LINE;
            line(draw, &format!("OUT    {out} FE/t"), y, crt::GREEN);
        }
        3 => {
            let way = if export { "FE -> GE " } else { "GE -> FE " };
            line(draw, &format!("{way}{made}/t"), y, crt::GREEN);
            y += crt::LINE;
            line(draw, &format!("PORTS  {extra}"), y, crt::GREEN);
        }
        _ => {
            line(draw, &format!("OUTPUT {made} FE/t"), y, crt::GREEN);
            y += crt::LINE;
            let none = status == Status::NoFuel;
            let text = if none { "FUEL   digitize coal".to_owned() } else { format!("FUEL   {extra} s on this item") };
            line(draw, &text, y, if none { crt::AMBER } else { crt::DIM });
        }
    }
    y += crt::LINE;
    line(draw, &format!("STORED {}/{} FE", util::fe(energy), util::fe(capacity)), y, crt::GREEN);
    y += crt::LINE + 2.0;
    line(draw, &format!("NET GEN {net_gen} USE {net_use} FE/t"), y, crt::DIM);
    y += crt::LINE;
    line(draw, &format!("NET STORED {} FE", util::fe(net_stored)), y, crt::DIM);

    if kind == 3 {
        let [bx, by, bw, bh] = MODE_BUTTON;
        let label = Text::literal(if export { "Mode: Export" } else { "Mode: Import" }.to_owned());
        let _ = draw.widget_button([ox + bx, oy + by, bw, bh], &label, true, false);
    }
    draw.text(title(kind), [ox + 8.0, oy + 5.0], crt::LABEL, false);
    draw.text("Inventory", [ox + 8.0, oy + READOUT_HEIGHT + 8.0 - 12.0], crt::LABEL, false);
}

fn title(kind: i32) -> &'static str {
    match kind {
        0 => "Solar Array",
        1 => "Geothermal Tap",
        2 => "Battery Bank",
        3 => "GE Bridge",
        4 => "Fuel Cell",
        _ => "Combustion Generator",
    }
}

fn draw_generator(event: &mut ScreenDrawEvent<'_>) {
    let [ox, oy] = event.origin;
    let data = event.data;
    let draw = &mut *event.draw;
    let tex = "juicetersgrid:gui/combustion_generator";
    draw.sprite(tex, [0.0, 0.0, 176.0, 166.0], [ox, oy, 176.0, 166.0], None);

    let energy = slot(data, 0) as i64 * 10;
    let capacity = (slot(data, 1) as i64 * 10).max(1);
    let burn = slot(data, 2);
    let out = slot(data, 3);
    let racks = slot(data, 4);
    let demand = slot(data, 5);

    // The flame and the energy bar (sprites at 176,0 and 176,16).
    let (fx, fy) = (131.0, 35.0);
    if burn > 0 {
        let h = ((burn * 14 / 1000).max(1)) as f32;
        draw.sprite(tex, [176.0, 14.0 - h, 14.0, h], [ox + fx, oy + fy + 14.0 - h, 14.0, h], None);
    }
    let (bx, by, bw, bh) = (152.0, 17.0, 12.0, 52.0);
    let fill = ((energy as f64) * bh as f64 / capacity as f64).floor() as f32;
    if fill > 0.0 {
        draw.sprite(tex, [176.0, 16.0 + bh - fill, bw, fill], [ox + bx, oy + by + bh - fill, bw, fill], None);
    }

    let x = ox + CRT_X + 3.0;
    let mut y = oy + CRT_Y + 3.0;
    let (state, color) = if burn > 0 {
        ("BURNING", crt::BRIGHT)
    } else if energy >= capacity {
        ("BUFFER FULL", crt::GREEN)
    } else {
        ("NO FUEL", crt::AMBER)
    };
    util::crt_line(draw, &format!("> {state}"), [x, y], color);
    y += crt::LINE + 2.0;
    util::crt_line(draw, &format!("STORED {energy} FE"), [x, y], crt::GREEN);
    y += crt::LINE;
    util::crt_line(draw, &format!("OUTPUT {out} FE/t"), [x, y], crt::GREEN);
    y += crt::LINE;
    let plural = if racks == 1 { "" } else { "s" };
    util::crt_line(draw, &format!("NET    {racks} rack{plural}"), [x, y], crt::DIM);
    y += crt::LINE;
    util::crt_line(draw, &format!("DEMAND {demand} FE/t"), [x, y], crt::DIM);

    draw.text("Combustion Generator", [ox + 8.0, oy + 5.0], crt::LABEL, false);
    draw.text("Inventory", [ox + 8.0, oy + 72.0], crt::LABEL, false);
}
