//! Levels of the control, port and video nets the running machine does not
//! report itself: what a chip drives when it is alive, what is left of the
//! line (a pull-up, or nothing) when it is not.

use super::modulator::Point;
use super::*;

/// Nets every pin of which only listens, or where a shorted pin wins: a
/// stuck pin on one of them holds the whole net. The CPU buses, the DRAM
/// address lines, the reset chain and the TOD clock have their own rules
/// (`Wiring`, `logic_driver`).
fn holds_its_net(net: &str) -> bool {
    let own_rules = is_bus_line(net)
        || data_bit(net).is_some()
        || net.starts_with("MA")
        || matches!(
            net,
            "RESET" | "RESET_N" | "RESET_RC" | "EXTRES" | "TOD" | "TOD_IN"
        );
    !own_rules
}

/// Pins without which a chip does nothing useful, by name.
fn is_control_pin(kind: ComponentKind, pin: &str) -> bool {
    match kind {
        ComponentKind::Dram => matches!(pin, "/RAS" | "/CAS" | "/W"),
        ComponentKind::RomBasic | ComponentKind::RomKernal | ComponentKind::RomChar => {
            matches!(pin, "/CS" | "/OE" | "CS2")
        }
        ComponentKind::Sid => {
            matches!(pin, "/CS" | "R/W" | "PHI2" | "/RES")
                || matches!(pin, "A0" | "A1" | "A2" | "A3" | "A4")
        }
        ComponentKind::Cia => {
            matches!(pin, "/CS" | "R/W" | "PHI2" | "/RES") || pin.starts_with("RS")
        }
        ComponentKind::Vic => matches!(pin, "COLOR CLK" | "DOT CLK"),
        ComponentKind::Cpu => matches!(pin, "PHI0" | "RDY" | "AEC" | "R/W" | "/RES"),
        ComponentKind::Pla => {
            matches!(pin, "R/W" | "PHI0" | "AEC" | "/RAS" | "/CAS") || address_bit(pin).is_some()
        }
        _ => false,
    }
}

impl Simulation {
    /// The level a shorted pin of a part in the board holds `net` at.
    pub(super) fn held_level(&self, net: &str) -> Option<LogicLevel> {
        if !holds_its_net(net) {
            return None;
        }
        self.faults.iter().find_map(|f| match f {
            Fault::StuckPin {
                component,
                pin,
                level,
            } if !self.is_removed(component) => {
                let on_net = self
                    .board
                    .component(component)
                    .and_then(|c| c.pin(*pin))
                    .is_some_and(|p| p.net == net);
                on_net.then_some(match level {
                    PinLevel::Low => LogicLevel::Low,
                    PinLevel::High => LogicLevel::High,
                })
            }
            _ => None,
        })
    }

    /// A control pin of the chip is off its pad or held by a short: the chip
    /// cannot do its work.
    pub(super) fn control_pin_fault(&self, c: &ComponentDef) -> bool {
        if self.faults.is_empty() {
            return false;
        }
        c.pins
            .iter()
            .filter(|p| is_control_pin(c.kind, &p.name))
            .any(|p| {
                self.has_cold_joint(&c.designator, p.number)
                    || self.held_level(&p.net).is_some()
                    || self.faults.iter().any(|f| {
                        matches!(f, Fault::StuckPin { component, pin, .. }
                            if *component == c.designator && *pin == p.number)
                    })
            })
    }

    /// The CIA whose port or control output is on `net` works.
    fn cia_works(&self, select: &str) -> bool {
        let v = self.voltages();
        self.board
            .components_of(ComponentKind::Cia)
            .find(|c| c.pins.iter().any(|p| p.net == select))
            .is_some_and(|c| !self.is_dead(&c.designator) && self.chip_powered(c, &v))
    }

    /// Level of a net that is neither a CPU bus line nor a rail and that the
    /// running machine did not answer for. `None`: not one of these.
    pub(super) fn control_level(&self, net: &str) -> Option<LogicLevel> {
        use LogicLevel::*;
        let when = |on: bool, yes: LogicLevel, no: LogicLevel| if on { yes } else { no };
        if let Some((p, v)) = self.video_point(net) {
            return Some(match p {
                Point::Signal => Pulsing,
                Point::Steady(_) => when(v > 2.0, High, Low),
            });
        }
        let vic = self.vic_running();
        // An open collector output with a pull-up: high unless pulled.
        let pulled_up = |l: Option<LogicLevel>| match l {
            None | Some(Floating) => High,
            Some(l) => l,
        };
        let both = |a: &str, b: &str| {
            let (a, b) = (self.net_level(a), self.net_level(b));
            if a == Low || b == Low {
                Low
            } else if a == Pulsing || b == Pulsing {
                Pulsing
            } else {
                High
            }
        };
        let inverted = |n: &str| match self.net_level(n) {
            Low => High,
            Pulsing => Pulsing,
            _ => Low,
        };
        Some(match net {
            // Pull-ups on the board (RP3-RP6), nothing pulling.
            "IRQ" | "GAME" | "EXROM" | "DMA" | "CASS_READ" | "CNT1" | "SP1" | "CNT2" | "SP2"
            | "FLAG2" => High,
            "NMI" => pulled_up(self.logic_driver("NMI", || inverted("NMI_DRV"))),
            "NMI_DRV" => when(self.pla_ok(), self.net_level("RESTORE"), Floating),
            // R17 and C59; the key pulls it down (the machine knows).
            "RESTORE_RC" => High,
            "RESTORE" => self
                .logic_driver("RESTORE", || inverted("RESTORE_RC"))
                .unwrap_or(Floating),
            "CASS_SENSE" => {
                let down = self.deck().is_some_and(|d| d.play()) && !self.tape_lost("CASS_SENSE");
                when(down, Low, High)
            }
            "ATN" => High,
            // The joystick button line, through L3.
            "LP" => self.net_level("CIA1_PB4"),
            "CASS_WRITE" => Floating,
            "CIA1_PC" => when(self.cia_works("CIA1_CS"), High, Floating),
            "CIA2_PC" => when(self.cia_works("CIA2_CS"), High, Floating),
            // Serial CLK and DATA have pull-ups (RP6).
            "CIA2_PA6" | "CIA2_PA7" => High,
            n if n.starts_with("CIA1_P") => when(self.cia_works("CIA1_CS"), High, Floating),
            n if n.starts_with("CIA2_P") => when(self.cia_works("CIA2_CS"), High, Floating),
            "BA" => match &self.machine {
                _ if !vic => Low,
                Some(m) if m.vic_bus().stops_cpu() => Pulsing,
                _ => High,
            },
            "AEC" => when(vic, Pulsing, Low),
            "RDY" => self
                .logic_driver("RDY", || both("BA", "DMA"))
                .unwrap_or(Floating),
            "CPU_AEC" => self
                .logic_driver("CPU_AEC", || both("AEC", "DMA"))
                .unwrap_or(Floating),
            "ROM_CS" => self
                .logic_driver("ROM_CS", || {
                    match self.machine.as_ref().and_then(|m| m.probe(net)) {
                        Some(Floating) | None => both("KERNAL_CS", "BASIC_CS"),
                        Some(l) => l,
                    }
                })
                .unwrap_or(Floating),
            "RAM_RW" | "VIC_CS" | "SID_CS" | "IO1" | "IO2" => when(self.pla_ok(), High, Floating),
            // MA0-MA5 are shared with the VIC-II, MA6 and MA7 come from the
            // PLA, which latches the VIC-II's VA6 and VA7.
            "MA6" | "MA7" => when(vic && self.pla_ok(), Pulsing, Floating),
            n if n.starts_with("MA") => when(vic, Pulsing, Floating),
            "VA6" | "VA7" => when(vic, Pulsing, Floating),
            "D8" | "D9" | "D10" | "D11" => {
                let w = self.wiring().color_ram;
                let bit = 1 << (data_bit(net).unwrap_or(8) - 8);
                if w.alive && w.stuck_mask & bit != 0 {
                    when(w.stuck_val & bit != 0, High, Low)
                } else {
                    when(vic && w.alive, Pulsing, Floating)
                }
            }
            "XTAL_1" | "XTAL_2" => when(self.clock_running(), Pulsing, Low),
            "VIC_LUM" | "VIC_COLOR" => when(vic, Pulsing, Low),
            // The SID discharges the paddle capacitors; without a paddle
            // nothing charges them again.
            n if n.starts_with("POT_") => Low,
            n if n.starts_with("SID_") => when(self.works(ComponentKind::Sid), High, Floating),
            // Unused gates: open TTL inputs read high.
            "NC_U3_3" => self.unused_gate("U3", High),
            "NC_U23_4" | "NC_U23_8" | "NC_U23_12" => self.unused_gate("U23", Low),
            _ => return None,
        })
    }

    fn unused_gate(&self, designator: &str, out: LogicLevel) -> LogicLevel {
        let v = self.voltages();
        match self.board.component(designator) {
            Some(c) if !self.is_dead(designator) && self.chip_powered(c, &v) => out,
            _ => LogicLevel::Floating,
        }
    }

    /// DC level of an analog pin (average of its signal), if it has one.
    pub(super) fn analog_volts(&self, net: &str) -> Option<f32> {
        if !self.powered {
            return None;
        }
        if let Some((_, v)) = self.video_point(net) {
            return Some(v);
        }
        let video = |v: f32| if self.vic_running() { v } else { 0.0 };
        let sid = |v: f32| {
            if self.works(ComponentKind::Sid) {
                v
            } else {
                0.0
            }
        };
        Some(match net {
            "VIC_LUM" => video(1.7),
            "VIC_COLOR" => video(COLOR_BIAS),
            "XTAL_1" | "XTAL_2" => {
                if self.clock_running() {
                    XTAL_BIAS
                } else {
                    0.0
                }
            }
            n if n.starts_with("SID_CAP") => sid(SID_CAP_BIAS),
            "SID_EXT_IN" => sid(SID_EXT_BIAS),
            n if n.starts_with("POT_") => 0.05,
            _ => return None,
        })
    }
}

/// Working points of analog pins, volts. ESTIMATES, to be measured: the
/// 8580's filter works around half of its 9 V supply, EXT IN is biased to
/// about half of it inside the chip.
pub(super) const SID_CAP_BIAS: f32 = 4.7;
const SID_EXT_BIAS: f32 = 4.5;
pub(super) const COLOR_BIAS: f32 = 1.5;
pub(super) const XTAL_BIAS: f32 = 2.2;
