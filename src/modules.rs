//! The Server Rack's modules (NeoForge `ModuleKind`): their heights, part slots, eras, draws and roles.
//!
//! The order is the NeoForge enum's: it is the `module` property's order on the display block, the faceplate
//! atlas's order on the screens, and the number the menu data sends (`index + 1`, 0 for none).

use crate::content::PartType::{self, Antenna, Cooling, Cpu, Gpu, Psu, Ram, Storage, Tape};

/// A Server Rack's height in U.
pub const RACK_U: usize = 10;
/// One UPS: what it holds, what it covers a tick, what it charges a tick.
pub const UPS_CAPACITY: i32 = 40_000;
pub const UPS_RATE: i32 = 400;
pub const UPS_CHARGE: i32 = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Case,
    Psu,
    Filler,
    Switch,
    Kvm,
    Ups,
    Chiller,
    Sim,
    Storage,
    Tape,
    Print,
    Wiretap,
    Router,
    Firewall,
    Honeypot,
}

#[derive(Debug)]
pub struct ModuleKind {
    pub id: &'static str,
    pub height: usize,
    /// The newest part era it takes (0 terminal, 1 rackmount, 2 modern).
    pub era: u8,
    /// The era its tooltip names.
    pub shown_era: u8,
    pub role: Role,
    pub slots: &'static [PartType],
    pub ports: i32,
    /// FE/t the module itself draws.
    pub own_draw: i32,
    /// Cooling added while it has power.
    pub active_cooling: f32,
    /// Cooling added whether it has power or not.
    pub passive_cooling: f32,
    /// What it does waits for a later milestone (research, storage, the City, handhelds).
    pub later: bool,
}

const fn module(id: &'static str, height: usize, era: u8, shown_era: u8, role: Role, slots: &'static [PartType]) -> ModuleKind {
    ModuleKind {
        id,
        height,
        era,
        shown_era,
        role,
        slots,
        ports: 0,
        own_draw: 0,
        active_cooling: 0.0,
        passive_cooling: 0.0,
        later: false,
    }
}

pub const KINDS: [ModuleKind; 21] = [
    module("pizza_box", 2, 1, 1, Role::Case, &[Cpu, Cpu, Ram, Ram, Storage, Cooling]),
    module("clear_case", 2, 2, 2, Role::Case, &[Cpu, Cpu, Cpu, Ram, Ram, Storage, Storage, Cooling]),
    module("rack_psu", 2, 1, 1, Role::Psu, &[Psu, Psu]),
    module("managed_psu", 2, 2, 2, Role::Psu, &[Psu, Psu]),
    ModuleKind { passive_cooling: 0.5, ..module("blanking_panel", 1, 0, 0, Role::Filler, &[]) },
    ModuleKind { ports: 4, own_draw: 4, ..module("switch", 1, 1, 1, Role::Switch, &[]) },
    ModuleKind { ports: 8, own_draw: 6, ..module("managed_switch", 1, 2, 2, Role::Switch, &[]) },
    ModuleKind { own_draw: 2, ..module("kvm_drawer", 1, 1, 1, Role::Kvm, &[]) },
    module("ups", 2, 1, 1, Role::Ups, &[]),
    ModuleKind { own_draw: 40, active_cooling: 30.0, ..module("rack_chiller", 2, 2, 2, Role::Chiller, &[]) },
    module("training_rig", 4, 2, 1, Role::Case, &[Cpu, Ram, Ram, Storage, Gpu, Gpu, Gpu, Gpu, Cooling, Cooling]),
    ModuleKind { own_draw: 8, later: true, ..module("sim_card", 1, 1, 1, Role::Sim, &[]) },
    module("blade_chassis", 4, 2, 2, Role::Case, &[Cpu, Cpu, Cpu, Cpu, Cpu, Cpu, Cpu, Cpu, Ram, Ram, Ram, Ram, Storage, Cooling]),
    ModuleKind {
        ports: 4,
        own_draw: 8,
        ..module(
            "mainframe",
            10,
            2,
            2,
            Role::Case,
            &[
                Cpu, Cpu, Cpu, Cpu, Cpu, Cpu, Cpu, Cpu, Gpu, Gpu, Gpu, Gpu, Ram, Ram, Ram, Ram, Storage, Storage,
                Cooling, Cooling, Cooling, Cooling, Psu, Psu,
            ],
        )
    },
    module("jbod", 2, 2, 1, Role::Storage, &[Storage, Storage, Storage, Storage, Storage, Storage]),
    ModuleKind { own_draw: 12, later: true, ..module("tape_library", 4, 2, 1, Role::Tape, &[Tape, Tape, Tape, Tape, Tape, Tape, Tape, Tape, Tape, Tape]) },
    ModuleKind { own_draw: 10, later: true, ..module("print_server", 2, 1, 1, Role::Print, &[]) },
    ModuleKind { own_draw: 6, later: true, ..module("wiretap", 1, 1, 1, Role::Wiretap, &[]) },
    ModuleKind { own_draw: 4, later: true, ..module("router", 1, 2, 1, Role::Router, &[Antenna, Antenna]) },
    ModuleKind { own_draw: 8, later: true, ..module("firewall", 2, 2, 2, Role::Firewall, &[]) },
    ModuleKind { own_draw: 6, later: true, ..module("honeypot", 1, 1, 1, Role::Honeypot, &[]) },
];

impl ModuleKind {
    pub fn is_case(&self) -> bool {
        self.role == Role::Case
    }

    /// A Managed PSU: cases are powered by priority.
    pub fn managed(&self) -> bool {
        self.id == "managed_psu"
    }

    /// A Managed Switch: the rack's ports reach the racks picked.
    pub fn picks_ports(&self) -> bool {
        self.id == "managed_switch"
    }

    pub fn has_panel(&self) -> bool {
        matches!(
            self.role,
            Role::Switch
                | Role::Kvm
                | Role::Ups
                | Role::Chiller
                | Role::Sim
                | Role::Print
                | Role::Wiretap
                | Role::Firewall
                | Role::Honeypot
        )
    }

    /// Using it in a rack opens something: its part slots or its panel.
    pub fn opens(&self) -> bool {
        !self.slots.is_empty() || self.has_panel()
    }

    /// Rows of four part slots on its screen.
    pub fn rows(&self) -> usize {
        self.slots.len().div_ceil(4).max(1)
    }

    /// Where its faceplate starts in `rack_modules.png`: 11 pixels a U, every earlier kind's in turn.
    pub fn face_y(&self) -> f32 {
        let mut y = 0;
        for kind in &KINDS {
            if kind.id == self.id {
                break;
            }
            y += kind.height * 11;
        }
        y as f32
    }
}

/// A module's index and kind from its item id (`juicetersgrid:pizza_box`) or path.
pub fn kind(id: &str) -> Option<usize> {
    let path = id.strip_prefix("juicetersgrid:").unwrap_or(id);
    KINDS.iter().position(|k| k.id == path)
}

/// Whether a part of `kind` and `era` goes in slot `slot` of module `module` (`RackBlockEntity.fits`).
pub fn fits(module: &ModuleKind, slot: usize, part: &crate::content::PartStats) -> bool {
    module.slots.get(slot).is_some_and(|t| *t == part.kind) && part.era <= module.era
}

/// The highest slot count of any module: the menu's part-slot area.
pub const MAX_SLOTS: usize = 24;

/// Part slot `i`'s top left on a module's screen, from the module area's corner.
pub fn slot_xy(i: usize) -> [f32; 2] {
    [8.0 + 18.0 * (i % 4) as f32, 18.0 + 18.0 * (i / 4) as f32]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faceplates_follow_the_enum_order() {
        assert_eq!(KINDS[kind("pizza_box").unwrap()].face_y(), 0.0);
        assert_eq!(KINDS[kind("switch").unwrap()].face_y(), 99.0);
        assert_eq!(KINDS[kind("mainframe").unwrap()].face_y(), 275.0);
        assert_eq!(KINDS[kind("honeypot").unwrap()].face_y(), 517.0);
        assert!(KINDS.iter().all(|k| k.slots.len() <= MAX_SLOTS));
    }
}
