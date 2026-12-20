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

pub mod board;
pub mod case;
pub mod fault;
pub mod pla;
pub mod sim;

pub use board::{Board, ComponentDef, ComponentKind, PinDef};
pub use case::{Case, CaseOutcome};
pub use fault::Fault;
pub use sim::{Audio, LogicLevel, Reading, Screen, Simulation, Symptoms};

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
