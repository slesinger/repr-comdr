//! Evaluation of a board with faults: rails, signals, symptoms, measurements.
//!
//! First iteration: a functional dependency model at component level. Power
//! is data-driven (rails, fuses and regulators come from the board file; a
//! chip counts as powered when every supply pin sees its rail), signals are
//! derived from which chips run. Deliberately simple and deterministic. The
//! cycle-level emulation (CPU, VIC-II, ...) plugs in behind the same API
//! later; see docs/architecture.md.

use std::collections::HashMap;

use crate::board::{Board, ComponentDef, ComponentKind, NetKind};
use crate::fault::Fault;

/// What a logic probe shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicLevel {
    Low,
    High,
    Pulsing,
    /// Not driven by anything (TTL inputs float to ~1.4 V).
    Floating,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reading {
    DcVolts(f32),
    AcVolts(f32),
    Logic(LogicLevel),
}

/// What the customer's TV shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// No video signal at all (TV shows noise / "no signal").
    NoSignal,
    /// Valid sync, but black picture.
    Black,
    /// Picture, but garbled characters.
    Garbage,
    /// Blue screen with the BASIC READY prompt.
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audio {
    Silent,
    Ok,
}

/// Everything the customer can observe without opening the case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symptoms {
    pub power_led: bool,
    pub screen: Screen,
    pub audio: Audio,
}

impl Symptoms {
    pub const HEALTHY: Symptoms = Symptoms {
        power_led: true,
        screen: Screen::Ready,
        audio: Audio::Ok,
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeasureError {
    NoSuchComponent(String),
    NoSuchPin(String, u8),
}

impl std::fmt::Display for MeasureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MeasureError::NoSuchComponent(d) => write!(f, "no component {d}"),
            MeasureError::NoSuchPin(d, p) => write!(f, "{d} has no modelled pin {p}"),
        }
    }
}

impl std::error::Error for MeasureError {}

/// A chip's supply pin counts as powered above this fraction of nominal.
const SUPPLY_TOLERANCE: f32 = 0.9;
/// +5 V above this damages logic on power-up (simplified threshold).
const V5_DAMAGE: f32 = 5.7;
/// Rectified AC ≈ peak voltage; a linear regulator needs ~2 V headroom.
const REGULATOR_DROPOUT: f32 = 2.0;

pub struct Simulation {
    board: Board,
    faults: Vec<Fault>,
    powered: bool,
    /// Log of things that happened (damage on power-up etc.), for the UI.
    events: Vec<String>,
}

impl Simulation {
    pub fn new(board: Board, faults: Vec<Fault>) -> Self {
        Simulation {
            board,
            faults,
            powered: false,
            events: Vec::new(),
        }
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    pub fn faults(&self) -> &[Fault] {
        &self.faults
    }

    pub fn is_powered(&self) -> bool {
        self.powered
    }

    pub fn events(&self) -> &[String] {
        &self.events
    }

    pub fn set_power(&mut self, on: bool) {
        if on && !self.powered {
            self.powered = true;
            self.apply_power_on_damage();
        } else if !on {
            self.powered = false;
        }
    }

    /// Replace a component with a known good part. Removes its faults.
    /// Refused while powered (that is how you kill the new part too).
    pub fn replace(&mut self, designator: &str) -> Result<(), String> {
        if self.board.component(designator).is_none() {
            return Err(format!("no component {designator}"));
        }
        if self.powered {
            return Err("switch the machine off before desoldering".into());
        }
        self.faults.retain(|f| f.component() != designator);
        self.events
            .push(format!("{designator} replaced with a known good part"));
        Ok(())
    }

    fn has_fault(&self, designator: &str, pred: impl Fn(&Fault) -> bool) -> bool {
        self.faults
            .iter()
            .any(|f| f.component() == designator && pred(f))
    }

    pub fn is_dead(&self, designator: &str) -> bool {
        self.has_fault(designator, |f| matches!(f, Fault::Dead { .. }))
    }

    fn apply_power_on_damage(&mut self) {
        let v5 = self.voltages().get("+5V").copied().unwrap_or(0.0);
        if v5 > V5_DAMAGE {
            // Simplified: the PLA is the first victim of an overvolting supply.
            let victims: Vec<String> = self
                .board
                .components_of(ComponentKind::Pla)
                .map(|c| c.designator.clone())
                .collect();
            for d in victims {
                if !self.is_dead(&d) {
                    self.faults.push(Fault::Dead {
                        component: d.clone(),
                    });
                    self.events
                        .push(format!("{d} damaged by {v5:.2} V on the +5 V rail"));
                }
            }
        }
    }

    /// Voltage on every power net (DC volts for DC rails, RMS for AC nets).
    pub fn voltages(&self) -> HashMap<String, f32> {
        let mut v: HashMap<String, f32> = HashMap::new();
        for n in &self.board.nets {
            v.insert(n.name.clone(), 0.0);
        }
        if !self.powered {
            return v;
        }
        // Supplies drive their output nets.
        for psu in self.board.components_of(ComponentKind::PowerSupply) {
            let dead = self.is_dead(&psu.designator);
            let over = self.faults.iter().find_map(|f| match f {
                Fault::Overvoltage { component, volts } if *component == psu.designator => {
                    Some(*volts)
                }
                _ => None,
            });
            for p in &psu.pins {
                let Some(net) = self.board.net(&p.net) else {
                    continue;
                };
                let volts = match (dead, net.kind, over) {
                    (true, _, _) | (_, NetKind::Gnd | NetKind::Logic, _) => 0.0,
                    (false, NetKind::Dc, Some(o)) => o,
                    (false, _, _) => net.typical(),
                };
                v.insert(net.name.clone(), volts);
            }
        }
        // Fuses and regulators, in dependency order: iterate to a fixpoint
        // (boards have only a few levels of power chain).
        for _ in 0..4 {
            for c in &self.board.components {
                match c.kind {
                    ComponentKind::Fuse => {
                        let (Some(i), Some(o)) = (c.pin_named("IN"), c.pin_named("OUT")) else {
                            continue;
                        };
                        let open = self.has_fault(&c.designator, |f| {
                            matches!(f, Fault::Open { .. } | Fault::Dead { .. })
                        });
                        let vin = v.get(&i.net).copied().unwrap_or(0.0);
                        v.insert(o.net.clone(), if open { 0.0 } else { vin });
                    }
                    ComponentKind::Regulator => {
                        let (Some(i), Some(o)) = (c.pin_named("IN"), c.pin_named("OUT")) else {
                            continue;
                        };
                        let Some(out) = self.board.net(&o.net) else {
                            continue;
                        };
                        let vin = v.get(&i.net).copied().unwrap_or(0.0);
                        let vin_dc = match self.board.net(&i.net).map(|n| n.kind) {
                            Some(NetKind::Ac) => vin * std::f32::consts::SQRT_2,
                            _ => vin,
                        };
                        let ok = !self.is_dead(&c.designator)
                            && vin_dc >= out.nominal + REGULATOR_DROPOUT;
                        v.insert(out.name.clone(), if ok { out.typical() } else { 0.0 });
                    }
                    _ => {}
                }
            }
        }
        v
    }

    fn rail(&self, net: &str) -> f32 {
        self.voltages().get(net).copied().unwrap_or(0.0)
    }

    /// Every supply pin of the chip sees its rail.
    fn chip_powered(&self, c: &ComponentDef, v: &HashMap<String, f32>) -> bool {
        c.pins.iter().all(|p| match self.board.net(&p.net) {
            Some(n) if n.kind == NetKind::Dc => {
                v.get(&n.name).copied().unwrap_or(0.0) >= n.nominal * SUPPLY_TOLERANCE
            }
            _ => true,
        }) && v.get("+5V").copied().unwrap_or(0.0) >= 5.0 * SUPPLY_TOLERANCE
    }

    /// All chips of `kind` are alive and powered.
    fn works(&self, kind: ComponentKind) -> bool {
        let v = self.voltages();
        self.board
            .components_of(kind)
            .all(|c| !self.is_dead(&c.designator) && self.chip_powered(c, &v))
    }

    fn clock_running(&self) -> bool {
        self.powered && self.works(ComponentKind::Oscillator)
    }

    fn vic_running(&self) -> bool {
        self.clock_running() && self.works(ComponentKind::Vic)
    }

    fn cpu_running(&self) -> bool {
        self.vic_running() && self.works(ComponentKind::Cpu)
    }

    fn pla_ok(&self) -> bool {
        self.powered && self.works(ComponentKind::Pla)
    }

    fn boots(&self) -> bool {
        self.cpu_running()
            && self.pla_ok()
            && self.works(ComponentKind::RomKernal)
            && self.works(ComponentKind::Dram)
            && self.works(ComponentKind::Cia)
    }

    pub fn power_led(&self) -> bool {
        self.rail("+5V") > 3.0
    }

    pub fn screen(&self) -> Screen {
        if !self.vic_running() {
            Screen::NoSignal
        } else if !self.boots() {
            Screen::Black
        } else if !self.works(ComponentKind::RomChar) || !self.works(ComponentKind::RomBasic) {
            Screen::Garbage
        } else {
            Screen::Ready
        }
    }

    pub fn audio(&self) -> Audio {
        if self.boots() && self.works(ComponentKind::Sid) {
            Audio::Ok
        } else {
            Audio::Silent
        }
    }

    pub fn symptoms(&self) -> Symptoms {
        Symptoms {
            power_led: self.power_led(),
            screen: self.screen(),
            audio: self.audio(),
        }
    }

    /// Logic state of a named signal net.
    pub fn net_level(&self, net: &str) -> LogicLevel {
        if !self.powered || self.rail("+5V") < 4.5 {
            return LogicLevel::Low;
        }
        let driven_by_pla = |active: bool| {
            if !self.pla_ok() {
                LogicLevel::Floating
            } else if active {
                LogicLevel::Pulsing
            } else {
                LogicLevel::High
            }
        };
        match net {
            "DOTCLK" | "COLORCLK" if self.clock_running() => LogicLevel::Pulsing,
            "DOTCLK" | "COLORCLK" => LogicLevel::Low,
            "PHI0" if self.vic_running() => LogicLevel::Pulsing,
            // VIC-II refreshes and fetches DRAM even when the CPU is dead.
            "RAS" | "CAS" if self.vic_running() => LogicLevel::Pulsing,
            "RAS" | "CAS" => LogicLevel::High,
            "AUDIO" => {
                if self.audio() == Audio::Ok {
                    LogicLevel::Pulsing
                } else {
                    LogicLevel::Floating
                }
            }
            "PHI2" if self.cpu_running() => LogicLevel::Pulsing,
            "PHI0" | "PHI2" => LogicLevel::Low,
            "RESET" => LogicLevel::High,
            n if is_bus_line(n) => {
                if self.cpu_running() {
                    LogicLevel::Pulsing
                } else {
                    LogicLevel::Floating
                }
            }
            // PLA outputs (active-low chip selects).
            "KERNAL_CS" | "BASIC_CS" | "CASRAM" | "IO" | "CIA1_CS" => {
                driven_by_pla(self.cpu_running())
            }
            "CHAROM_CS" => driven_by_pla(self.vic_running()),
            // Cartridge ROM selects stay inactive without a cartridge.
            "ROML" | "ROMH" => driven_by_pla(false),
            _ => LogicLevel::Floating,
        }
    }

    fn resolve_pin(&self, designator: &str, pin: u8) -> Result<&str, MeasureError> {
        let c = self
            .board
            .component(designator)
            .ok_or_else(|| MeasureError::NoSuchComponent(designator.to_string()))?;
        let p = c
            .pin(pin)
            .ok_or_else(|| MeasureError::NoSuchPin(designator.to_string(), pin))?;
        Ok(&p.net)
    }

    /// Multimeter on DC volts, black probe on GND.
    pub fn measure_dc(&self, designator: &str, pin: u8) -> Result<f32, MeasureError> {
        let net = self.resolve_pin(designator, pin)?;
        let v5 = self.rail("+5V");
        Ok(match self.board.net(net).map(|n| n.kind) {
            Some(NetKind::Dc) => self.rail(net),
            Some(NetKind::Ac | NetKind::Gnd) => 0.0,
            // Average voltage a DMM shows on a digital line.
            Some(NetKind::Logic) | None => match self.net_level(net) {
                LogicLevel::Low => {
                    if self.powered {
                        0.08
                    } else {
                        0.0
                    }
                }
                LogicLevel::High => (v5 - 0.3).max(0.0),
                LogicLevel::Pulsing => v5 * 0.45,
                LogicLevel::Floating => 1.42,
            },
        })
    }

    /// Multimeter on AC volts.
    pub fn measure_ac(&self, designator: &str, pin: u8) -> Result<f32, MeasureError> {
        let net = self.resolve_pin(designator, pin)?;
        Ok(match self.board.net(net).map(|n| n.kind) {
            Some(NetKind::Ac) => self.rail(net),
            _ => 0.0,
        })
    }

    /// Logic probe on a pin.
    pub fn probe_logic(&self, designator: &str, pin: u8) -> Result<LogicLevel, MeasureError> {
        let net = self.resolve_pin(designator, pin)?;
        Ok(match self.board.net(net).map(|n| n.kind) {
            Some(NetKind::Gnd) => LogicLevel::Low,
            Some(NetKind::Ac) => LogicLevel::Floating,
            Some(NetKind::Dc) => {
                if self.rail(net) > 2.4 {
                    LogicLevel::High
                } else {
                    LogicLevel::Low
                }
            }
            Some(NetKind::Logic) | None => self.net_level(net),
        })
    }
}

/// CPU address/data bus lines and R/W.
fn is_bus_line(net: &str) -> bool {
    let numbered = |prefix: char, max: u8| {
        net.strip_prefix(prefix)
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| n <= max)
    };
    net == "RW" || numbered('A', 15) || numbered('D', 7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin;

    fn sim(faults: Vec<Fault>) -> Simulation {
        let mut s = Simulation::new(builtin::board("250469").unwrap(), faults);
        s.set_power(true);
        s
    }

    #[test]
    fn healthy_machine_boots() {
        let s = sim(vec![]);
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
        assert!((s.measure_dc("U6", 6).unwrap() - 5.05).abs() < 1e-3);
        assert!((s.measure_dc("U9", 28).unwrap() - 9.02).abs() < 1e-3);
        assert_eq!(s.probe_logic("U6", 39).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.probe_logic("U4", 22).unwrap(), LogicLevel::Pulsing);
    }

    #[test]
    fn powered_off_reads_zero() {
        let mut s = sim(vec![]);
        s.set_power(false);
        assert!(!s.power_led());
        assert_eq!(s.measure_dc("U6", 6).unwrap(), 0.0);
        assert_eq!(s.measure_dc("U6", 7).unwrap(), 0.0);
        assert_eq!(s.probe_logic("U6", 39).unwrap(), LogicLevel::Low);
    }

    #[test]
    fn dead_pla_black_screen_floating_selects() {
        let s = sim(vec![Fault::Dead {
            component: "U8".into(),
        }]);
        assert!(s.power_led());
        assert_eq!(s.screen(), Screen::Black);
        assert_eq!(s.audio(), Audio::Silent);
        // CPU is clocked and runs (garbage), so the bus toggles...
        assert_eq!(s.probe_logic("U6", 7).unwrap(), LogicLevel::Pulsing);
        // ...but the ROM chip select from the PLA is not driven.
        assert_eq!(s.probe_logic("U4", 22).unwrap(), LogicLevel::Floating);
        assert!((s.measure_dc("U4", 22).unwrap() - 1.42).abs() < 1e-3);
        // Supply on the board is fine; VIC-II still clocks the DRAM.
        assert!(s.measure_dc("U4", 28).unwrap() > 4.9);
        assert_eq!(s.probe_logic("U10", 5).unwrap(), LogicLevel::Pulsing);
    }

    #[test]
    fn blown_fuse_boots_but_silent() {
        let s = sim(vec![Fault::Open {
            component: "F1".into(),
        }]);
        assert_eq!(s.screen(), Screen::Ready);
        assert_eq!(s.audio(), Audio::Silent);
        assert!((s.measure_ac("F1", 1).unwrap() - 9.6).abs() < 1e-3);
        assert_eq!(s.measure_ac("F1", 2).unwrap(), 0.0);
        assert_eq!(s.measure_dc("VR1", 3).unwrap(), 0.0);
        assert_eq!(s.measure_dc("U9", 28).unwrap(), 0.0);
    }

    #[test]
    fn dead_regulator_same_symptom_different_readings() {
        let s = sim(vec![Fault::Dead {
            component: "VR1".into(),
        }]);
        assert_eq!(s.audio(), Audio::Silent);
        assert!(s.measure_ac("F1", 2).unwrap() > 9.0);
        assert_eq!(s.measure_dc("VR1", 3).unwrap(), 0.0);
    }

    #[test]
    fn dead_oscillator_no_signal() {
        let s = sim(vec![Fault::Dead {
            component: "U20".into(),
        }]);
        assert!(s.power_led());
        assert_eq!(s.screen(), Screen::NoSignal);
        assert_eq!(s.probe_logic("U7", 22).unwrap(), LogicLevel::Low);
        assert_eq!(s.probe_logic("U6", 1).unwrap(), LogicLevel::Low);
    }

    #[test]
    fn dead_char_rom_garbage() {
        let s = sim(vec![Fault::Dead {
            component: "U5".into(),
        }]);
        assert_eq!(s.screen(), Screen::Garbage);
    }

    #[test]
    fn replace_requires_power_off_and_fixes() {
        let mut s = sim(vec![Fault::Dead {
            component: "U8".into(),
        }]);
        assert!(s.replace("U8").is_err());
        s.set_power(false);
        s.replace("U8").unwrap();
        s.set_power(true);
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn overvoltage_supply_kills_pla() {
        let mut s = sim(vec![Fault::Overvoltage {
            component: "PSU".into(),
            volts: 6.4,
        }]);
        assert!(s.is_dead("U8"));
        assert_eq!(s.events().len(), 1);
        // Replacing the PLA alone and powering up again kills the new one.
        s.set_power(false);
        s.replace("U8").unwrap();
        s.set_power(true);
        assert!(s.is_dead("U8"));
        // Fix the supply first, then the PLA.
        s.set_power(false);
        s.replace("PSU").unwrap();
        s.replace("U8").unwrap();
        s.set_power(true);
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn unknown_pin_is_an_error() {
        let s = sim(vec![]);
        assert_eq!(
            s.measure_dc("U6", 99),
            Err(MeasureError::NoSuchPin("U6".into(), 99))
        );
        assert!(matches!(
            s.probe_logic("U99", 1),
            Err(MeasureError::NoSuchComponent(_))
        ));
    }
}
