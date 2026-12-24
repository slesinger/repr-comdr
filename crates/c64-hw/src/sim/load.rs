//! DC load on the supply rails: what each part draws, how far a supply sags
//! under it, how much current an ammeter in the supply lead reads, and how
//! warm the parts get.
//!
//! Resistive model, deliberately simple: a working chip is a resistor of
//! `nominal / i_ma` from its supply pin to GND, a part failed short is the
//! low resistance it shows the ohmmeter ([`Simulation::resistive_elements`]).
//! A supply is an ideal source behind `r_int_ohms`; above `i_limit_a` it
//! folds down to the voltage at which the load draws exactly the limit
//! (the brick's current limit), so one shorted chip pulls the whole rail down
//! and gets hot. Temperatures are steady state: ambient + watts * theta_ja.

use super::*;

/// Room temperature at the bench, °C.
pub const AMBIENT_C: f32 = 25.0;

/// One load on a DC rail.
#[derive(Debug, Clone, PartialEq)]
pub struct PartLoad {
    pub designator: String,
    pub net: String,
    pub amps: f32,
}

impl Simulation {
    /// Supply nets fed from `start` through closed fuses and switches: they
    /// carry the same voltage and the same supply current.
    pub(super) fn rail_group(&self, start: &str) -> Vec<String> {
        let mut group = vec![start.to_string()];
        let mut grew = true;
        while grew {
            grew = false;
            for c in &self.board.components {
                if self.is_open(&c.designator) || self.is_removed(&c.designator) {
                    continue;
                }
                let pairs: Vec<(String, String)> = match c.kind {
                    ComponentKind::Fuse => vec![("IN".into(), "OUT".into())],
                    ComponentKind::Switch => (1..=4)
                        .map(|p| (format!("IN{p}"), format!("OUT{p}")))
                        .collect(),
                    _ => continue,
                };
                for (i, o) in pairs {
                    let (Some(i), Some(o)) = (c.pin_named(&i), c.pin_named(&o)) else {
                        continue;
                    };
                    if group.contains(&i.net) && !group.contains(&o.net) {
                        group.push(o.net.clone());
                        grew = true;
                    }
                }
            }
        }
        group
    }

    /// Every load from `net` to GND as (part, ohms): working chips by their
    /// supply current, failed-short and leaky parts by their resistance.
    pub(super) fn loads_on(&self, net: &str) -> Vec<(String, f32)> {
        let Some(n) = self.board.net(net) else {
            return Vec::new();
        };
        if n.kind != NetKind::Dc || n.nominal <= 0.0 {
            return Vec::new();
        }
        let mut out = Vec::new();
        for c in &self.board.components {
            if c.off_board || !is_chip(c.kind) || self.is_removed(&c.designator) {
                continue;
            }
            if !c.pins.iter().any(|p| p.net == net) {
                continue;
            }
            // The SID's 9 V VDD has its own figure; every other supply pin
            // is the chip's +5 V.
            let ma = if c.kind == ComponentKind::Sid && n.nominal > 6.0 {
                c.param("i9_ma", 0.0)
            } else {
                c.param("i_ma", 0.0)
            };
            if ma > 0.0 {
                out.push((c.designator.clone(), n.nominal / (ma * 1e-3)));
            }
        }
        let gnd = |x: &str| self.board.net(x).is_some_and(|n| n.kind == NetKind::Gnd);
        for e in self.resistive_elements() {
            if (e.a == net && gnd(&e.b)) || (e.b == net && gnd(&e.a)) {
                out.push((e.part, e.ohms.max(network::MIN_OHMS)));
            }
        }
        out
    }

    /// Output voltage of a supply's DC pin on `net` with open-circuit voltage
    /// `vs`, under the load of everything on that rail.
    pub(super) fn loaded_supply_volts(&self, psu: &ComponentDef, net: &str, vs: f32) -> f32 {
        let g: f32 = self
            .rail_group(net)
            .iter()
            .flat_map(|n| self.loads_on(n))
            .map(|(_, ohms)| 1.0 / ohms)
            .sum();
        let r_int = psu.param("r_int_ohms", 0.0);
        let i_limit = psu.param("i_limit_a", f32::INFINITY);
        let v = vs / (1.0 + r_int * g);
        if v * g > i_limit { i_limit / g } else { v }
    }

    /// Current through every load on every DC rail, at the present voltages
    /// (empty with the power off).
    pub fn rail_loads(&self) -> Vec<PartLoad> {
        if !self.powered {
            return Vec::new();
        }
        let v = self.voltages();
        let mut out = Vec::new();
        for n in &self.board.nets {
            let volts = v.get(&n.name).copied().unwrap_or(0.0);
            if volts <= 0.0 {
                continue;
            }
            for (part, ohms) in self.loads_on(&n.name) {
                out.push(PartLoad {
                    designator: part,
                    net: n.name.clone(),
                    amps: volts / ohms,
                });
            }
        }
        out
    }

    /// Heat the part turns into, watts: its loads on the rails, plus the
    /// drop across a pass transistor feeding a rail.
    pub fn part_watts(&self, designator: &str) -> f32 {
        if !self.powered {
            return 0.0;
        }
        self.part_watts_with(&self.voltages(), &self.rail_loads(), designator)
    }

    fn part_watts_with(
        &self,
        v: &HashMap<String, f32>,
        loads: &[PartLoad],
        designator: &str,
    ) -> f32 {
        let mut w: f32 = loads
            .iter()
            .filter(|l| l.designator == designator)
            .map(|l| l.amps * v.get(&l.net).copied().unwrap_or(0.0))
            .sum();
        if let Some(c) = self.board.component(designator) {
            if c.kind == ComponentKind::Npn {
                let (Some(cn), Some(en)) = (c.pin_named("C"), c.pin_named("E")) else {
                    return w;
                };
                let on_rail = self
                    .board
                    .net(&en.net)
                    .is_some_and(|n| n.kind == NetKind::Dc);
                if on_rail {
                    let i: f32 = loads
                        .iter()
                        .filter(|l| l.net == en.net)
                        .map(|l| l.amps)
                        .sum();
                    let drop = v.get(&cn.net).copied().unwrap_or(0.0)
                        - v.get(&en.net).copied().unwrap_or(0.0);
                    w += i * drop.max(0.0);
                }
            }
        }
        w
    }

    /// Steady-state temperature of every part on the board, °C (one supply
    /// solve for all of them).
    pub fn steady_temperatures(&self) -> HashMap<String, f32> {
        let (v, loads) = if self.powered {
            (self.voltages(), self.rail_loads())
        } else {
            (HashMap::new(), Vec::new())
        };
        self.board
            .components
            .iter()
            .map(|c| {
                let w = if self.powered && !self.is_removed(&c.designator) {
                    self.part_watts_with(&v, &loads, &c.designator)
                } else {
                    0.0
                };
                let t = AMBIENT_C + w * c.param("theta_ja", theta_ja(c.kind));
                (c.designator.clone(), t)
            })
            .collect()
    }

    /// Advance the parts' temperatures by `seconds` towards their steady
    /// state (or ambient with the power off): first-order lag with the
    /// part's thermal time constant (`tau_s`, by package, see [`tau_s`]).
    pub(crate) fn heat_step(&mut self, seconds: f32) {
        let target = self.steady_temperatures();
        for c in &self.board.components {
            let goal = target.get(&c.designator).copied().unwrap_or(AMBIENT_C);
            let tau = c.param("tau_s", tau_s(c.kind)).max(0.1);
            let t = self.temps.entry(c.designator.clone()).or_insert(AMBIENT_C);
            *t += (goal - *t) * (1.0 - (-seconds / tau).exp());
            let now = *t;
            let peak = self
                .peak_temps
                .entry(c.designator.clone())
                .or_insert(AMBIENT_C);
            *peak = peak.max(now);
        }
    }

    /// Temperature of a part's body now, °C: it heats up and cools down
    /// over seconds (#22), unlike [`Self::part_temperature_c`].
    pub fn part_temperature_now_c(&self, designator: &str) -> f32 {
        if self.is_removed(designator) {
            return AMBIENT_C;
        }
        self.temps.get(designator).copied().unwrap_or(AMBIENT_C)
    }

    /// Steady-state temperature of a part's body, °C.
    pub fn part_temperature_c(&self, designator: &str) -> f32 {
        let Some(c) = self.board.component(designator) else {
            return AMBIENT_C;
        };
        if self.is_removed(designator) {
            return AMBIENT_C;
        }
        AMBIENT_C + self.part_watts(designator) * c.param("theta_ja", theta_ja(c.kind))
    }

    /// Ammeter in series with one lead of the power supply (a break-out
    /// cable at the power socket): DC amps the board draws through that pin.
    /// Anywhere else the meter cannot be put in series without cutting a
    /// trace, so only supply pins on DC rails are measurable.
    pub fn measure_current(&self, designator: &str, pin: u8) -> Result<f32, MeasureError> {
        let net = self.resolve_pin(designator, pin)?.to_string();
        let c = self.board.component(designator).expect("resolved above");
        let dc = self.board.net(&net).is_some_and(|n| n.kind == NetKind::Dc);
        if c.kind != ComponentKind::PowerSupply || !dc {
            return Err(MeasureError::NotInSeries(designator.to_string(), pin));
        }
        let group = self.rail_group(&net);
        Ok(self
            .rail_loads()
            .iter()
            .filter(|l| group.contains(&l.net))
            .map(|l| l.amps)
            .sum())
    }
}

/// Junction/body-to-air thermal resistance, °C/W, by package (typical
/// plastic DIP and TO-92 figures; estimates, override with `theta_ja`).
/// Thermal time constant by package, seconds: big DIPs warm up slowly, a
/// small transistor in seconds. Estimates; a part may override `tau_s`.
fn tau_s(kind: ComponentKind) -> f32 {
    use ComponentKind::*;
    match kind {
        Pla | Cpu | Vic | Cia | Sid => 25.0,
        RomBasic | RomKernal | RomChar | Dram | Oscillator => 15.0,
        Logic => 10.0,
        Npn | Zener => 6.0,
        _ => 12.0,
    }
}

fn theta_ja(kind: ComponentKind) -> f32 {
    use ComponentKind::*;
    match kind {
        Pla => 40.0,
        Cpu | Vic | Cia => 45.0,
        Sid | RomBasic | RomKernal | RomChar => 55.0,
        Oscillator | Dram => 70.0,
        Logic => 90.0,
        Npn | Zener => 200.0,
        _ => 150.0,
    }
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

    fn short(d: &str) -> Fault {
        Fault::Short {
            component: d.into(),
        }
    }

    #[test]
    fn healthy_board_draws_about_half_an_amp() {
        let s = sim(vec![]);
        let i = s.measure_current("PSU", 4).unwrap();
        assert!((0.4..0.65).contains(&i), "{i} A");
        // The VIC is the warmest chip, warm but fine to touch.
        let vic = s.part_temperature_c("U7");
        assert!((40.0..60.0).contains(&vic), "{vic} °C");
        assert!(s.part_temperature_c("U21") < 26.0);
        // Q5 drops ~13 V at the SID's 10 mA.
        let q5 = s.part_watts("Q5");
        assert!((0.1..0.2).contains(&q5), "{q5} W");
    }

    #[test]
    fn ammeter_only_in_the_supply_lead() {
        let s = sim(vec![]);
        assert_eq!(
            s.measure_current("U6", 6),
            Err(MeasureError::NotInSeries("U6".into(), 6))
        );
        assert!(s.measure_current("PSU", 6).is_err(), "9 V AC lead");
        let mut s = s;
        s.set_power(false);
        assert_eq!(s.measure_current("PSU", 4).unwrap(), 0.0);
        assert_eq!(s.part_temperature_c("U7"), AMBIENT_C);
    }

    #[test]
    fn shorted_chip_pulls_the_rail_down_and_cooks() {
        let s = sim(vec![short("U1")]);
        let v5 = s.measure_dc("U6", 6).unwrap();
        assert!(v5 < 2.5, "{v5} V");
        // The brick sits at its current limit.
        assert!((s.measure_current("PSU", 4).unwrap() - 1.5).abs() < 1e-3);
        assert_eq!(s.screen(), Screen::NoSignal);
        assert!(!s.power_led());
        // The culprit is the hot one; the rest are cooler than usual.
        let hot = s.part_temperature_c("U1");
        assert!(hot > 100.0, "{hot} °C");
        assert!(s.part_temperature_c("U2") < 35.0);
        assert!(s.part_temperature_c("U7") < s.part_temperature_c("U1"));
        // Power off: the ohmmeter finds the short on the +5 V rail.
        let mut s = s;
        s.set_power(false);
        let r = s.measure_ohms_to_gnd("U6", 6).unwrap().unwrap();
        assert!(r < 2.0, "{r} Ω");
        // Lifting the chip clears the rail.
        s.remove("U1").unwrap();
        // What stays is the bias of the modulator's colour stage, 3.3 k + 5.6 k.
        let r = s.measure_ohms_to_gnd("U6", 6).unwrap().unwrap();
        assert!((r - 8900.0).abs() < 1.0, "{r} Ω");
    }

    #[test]
    fn replacing_the_shorted_chip_fixes_it() {
        let mut s = sim(vec![short("U1")]);
        s.set_power(false);
        s.replace("U1").unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn shorted_decoupling_cap_collapses_the_rail() {
        let s = sim(vec![short("C7")]);
        assert!(s.measure_dc("U6", 6).unwrap() < 0.5);
        assert!(s.part_temperature_c("C7") > 60.0);
    }
}
