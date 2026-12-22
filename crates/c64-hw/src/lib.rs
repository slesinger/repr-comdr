//! Component-level Commodore 64 hardware simulation with a fault layer.
//!
//! This crate is the headless core of repr-comdr. It knows nothing about
//! rendering: the Godot game (and tests, and a future web build) drive it
//! through [`Simulation`].
//!
//! Layers, bottom up:
//! - [`board`]: static description of a mainboard (components, pins, nets),
//!   loaded from data files under `data/boards/`.
//! - [`fault`]: component-level faults (dead chip, open fuse, overvoltage...).
//! - [`pla`]: the C64 memory map as decoded by the PLA (906114-01).
//! - [`sim`]: evaluates rails, signals and the visible symptom for a board
//!   with a set of faults, and answers instrument measurements.
//! - [`case`]: a repair case = board + hidden faults + customer story.
//! - [`effort`]: effort points the player spends, budget and rating.
//! - [`hints`]: advice for a stuck player, following the work done so far.
//! - [`drive`], [`d64`]: a disk drive on the serial bus and its disks.
//! - [`docs`]: links to datasheets and schematics for each part.

pub mod asm;
pub mod board;
pub mod cartridge;
pub mod case;
pub mod d64;
pub mod disk_tools;
pub mod docs;
pub mod drive;
pub mod effort;
pub mod fault;
pub mod firmware;
pub mod hints;
pub mod machine;
pub mod network;
pub mod pla;
pub mod sid;
pub mod sim;
mod vic;

pub use board::{Board, ComponentDef, ComponentKind, PinDef};
pub use case::{Case, CaseOutcome};
pub use fault::Fault;
pub use sim::{Audio, Install, LogicLevel, Reading, Screen, Simulation, Symptoms};

/// Built-in data compiled into the crate, so the game and WASM builds need no
/// file system access. More boards/cases can be loaded at runtime from TOML.
pub mod builtin {
    use crate::{Board, Case};

    pub const BOARD_250469: &str = include_str!("../data/boards/250469.toml");

    pub const CASES: &[&str] = &[
        include_str!("../data/cases/001_dead_pla.toml"),
        include_str!("../data/cases/002_blown_fuse.toml"),
        include_str!("../data/cases/003_dead_dram.toml"),
        include_str!("../data/cases/004_char_rom.toml"),
        include_str!("../data/cases/005_sid_audio_buffer.toml"),
        include_str!("../data/cases/006_stuck_reset.toml"),
        include_str!("../data/cases/007_shorted_sid_supply_cap.toml"),
        include_str!("../data/cases/008_shorted_cia.toml"),
        include_str!("../data/cases/009_nephew_repair.toml"),
        include_str!("../data/cases/010_flood_damage.toml"),
        include_str!("../data/cases/011_cold_joint.toml"),
        include_str!("../data/cases/012_dead_keys.toml"),
        include_str!("../data/cases/013_broken_trace.toml"),
        include_str!("../data/cases/014_dram_address.toml"),
        include_str!("../data/cases/015_cracked_filter_cap.toml"),
        include_str!("../data/cases/016_sid_holds_bus.toml"),
        include_str!("../data/cases/017_char_rom_address.toml"),
        include_str!("../data/cases/018_cold_vic_leg.toml"),
        include_str!("../data/cases/019_fuse_blows_again.toml"),
        include_str!("../data/cases/020_space_bar.toml"),
        include_str!("../data/cases/021_keyboard_wire.toml"),
    ];

    pub fn board(id: &str) -> Option<Board> {
        match id {
            "250469" => {
                Some(Board::from_toml(BOARD_250469).expect("builtin board 250469 must parse"))
            }
            _ => None,
        }
    }

    pub fn cases() -> Vec<Case> {
        CASES
            .iter()
            .map(|s| Case::from_toml(s).expect("builtin case must parse"))
            .collect()
    }

    pub fn case(id: &str) -> Option<Case> {
        cases().into_iter().find(|c| c.id == id)
    }
}
