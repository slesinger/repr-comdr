//! Multimode filter: two integrators in a loop, each with its external
//! capacitor on CAP1A/B and CAP2A/B (C70/C71 on 250469).

use super::{FilterCap, NOMINAL_FILTER_PF, PAL_CLOCK_HZ};

/// Cutoff range with the nominal capacitors, Hz, for FC = 0 and FC = 2047
/// (data sheet: 30 Hz to 12 kHz, linear on the 8580).
const FC_MIN_HZ: f64 = 30.0;
const FC_MAX_HZ: f64 = 12_000.0;

#[derive(Clone, Debug)]
pub(super) struct Filter {
    caps: [FilterCap; 2],
    /// Cutoff register, 11 bits, and resonance, 4 bits.
    fc: u32,
    res: u8,
    /// The 6581's curve instead of the 8580's straight line.
    old_curve: bool,
    /// Gain per cycle and the part kept per cycle, of each integrator.
    integ: [(f32, f32); 2],
    damp: f32,
    bp: f32,
    lp: f32,
}

impl Filter {
    pub fn new() -> Self {
        let mut f = Filter {
            caps: [FilterCap::NOMINAL; 2],
            fc: 0,
            res: 0,
            old_curve: false,
            integ: [(0.0, 1.0); 2],
            damp: 1.0,
            bp: 0.0,
            lp: 0.0,
        };
        f.update();
        f
    }

    pub fn set_caps(&mut self, caps: [FilterCap; 2]) {
        self.caps = caps;
        self.update();
    }

    pub fn set_old_curve(&mut self, on: bool) {
        self.old_curve = on;
        self.update();
    }

    pub fn set_cutoff(&mut self, fc: u32) {
        self.fc = fc;
        self.update();
    }

    pub fn set_resonance(&mut self, res: u8) {
        self.res = res;
        self.update();
    }

    fn update(&mut self) {
        let dt = 1.0 / PAL_CLOCK_HZ;
        let x = f64::from(self.fc) / 2047.0;
        let base = if self.old_curve {
            // Hardly moves at first, then opens quickly (estimate).
            200.0 + (FC_MAX_HZ - 200.0) * x.powi(3)
        } else {
            FC_MIN_HZ + (FC_MAX_HZ - FC_MIN_HZ) * x
        };
        self.integ = self.caps.map(|cap| match cap {
            FilterCap::Shorted => (0.0, 0.0),
            FilterCap::Present { pf, leak_ohms } => {
                let c = f64::from(pf.max(1));
                let f = base * f64::from(NOMINAL_FILTER_PF) / c;
                // The loop is unstable much above 1 per cycle; a real
                // integrator that fast just stops filtering.
                let gain = (std::f64::consts::TAU * f * dt).min(1.0);
                let leak =
                    leak_ohms.map_or(0.0, |r| (dt / (f64::from(r.max(1)) * c * 1e-12)).min(1.0));
                (gain as f32, (1.0 - leak) as f32)
            }
        });
        // Resonance: Q from 0.707 (RES = 0) to ~2.3 (RES = 15).
        self.damp = 1.0 / (0.707 + f32::from(self.res) / 15.0 * 1.6);
    }

    pub fn at_rest(&self) -> bool {
        self.bp.abs() < 1e-5 && self.lp.abs() < 1e-5
    }

    /// Drop what is left in an [`at_rest`](Self::at_rest) filter.
    pub fn settle(&mut self) {
        self.bp = 0.0;
        self.lp = 0.0;
    }

    /// One phi2 cycle; the sum of the outputs selected by `$D418` bits 4-6.
    #[inline]
    pub fn clock(&mut self, input: f32, mode_vol: u8) -> f32 {
        let hp = input - self.lp - self.damp * self.bp;
        let [(g1, keep1), (g2, keep2)] = self.integ;
        self.bp = ((self.bp + g1 * hp) * keep1).clamp(-4.0, 4.0);
        self.lp = ((self.lp + g2 * self.bp) * keep2).clamp(-4.0, 4.0);
        let mut out = 0.0;
        if mode_vol & 0x10 != 0 {
            out += self.lp;
        }
        if mode_vol & 0x20 != 0 {
            out += self.bp;
        }
        if mode_vol & 0x40 != 0 {
            out += hp;
        }
        out
    }
}
