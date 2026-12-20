//! Repair cases: a board, hidden faults and the customer's story.

use serde::Deserialize;

use crate::fault::Fault;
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
        Some(Simulation::new(board, self.faults.clone()))
    }
}

/// Judge the machine as the customer would after a test power-up.
pub fn evaluate(sim: &Simulation) -> CaseOutcome {
    let mut probe = Simulation::new(sim.board().clone(), sim.faults().to_vec());
    probe.set_power(true);
    let sym = probe.symptoms();
    match (sym == Symptoms::HEALTHY, probe.faults().is_empty()) {
        (true, true) => CaseOutcome::Fixed,
        // Looks fine to the customer, but a fault is still lurking.
        (true, false) => CaseOutcome::PartiallyFixed,
        _ if sym.screen == Screen::Ready => CaseOutcome::PartiallyFixed,
        _ => CaseOutcome::NotFixed,
    }
}
