//! From the SID's output pin to the A/V connector, and from the chip's
//! 1 MHz down to audio samples.
//!
//! The board (schematic 250469 Rev B): pin 27 -> R9 10 k with C74 1000 pF to
//! GND -> emitter follower Q3 -> C77 10 uF -> CN5 pin 3. That is a low pass
//! at 15.9 kHz and a high pass at a few Hz that removes the DC level.
//!
//! The chip switches its outputs at phi2, far above what 44.1 kHz can hold.
//! Picking every 22nd value folds those harmonics back as false tones, so
//! the samples are taken through a windowed sinc low pass.

use std::sync::OnceLock;

use super::PAL_CLOCK_HZ;

/// R9 x C74, seconds.
const RC_LOW_PASS_S: f64 = 10_000.0 * 1e-9;
/// C77 into the input of a monitor or the modulator (10 k assumed).
const RC_HIGH_PASS_S: f64 = 10_000.0 * 10e-6;

/// Length of the sinc filter in cycles; about 60 dB of rejection.
const TAPS: usize = 448;
/// Positions between two cycles a sample can fall on.
const PHASES: usize = 32;
/// Middle of the transition band, Hz: flat to ~18 kHz, and what folds back
/// lands above 18 kHz.
const CUTOFF_HZ: f64 = 22_050.0;

/// Turns the pin level per cycle into samples at the A/V connector.
#[derive(Clone, Debug)]
pub struct Output {
    /// The last inputs, newest at the end; at least [`TAPS`] of them.
    input: Vec<f32>,
    /// Inputs in a row with the same value.
    steady: usize,
    low: f32,
    low_gain: f32,
    /// Slow average that the coupling capacitor holds.
    dc: f32,
    dc_gain: f32,
}

impl Output {
    pub fn new(sample_rate: f64) -> Self {
        Output {
            input: vec![0.0; TAPS],
            steady: TAPS,
            low: 0.0,
            low_gain: (1.0 - (-1.0 / (PAL_CLOCK_HZ * RC_LOW_PASS_S)).exp()) as f32,
            dc: 0.0,
            dc_gain: (1.0 - (-1.0 / (sample_rate * RC_HIGH_PASS_S)).exp()) as f32,
        }
    }

    /// The level of pin 27 during one cycle.
    #[inline]
    pub fn push(&mut self, level: f32) {
        let old = self.low;
        self.low += self.low_gain * (level - self.low);
        if (level - self.low).abs() < 1e-6 {
            self.low = level;
        }
        if self.low == old {
            self.steady = (self.steady + 1).min(TAPS);
        } else {
            self.steady = 0;
        }
        if self.input.len() >= 16 * TAPS {
            let from = self.input.len() - TAPS;
            self.input.copy_within(from.., 0);
            self.input.truncate(TAPS);
        }
        self.input.push(self.low);
    }

    /// `cycles` cycles at the constant `level`.
    pub fn push_many(&mut self, level: f32, cycles: u32) {
        if level == self.low && self.steady >= TAPS {
            return; // the window is full of it already
        }
        for _ in 0..cycles {
            self.push(level);
        }
    }

    /// The sample `phase` (0..1) of a cycle after the last pushed one,
    /// limited to -1..1.
    pub fn sample(&mut self, phase: f64) -> f32 {
        let x = if self.steady >= TAPS {
            self.low
        } else {
            let row = ((phase * PHASES as f64) as usize).min(PHASES - 1);
            dot(&self.input[self.input.len() - TAPS..], &kernel()[row])
        };
        self.dc += self.dc_gain * (x - self.dc);
        if (x - self.dc).abs() < 1e-6 {
            self.dc = x;
        }
        (x - self.dc).clamp(-1.0, 1.0)
    }
}

/// Eight sums side by side, which the compiler turns into SIMD.
fn dot(a: &[f32], b: &[f32; TAPS]) -> f32 {
    let mut sums = [0.0f32; 8];
    for (x, y) in a.chunks_exact(8).zip(b.chunks_exact(8)) {
        for i in 0..8 {
            sums[i] += x[i] * y[i];
        }
    }
    sums.iter().sum()
}

/// Windowed sinc, one row per phase, each summing to 1.
fn kernel() -> &'static [[f32; TAPS]] {
    static KERNEL: OnceLock<Vec<[f32; TAPS]>> = OnceLock::new();
    KERNEL.get_or_init(|| {
        let half = TAPS as f64 / 2.0;
        let w = std::f64::consts::TAU * CUTOFF_HZ / PAL_CLOCK_HZ;
        (0..PHASES)
            .map(|p| {
                let shift = (p as f64 + 0.5) / PHASES as f64;
                let row: Vec<f64> = (0..TAPS)
                    .map(|i| {
                        let t = i as f64 + 0.5 - half - shift + 0.5;
                        let sinc = if t.abs() < 1e-9 { w } else { (w * t).sin() / t };
                        // Blackman window.
                        let u = std::f64::consts::PI * t / half;
                        let win = 0.42 + 0.5 * u.cos() + 0.08 * (2.0 * u).cos();
                        sinc * if t.abs() < half { win } else { 0.0 }
                    })
                    .collect();
                let sum: f64 = row.iter().sum();
                std::array::from_fn(|i| (row[i] / sum) as f32)
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RMS of a sine of `hz` after the output stage.
    fn level(hz: f64) -> f32 {
        let mut o = Output::new(44_100.0);
        let step = PAL_CLOCK_HZ / 44_100.0;
        let (mut next, mut out) = (0.0, Vec::new());
        for n in 0..200_000u32 {
            let t = f64::from(n) / PAL_CLOCK_HZ;
            o.push((std::f64::consts::TAU * hz * t).sin() as f32);
            while next < f64::from(n + 1) {
                out.push(o.sample(next - f64::from(n)));
                next += step;
            }
        }
        let tail = &out[out.len() / 2..];
        (tail.iter().map(|x| x * x).sum::<f32>() / tail.len() as f32).sqrt()
    }

    #[test]
    fn passes_the_audible_range_and_stops_what_would_fold_back() {
        let full = std::f32::consts::FRAC_1_SQRT_2;
        assert!((level(1000.0) / full - 1.0).abs() < 0.02);
        // -3 dB at R9 x C74 = 15.9 kHz.
        let corner = level(15_900.0) / full;
        assert!((0.62..0.78).contains(&corner), "{corner}");
        // 45 kHz would be heard as 900 Hz.
        assert!(level(45_000.0) / full < 0.001);
    }

    #[test]
    fn the_coupling_capacitor_blocks_dc() {
        let mut o = Output::new(44_100.0);
        o.push_many(0.5, 1000);
        assert!(o.sample(0.0) > 0.4, "the step is a click");
        for _ in 0..44_100 {
            o.sample(0.0);
        }
        assert!(o.sample(0.0).abs() < 0.01);
    }
}
