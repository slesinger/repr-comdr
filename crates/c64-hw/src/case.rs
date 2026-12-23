//! Repair cases: a board, hidden faults and the customer's story.

use serde::{Deserialize, Serialize};

use crate::fault::Fault;
use crate::hints::Hint;
use crate::sim::{Screen, Simulation, Symptoms};

#[derive(Debug, Clone, Deserialize)]
pub struct Case {
    pub id: String,
    pub board: String,
    pub title: String,
    pub customer: String,
    pub faults: Vec<Fault>,
    #[serde(default)]
    pub background: String,
    #[serde(default)]
    pub sources: Vec<String>,
    /// Effort points budget; default: twice the ideal path, see [`crate::effort`].
    #[serde(default)]
    pub effort_budget: Option<u32>,
    /// 1 ..= [`DIFFICULTY_NAMES`].len(); see [`difficulty_name`].
    pub difficulty: u8,
    /// Parts whose printed marking is worn, scratched or sanded off: the
    /// player sees only the designator and must identify the part from the
    /// schematic and its place on the board (harder levels, #21).
    #[serde(default)]
    pub unreadable: Vec<String>,
    /// Chips that sit in a socket when the machine comes in.
    #[serde(default)]
    pub sockets: Vec<String>,
    /// What Petr says when the player calls him, see [`crate::hints`].
    #[serde(default)]
    pub hints: Vec<Hint>,
}

/// Named difficulty levels, index 0 = level 1.
pub const DIFFICULTY_NAMES: [&str; 5] =
    ["Apprentice", "Technician", "Repairer", "Expert", "Wizard"];

/// Name of a difficulty level (1-based), or `None` when out of range.
pub fn difficulty_name(level: u8) -> Option<&'static str> {
    DIFFICULTY_NAMES
        .get(usize::from(level).checked_sub(1)?)
        .copied()
}

/// Ids of the cases a random job at `level` may draw from: the cases of
/// exactly that level, or if there are none, of the nearest lower level that
/// has some, then of the nearest higher one. Empty only if `cases` is empty.
pub fn ids_for_difficulty(cases: &[Case], level: u8) -> Vec<String> {
    let at = |l: u8| -> Vec<String> {
        cases
            .iter()
            .filter(|c| c.difficulty == l)
            .map(|c| c.id.clone())
            .collect()
    };
    let max = DIFFICULTY_NAMES.len() as u8;
    let lower = (1..=level.min(max)).rev();
    let higher = level.saturating_add(1)..=max;
    lower
        .chain(higher)
        .map(at)
        .find(|ids| !ids.is_empty())
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseOutcome {
    /// Machine boots to READY with no faults left.
    Fixed,
    /// Boots, but something is still wrong.
    PartiallyFixed,
    NotFixed,
}

impl Case {
    pub fn from_toml(src: &str) -> Result<Self, toml::de::Error> {
        toml::from_str(src)
    }

    /// Build a fresh simulation for this case, powered off.
    pub fn start(&self) -> Option<Simulation> {
        let board = crate::builtin::board(&self.board)?;
        Some(Simulation::new(board, self.faults.clone()).with_sockets(&self.sockets))
    }
}

/// Judge the machine as the customer would after a test power-up.
pub fn evaluate(sim: &Simulation) -> CaseOutcome {
    let mut probe = Simulation::new(sim.board().clone(), sim.faults().to_vec());
    probe.keep_alternatives_of(sim);
    probe.set_power(true);
    probe.settle();
    let sym = probe.symptoms();
    match (sym == Symptoms::HEALTHY, probe.faults_that_matter() == 0) {
        (true, true) => CaseOutcome::Fixed,
        // Looks fine to the customer, but a fault is still lurking.
        (true, false) => CaseOutcome::PartiallyFixed,
        _ if sym.screen == Screen::Ready => CaseOutcome::PartiallyFixed,
        _ => CaseOutcome::NotFixed,
    }
}
