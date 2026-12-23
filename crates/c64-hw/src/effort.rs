//! Effort points: the bench time a repair costs.
//!
//! Every action at the bench costs points; one point is roughly one minute of
//! a technician's time. Each case gets a generous budget: about twice what a
//! careful technician would need for diagnosis plus the necessary part swaps.
//! Going over budget never fails the case. It only lowers the rating, so the
//! player is rewarded for thinking before desoldering, but is never stuck.
//!
//! Looking up documentation is free on purpose: reading the datasheet is what
//! a good technician does first.

use serde::{Deserialize, Serialize};

use crate::board::{ComponentDef, ComponentKind};
use crate::case::{Case, CaseOutcome};

/// Power the machine on and wait for it to boot.
pub const COST_POWER_ON: u32 = 1;
pub const COST_POWER_OFF: u32 = 0;
/// One multimeter reading (DC or AC) on a pin.
pub const COST_MEASURE: u32 = 1;
/// One logic probe reading on a pin.
pub const COST_PROBE: u32 = 1;
/// Plugging a test cartridge into the expansion port (machine off).
pub const COST_CARTRIDGE: u32 = 1;
/// Resoldering one joint (cold or cracked joint, #21).
pub const COST_REFLOW: u32 = 2;
/// A wire bridge from a pin past a broken trace or joint to its net.
pub const COST_BRIDGE: u32 = 4;
/// Handing back a machine that is not fixed: the customer brings it back.
pub const COST_RETURN_UNFIXED: u32 = 15;
/// Calling Petr for advice (#80): as much as replacing four chips. The chip
/// is a 28-pin one, the middle size on the board: 4 x 17 points.
pub const COST_HINT: u32 = 4 * chip_cost(28);
/// Diagnosis allowance in the default budget (power-up, measurements).
pub const DIAGNOSIS_ALLOWANCE: u32 = 20;

/// Number of pins a technician has to desolder for this kind of part on the
/// 250469 board. Used for the replacement cost.
fn pin_count(kind: ComponentKind) -> Option<u32> {
    use ComponentKind::*;
    match kind {
        Pla => Some(64), // 252535-01, 64-pin DIP
        Cpu | Vic | Cia => Some(40),
        RomBasic | RomKernal | Sid => Some(28), // 23128 ROM, 8580 SID
        RomChar => Some(24),                    // 2332
        Dram => Some(18),                       // 41464
        Oscillator => Some(16),                 // 8701
        Logic => Some(14),                      // 74xx, 4066
        _ => None,
    }
}

/// Replacing a soldered DIP chip with this many pins.
const fn chip_cost(pins: u32) -> u32 {
    10 + pins.div_ceil(4)
}

/// Points to replace a part: desolder, clean the holes, solder the new part,
/// inspect. Soldered DIP chips cost 10 points plus a quarter point per pin.
pub fn replace_cost(c: &ComponentDef) -> u32 {
    if let Some(pins) = pin_count(c.kind) {
        return chip_cost(pins);
    }
    match c.kind {
        // External brick: unplug, plug in a known good one.
        ComponentKind::PowerSupply => 2,
        // Likewise on a plug.
        ComponentKind::Keyboard => 2,
        ComponentKind::Fuse => 5,
        // Rocker switch: desolder six legs, unclip from the case.
        ComponentKind::Switch => 10,
        ComponentKind::Regulator => 8,
        // Two-lead electrolytic: desolder, mind the polarity, solder.
        ComponentKind::Capacitor => 6,
        // Small discretes (transistor, diode, rectifier) and anything new.
        _ => 8,
    }
}

/// Pins of the part, if it is a DIP chip (the parts that can take a socket).
pub fn lead_count(c: &ComponentDef) -> Option<u32> {
    pin_count(c.kind)
}

/// DIP chips can go into a socket.
pub fn takes_socket(c: &ComponentDef) -> bool {
    pin_count(c.kind).is_some()
}

/// Hangs on a plug, not on solder: the power brick and the keyboard.
pub fn is_plugged(c: &ComponentDef) -> bool {
    matches!(c.kind, ComponentKind::PowerSupply | ComponentKind::Keyboard)
}

/// Opening the keyboard (its many small screws) and cleaning the contacts.
pub const COST_CLEAN_KEYS: u32 = 4;

/// Contact cleaner on one connector or socket, worked in and wiped off.
pub const COST_CLEAN_CONTACTS: u32 = 2;

/// Pry the lid off the RF modulator; it goes back on for free.
pub const COST_LID: u32 = 2;

/// Pulling a chip from its socket with an IC puller, or plugging one in.
pub const COST_SOCKET_SWAP: u32 = 1;
/// Extra over soldering the pins: cutting and seating a new socket.
pub const COST_FIT_SOCKET: u32 = 2;

/// Points to take the part out of the board. A socketed chip is pulled; the
/// power brick is unplugged; anything else is desoldered and the holes
/// cleaned, which is about half of a full replacement.
pub fn remove_cost(c: &ComponentDef, socketed: bool) -> u32 {
    if socketed || is_plugged(c) {
        return COST_SOCKET_SWAP;
    }
    replace_cost(c).div_ceil(2)
}

/// Points to put a part into the empty place: plug it into its socket, plug
/// in the brick, or solder it in. Fitting a socket costs the soldering of its
/// pins plus seating it, and then the chip plugs in.
pub fn install_cost(c: &ComponentDef, socketed: bool, fit_socket: bool) -> u32 {
    if is_plugged(c) {
        return COST_SOCKET_SWAP;
    }
    let solder = replace_cost(c) - replace_cost(c).div_ceil(2);
    if socketed {
        COST_SOCKET_SWAP
    } else if fit_socket && takes_socket(c) {
        solder + COST_FIT_SOCKET + COST_SOCKET_SWAP
    } else {
        solder
    }
}

/// Fit an alternative part: what is there comes out, the other one goes in.
/// The can of the modulator has eight legs and four thick lugs.
pub fn alternative_cost(c: &ComponentDef, removed: bool, socketed: bool) -> u32 {
    if c.kind == ComponentKind::Connector {
        return chip_cost(12);
    }
    let out = if removed { 0 } else { remove_cost(c, socketed) };
    out + install_cost(c, socketed, false)
}

/// Default budget for a case: twice the ideal path, so it is never tight.
pub fn default_budget(case: &Case) -> u32 {
    let Some(board) = crate::builtin::board(&case.board) else {
        return 2 * DIAGNOSIS_ALLOWANCE;
    };
    let mut parts: Vec<&str> = case.faults.iter().map(|f| f.component()).collect();
    parts.sort_unstable();
    parts.dedup();
    let swaps: u32 = parts
        .iter()
        .filter_map(|d| board.component(d))
        .map(replace_cost)
        .sum();
    2 * (DIAGNOSIS_ALLOWANCE + swaps)
}

/// One charged action, for the work log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub action: String,
    pub cost: u32,
}

/// Running account of effort spent on one case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    budget: u32,
    spent: u32,
    log: Vec<Entry>,
    closed: Option<CaseOutcome>,
}

impl Ledger {
    pub fn new(budget: u32) -> Self {
        Self {
            budget: budget.max(1),
            spent: 0,
            log: Vec::new(),
            closed: None,
        }
    }

    pub fn for_case(case: &Case) -> Self {
        Self::new(case.effort_budget.unwrap_or_else(|| default_budget(case)))
    }

    pub fn budget(&self) -> u32 {
        self.budget
    }

    pub fn spent(&self) -> u32 {
        self.spent
    }

    /// Points left; negative when over budget.
    pub fn remaining(&self) -> i64 {
        i64::from(self.budget) - i64::from(self.spent)
    }

    pub fn log(&self) -> &[Entry] {
        &self.log
    }

    /// The outcome the case was closed with, if the customer took it home.
    pub fn closed(&self) -> Option<CaseOutcome> {
        self.closed
    }

    /// Book an action. Ignored once the case is closed.
    pub fn charge(&mut self, action: impl Into<String>, cost: u32) {
        if self.closed.is_some() {
            return;
        }
        self.spent += cost;
        self.log.push(Entry {
            action: action.into(),
            cost,
        });
    }

    /// The machine goes back to the customer. Unfixed machines come back and
    /// cost extra; a fixed machine closes the case.
    pub fn hand_back(&mut self, outcome: CaseOutcome) {
        if self.closed.is_some() {
            return;
        }
        match outcome {
            CaseOutcome::Fixed => {
                self.log.push(Entry {
                    action: "Returned to customer: fixed".into(),
                    cost: 0,
                });
                self.closed = Some(outcome);
            }
            _ => self.charge("Returned to customer, came back", COST_RETURN_UNFIXED),
        }
    }

    /// 0-3 stars. Only a fixed case earns stars: 3 within 60 % of the budget,
    /// 2 within the budget, 1 over budget.
    pub fn stars(&self) -> u8 {
        if self.closed != Some(CaseOutcome::Fixed) {
            return 0;
        }
        let used = u64::from(self.spent) * 100 / u64::from(self.budget);
        match used {
            0..=60 => 3,
            61..=100 => 2,
            _ => 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin;

    #[test]
    fn bigger_chips_cost_more_to_replace() {
        let b = builtin::board("250469").unwrap();
        let cost = |d| replace_cost(b.component(d).unwrap());
        assert!(cost("U8") > cost("U6")); // 64-pin PLA vs 40-pin CPU
        assert!(cost("U6") > cost("U10")); // CPU vs 18-pin DRAM
        assert!(cost("U10") > cost("F1"));
        assert!(cost("F1") > cost("PSU"));
    }

    #[test]
    fn every_case_budget_covers_the_ideal_path_generously() {
        for case in builtin::cases() {
            let ledger = Ledger::for_case(&case);
            let b = builtin::board(&case.board).unwrap();
            let ideal: u32 = DIAGNOSIS_ALLOWANCE
                + case
                    .faults
                    .iter()
                    .map(|f| replace_cost(b.component(f.component()).unwrap()))
                    .sum::<u32>();
            assert!(
                ledger.budget() >= ideal * 3 / 2,
                "{}: budget {} too tight for ideal path {ideal}",
                case.id,
                ledger.budget()
            );
        }
    }

    #[test]
    fn remove_and_install_cost_what_a_replacement_costs() {
        let b = crate::builtin::board("250469").unwrap();
        for c in &b.components {
            if is_plugged(c) {
                continue;
            }
            assert_eq!(
                remove_cost(c, false) + install_cost(c, false, false),
                replace_cost(c),
                "{}",
                c.designator
            );
            assert!(
                remove_cost(c, true) < remove_cost(c, false),
                "{}",
                c.designator
            );
        }
        let pla = b.component("U8").unwrap();
        assert!(install_cost(pla, false, true) > install_cost(pla, false, false));
    }

    #[test]
    fn stars_follow_budget_use() {
        let mut l = Ledger::new(100);
        l.charge("work", 50);
        assert_eq!(l.stars(), 0, "no stars before the case is closed");
        l.hand_back(CaseOutcome::NotFixed);
        assert_eq!(l.spent(), 50 + COST_RETURN_UNFIXED);
        assert!(l.closed().is_none());
        l.hand_back(CaseOutcome::Fixed);
        assert_eq!(l.stars(), 2);
        l.charge("after close", 100);
        assert_eq!(l.spent(), 65, "closed case takes no more charges");

        let mut l = Ledger::new(100);
        l.charge("quick", 30);
        l.hand_back(CaseOutcome::Fixed);
        assert_eq!(l.stars(), 3);

        let mut l = Ledger::new(100);
        l.charge("slow", 130);
        l.hand_back(CaseOutcome::Fixed);
        assert_eq!(l.stars(), 1, "over budget still earns a star");
        assert_eq!(l.remaining(), -30);
    }
}
