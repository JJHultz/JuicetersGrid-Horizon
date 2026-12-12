//! What the mod's items are: the rack parts' numbers (NeoForge `JGItems` / `PartStats`) and their eras.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartType {
    Cpu,
    Ram,
    Storage,
    Psu,
    Cooling,
    Gpu,
    Tape,
    Antenna,
}

impl PartType {
    pub fn label(self) -> &'static str {
        match self {
            PartType::Cpu => "CPU",
            PartType::Ram => "RAM",
            PartType::Storage => "Storage",
            PartType::Psu => "PSU",
            PartType::Cooling => "Cooling",
            PartType::Gpu => "GPU",
            PartType::Tape => "Tape",
            PartType::Antenna => "Antenna",
        }
    }
}

/// A rack part's numbers: what it adds to the rack it sits in.
#[derive(Clone, Copy, Debug)]
pub struct PartStats {
    pub kind: PartType,
    pub compute: i32,
    pub memory: i32,
    pub jobs: i32,
    pub storage_kb: i64,
    pub psu_fe_t: i32,
    pub cooling: f32,
    pub draw_fe_t: i32,
    pub heat: f32,
    /// 0 terminal (and late terminal), 1 rackmount, 2 modern. A part fits racks of its era or newer.
    pub era: u8,
}

const fn base(kind: PartType, era: u8) -> PartStats {
    PartStats {
        kind,
        compute: 0,
        memory: 0,
        jobs: 0,
        storage_kb: 0,
        psu_fe_t: 0,
        cooling: 0.0,
        draw_fe_t: 0,
        heat: 0.0,
        era,
    }
}

const fn cpu(compute: i32, draw: i32, heat: f32, era: u8) -> PartStats {
    PartStats { compute, draw_fe_t: draw, heat, ..base(PartType::Cpu, era) }
}

const fn gpu(training: i32, draw: i32, heat: f32, era: u8) -> PartStats {
    PartStats { compute: training, draw_fe_t: draw, heat, ..base(PartType::Gpu, era) }
}

const fn ram(memory: i32, jobs: i32, draw: i32, heat: f32, era: u8) -> PartStats {
    PartStats { memory, jobs, draw_fe_t: draw, heat, ..base(PartType::Ram, era) }
}

const fn storage(kb: i64, draw: i32, heat: f32, era: u8) -> PartStats {
    PartStats { storage_kb: kb, draw_fe_t: draw, heat, ..base(PartType::Storage, era) }
}

const fn psu(fe_t: i32, heat: f32, era: u8) -> PartStats {
    PartStats { psu_fe_t: fe_t, heat, ..base(PartType::Psu, era) }
}

const fn cooler(cooling: f32, draw: i32, era: u8) -> PartStats {
    PartStats { cooling, draw_fe_t: draw, ..base(PartType::Cooling, era) }
}

const fn antenna(range: i32, draw: i32, era: u8) -> PartStats {
    PartStats { compute: range, draw_fe_t: draw, ..base(PartType::Antenna, era) }
}

const fn tape(kb: i64, era: u8) -> PartStats {
    PartStats { storage_kb: kb, ..base(PartType::Tape, era) }
}

const KB_MB: i64 = 1024;
const KB_GB: i64 = 1024 * 1024;

/// Every rack part, by item path.
pub const PARTS: &[(&str, PartStats)] = &[
    // Terminal era
    ("cpu_8bit", cpu(8, 8, 1.0, 0)),
    ("core_memory", ram(1, 0, 1, 0.1, 0)),
    ("tape_drive", storage(64, 1, 0.1, 0)),
    ("bench_psu", psu(32, 0.2, 0)),
    ("desk_fan", cooler(1.0, 1, 0)),
    // Late terminal
    ("cpu_16bit", cpu(16, 14, 1.6, 0)),
    ("reel_to_reel", storage(256, 2, 0.2, 0)),
    ("box_fan", cooler(1.8, 2, 0)),
    ("linear_psu", psu(64, 0.3, 0)),
    // Rackmount
    ("cpu_32bit", cpu(32, 20, 1.5, 1)),
    ("ddr_dimm", ram(2, 1, 2, 0.2, 1)),
    ("hard_drive", storage(4 * KB_MB, 4, 0.3, 1)),
    ("server_psu", psu(160, 0.5, 1)),
    ("fan_tray", cooler(5.0, 6, 1)),
    ("cpu_dual_core", cpu(64, 34, 2.6, 1)),
    ("raid_array", storage(16 * KB_MB, 8, 0.6, 1)),
    ("ecc_dimm", ram(2, 2, 3, 0.3, 1)),
    ("heat_pipe_cooler", cooler(8.0, 4, 1)),
    ("gpu_pixel_pusher", gpu(128, 40, 3.0, 1)),
    ("gpu_shader", gpu(256, 68, 5.2, 1)),
    ("dlt_tape", tape(256 * KB_MB, 1)),
    ("yagi_antenna", antenna(64, 1, 1)),
    // Modern
    ("cpu_multicore", cpu(256, 70, 4.0, 2)),
    ("hbm_stack", ram(4, 3, 6, 0.4, 2)),
    ("nvme_drive", storage(KB_GB, 6, 0.5, 2)),
    ("titanium_psu", psu(640, 0.4, 2)),
    ("liquid_cooling_loop", cooler(14.0, 10, 2)),
    ("cpu_chiplet", cpu(512, 110, 6.0, 2)),
    ("gpu_tensor", gpu(1024, 140, 8.0, 2)),
    ("lto_cartridge", tape(16 * KB_GB, 2)),
    ("phased_array", antenna(128, 3, 2)),
];

/// A part's numbers from its item id (`juicetersgrid:cpu_8bit`).
pub fn part(id: &str) -> Option<PartStats> {
    let path = id.strip_prefix("juicetersgrid:")?;
    PARTS.iter().find(|(name, _)| *name == path).map(|(_, stats)| *stats)
}

pub fn era_name(era: u8) -> &'static str {
    match era {
        0 => "Terminal",
        1 => "Rackmount",
        _ => "Modern",
    }
}
