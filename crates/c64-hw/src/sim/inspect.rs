//! Looking closely at a part under the magnifier (#39): visible damage.
//! Most faults are invisible (a dead chip looks like a good one); these are
//! the ones a technician can spot with a loupe.

use super::*;

impl Simulation {
    /// What the magnifier shows on a part: one line per visible defect,
    /// empty when it looks fine.
    pub fn inspect(&self, designator: &str) -> Vec<String> {
        let mut out = Vec::new();
        let Some(c) = self.board.component(designator) else {
            return out;
        };
        if self.is_removed(designator) {
            return out;
        }
        for f in self.faults.iter().filter(|f| f.component() == designator) {
            match f {
                Fault::ColdJoint { pin, .. } => out.push(format!(
                    "pin {pin}: dull grey joint with a hairline crack around the lead"
                )),
                Fault::DirtyContact { pin, .. } => out.push(format!(
                    "pin {}: contact dull and dark, a film of oxide on it",
                    c.pin(*pin)
                        .and_then(|p| p.pad.clone())
                        .unwrap_or_else(|| pin.to_string())
                )),
                Fault::OpenTrace { pin, .. } => out.push(format!(
                    "pin {pin}: hairline crack across the copper trace next to the pad"
                )),
                // Ceramics (below 1 uF here) crack instead of bulging.
                Fault::Open { .. } if is_ceramic(c) => {
                    out.push("hairline crack through the ceramic body".into())
                }
                Fault::Short { .. } | Fault::Leaky { .. } if is_ceramic(c) => {
                    out.push("small crack and a dark burn spot on the ceramic body".into())
                }
                Fault::Short { .. } | Fault::Leaky { .. } if c.kind == ComponentKind::Capacitor => {
                    out.push("top vent bulging, brown crusty residue at the base".into())
                }
                Fault::Dried { .. } => out.push("top slightly domed".into()),
                Fault::Open { .. } if c.kind == ComponentKind::Fuse => {
                    out.push("fuse element broken, inside darkened".into())
                }
                Fault::Short { .. } if is_chip(c.kind) => {
                    out.push("small brown discoloured spot on the package".into())
                }
                _ => {}
            }
        }
        let peak = self
            .peak_temps
            .get(designator)
            .copied()
            .unwrap_or(AMBIENT_C);
        if peak >= 150.0 && !out.iter().any(|l| l.contains("discoloured")) {
            out.push("package discoloured by heat".into());
        }
        out
    }
}

/// Damage that shows on the board without a loupe (#81): what the game
/// paints on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glance {
    /// Brown-black soot on the board around a part that got very hot.
    Scorch,
    /// Dried electrolyte, a brown crust around a leaking capacitor.
    Residue,
}

impl Glance {
    pub fn name(self) -> &'static str {
        match self {
            Glance::Scorch => "scorch",
            Glance::Residue => "residue",
        }
    }
}

impl Simulation {
    /// Every part with damage visible at a glance, in board order. Free: no
    /// tool needed, like a player looking at the board.
    pub fn glance(&self) -> Vec<(String, Glance)> {
        let mut out = Vec::new();
        for c in &self.board.components {
            let d = c.designator.as_str();
            if c.off_board || self.is_removed(d) {
                continue;
            }
            let peak = self.peak_temps.get(d).copied().unwrap_or(AMBIENT_C);
            if peak >= 150.0 {
                out.push((d.to_string(), Glance::Scorch));
            }
            let leaks = self.faults.iter().any(|f| {
                f.component() == d
                    && matches!(f, Fault::Short { .. } | Fault::Leaky { .. })
                    && c.kind == ComponentKind::Capacitor
                    && !is_ceramic(c)
            });
            if leaks {
                out.push((d.to_string(), Glance::Residue));
            }
        }
        out
    }
}

fn is_ceramic(c: &ComponentDef) -> bool {
    c.kind == ComponentKind::Capacitor && c.param("uf", 0.0) < 1.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin;

    fn sim(faults: Vec<Fault>) -> Simulation {
        Simulation::new(builtin::board("250469").unwrap(), faults)
    }

    #[test]
    fn visible_and_invisible_faults() {
        let s = sim(vec![
            Fault::ColdJoint {
                component: "U11".into(),
                pin: 17,
            },
            Fault::Short {
                component: "C66".into(),
            },
            Fault::Dead {
                component: "U5".into(),
            },
            Fault::Open {
                component: "F1".into(),
            },
        ]);
        assert!(s.inspect("U11")[0].contains("pin 17"));
        assert!(s.inspect("C66")[0].contains("bulging"));
        assert!(s.inspect("F1")[0].contains("fuse"));
        assert!(s.inspect("U5").is_empty(), "a dead chip looks fine");
        assert!(s.inspect("U7").is_empty());
        let s = sim(vec![Fault::Open {
            component: "C71".into(),
        }]);
        assert!(s.inspect("C71")[0].contains("ceramic"));
    }

    #[test]
    fn glance_shows_soot_and_electrolyte_only() {
        let mut s = Simulation::new(
            crate::builtin::board("250469").unwrap(),
            vec![
                Fault::Leaky {
                    component: "C66".into(),
                    ohms: 50.0,
                },
                Fault::Short {
                    component: "U1".into(),
                },
            ],
        );
        assert_eq!(s.glance(), vec![("C66".to_string(), Glance::Residue)]);
        s.peak_temps.insert("U1".into(), 180.0);
        assert!(s.glance().contains(&("U1".to_string(), Glance::Scorch)));
        s.remove("C66").ok();
        assert!(
            !s.glance().iter().any(|(d, _)| d == "C66"),
            "pulled part takes its crust"
        );
    }
}
