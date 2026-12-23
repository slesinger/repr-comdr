//! Oscillator and waveform selector of one voice.

use std::sync::OnceLock;

/// Control register bits.
const SYNC: u8 = 0x02;
const RING: u8 = 0x04;
const TEST: u8 = 0x08;
const TRIANGLE: u8 = 0x10;
const SAWTOOTH: u8 = 0x20;
const PULSE: u8 = 0x40;
const NOISE: u8 = 0x80;

const ACC_MSB: u32 = 0x80_0000;
const LFSR_MASK: u32 = 0x7F_FFFF;
/// Noise register bits that drive the output, from output bit 11 down.
const NOISE_TAPS: [u32; 8] = [20, 18, 14, 11, 9, 5, 2, 0];

/// How long the waveform input of the DAC keeps its charge with no waveform
/// selected, and how long the test bit takes to fill the noise register with
/// ones. Both are leakage on the die, about a second on the 8580; it varies
/// with the chip and its temperature, so these are estimates.
const FLOAT_CYCLES: u32 = 1_000_000;
const LFSR_FILL_CYCLES: u32 = 1_000_000;

#[derive(Clone, Debug)]
pub(super) struct Wave {
    pub acc: u32,
    pub freq: u32,
    pub pw: u32,
    ctrl: u8,
    lfsr: u32,
    /// Output bits of the noise register, kept in step with `lfsr`.
    noise: u16,
    /// 12-bit output, also what OSC3 reads.
    pub out: u16,
    /// Cycles since a waveform was last selected.
    floating: u32,
    /// Cycles the test bit has been held.
    testing: u32,
    /// The accumulator MSB went high in the last cycle.
    pub msb_rose: bool,
}

impl Wave {
    pub fn new() -> Self {
        let mut w = Wave {
            acc: 0,
            freq: 0,
            pw: 0,
            ctrl: 0,
            lfsr: LFSR_MASK,
            noise: 0,
            out: 0,
            floating: FLOAT_CYCLES,
            testing: 0,
            msb_rose: false,
        };
        w.noise = noise_bits(w.lfsr);
        w
    }

    pub fn set_ctrl(&mut self, val: u8) {
        if val & TEST != 0 && self.ctrl & TEST == 0 {
            self.acc = 0;
            self.testing = 0;
        } else if val & TEST == 0 && self.ctrl & TEST != 0 {
            // Letting go of the test bit shifts the register once, with the
            // feedback gate forced high: that restarts an emptied register.
            self.shift(1 ^ (self.lfsr >> 17));
        }
        self.ctrl = val;
    }

    pub fn msb(&self) -> bool {
        self.acc & ACC_MSB != 0
    }

    pub fn synced(&self) -> bool {
        self.ctrl & SYNC != 0
    }

    fn shift(&mut self, feedback: u32) {
        self.lfsr = ((self.lfsr << 1) | (feedback & 1)) & LFSR_MASK;
        self.noise = noise_bits(self.lfsr);
    }

    /// One phi2 cycle of the oscillator.
    #[inline]
    pub fn clock(&mut self) {
        self.msb_rose = false;
        if self.ctrl & TEST != 0 {
            self.testing = self.testing.saturating_add(1);
            if self.testing == LFSR_FILL_CYCLES {
                self.lfsr = LFSR_MASK;
                self.noise = noise_bits(self.lfsr);
            }
            return;
        }
        let old = self.acc;
        self.acc = (old + self.freq) & 0xFF_FFFF;
        let rose = !old & self.acc;
        self.msb_rose = rose & ACC_MSB != 0;
        // The noise register shifts when accumulator bit 19 goes high.
        if rose & 0x08_0000 != 0 {
            self.shift((self.lfsr >> 22) ^ (self.lfsr >> 17));
        }
    }

    /// Whether [`skip`](Self::skip) can stand in for clocking: not while
    /// the noise register is being overwritten cycle by cycle.
    pub fn can_skip(&self) -> bool {
        self.ctrl & NOISE == 0 || self.ctrl & 0x70 == 0
    }

    /// `cycles` clocks at once. The output is left as it was: follow with
    /// one [`clock`](Self::clock) and [`select`](Self::select).
    pub fn skip(&mut self, cycles: u32) {
        if self.ctrl & 0xF0 == 0 {
            self.floating = self.floating.saturating_add(cycles);
        }
        if self.ctrl & TEST != 0 {
            let before = self.testing;
            self.testing = before.saturating_add(cycles);
            if before < LFSR_FILL_CYCLES && self.testing >= LFSR_FILL_CYCLES {
                self.lfsr = LFSR_MASK;
                self.noise = noise_bits(self.lfsr);
            }
            return;
        }
        let old = u64::from(self.acc);
        let new = old + u64::from(self.freq) * u64::from(cycles);
        let shifts = ((new + 0x8_0000) >> 20) - ((old + 0x8_0000) >> 20);
        for _ in 0..shifts {
            self.shift((self.lfsr >> 22) ^ (self.lfsr >> 17));
        }
        self.acc = (new & 0xFF_FFFF) as u32;
    }

    /// Set the output for this cycle. `src_msb` is the MSB of the voice that
    /// ring modulates this one.
    #[inline]
    pub fn select(&mut self, src_msb: bool) {
        let ctrl = self.ctrl;
        if ctrl & 0xF0 == 0 {
            // Nothing drives the DAC: it keeps the last value for a while.
            self.floating = self.floating.saturating_add(1);
            if self.floating >= FLOAT_CYCLES {
                self.out = 0;
            }
            return;
        }
        self.floating = 0;
        let mut w = 0xFFF;
        if ctrl & TRIANGLE != 0 {
            // Ring modulation: the source voice's MSB inverts the fold.
            let fold = self.msb() != (ctrl & RING != 0 && src_msb);
            let t = if fold { !self.acc } else { self.acc };
            // The top 11 bits below the MSB; output bit 0 is always low.
            w &= (t >> 11) as u16 & 0xFFE;
        }
        if ctrl & SAWTOOTH != 0 {
            w &= (self.acc >> 12) as u16;
        }
        // The test bit holds the pulse output high.
        if ctrl & PULSE != 0 && ctrl & TEST == 0 && (self.acc >> 12) < self.pw {
            w = 0;
        }
        if ctrl & NOISE != 0 {
            w &= self.noise;
            if ctrl & 0x70 != 0 {
                self.write_back(w);
            }
        } else if (ctrl & 0x70).count_ones() > 1 {
            w = combined()[combined_index(ctrl)][w as usize];
        }
        self.out = w;
    }

    /// Another waveform selected together with noise pulls the outputs of
    /// the noise register low, and the register keeps the zeros: after a
    /// while the noise is gone until the test bit revives it.
    fn write_back(&mut self, w: u16) {
        for (i, tap) in NOISE_TAPS.iter().enumerate() {
            if w & (0x800 >> i) == 0 {
                self.lfsr &= !(1 << tap);
            }
        }
        self.noise = noise_bits(self.lfsr);
    }
}

fn noise_bits(lfsr: u32) -> u16 {
    NOISE_TAPS
        .iter()
        .enumerate()
        .map(|(i, tap)| (((lfsr >> tap) & 1) as u16) << (11 - i))
        .sum()
}

fn combined_index(ctrl: u8) -> usize {
    match ctrl & 0x70 {
        0x30 => 0,
        0x50 => 1,
        0x60 => 2,
        _ => 3,
    }
}

/// Output of combined waveforms without noise, by the AND of their bits.
///
/// Selecting several waveforms shorts their outputs together. A low bit
/// wins over a high one, and through the R-2R ladder of the DAC it also
/// drags its neighbours down: a high bit survives only with enough high bits
/// around it. This is our own approximation of that effect (one threshold
/// per combination, chosen by ear and by the general shape known from the
/// 8580), not a table sampled from a chip.
fn combined() -> &'static [Vec<u16>; 4] {
    static TABLES: OnceLock<[Vec<u16>; 4]> = OnceLock::new();
    TABLES.get_or_init(|| {
        // Triangle+saw, triangle+pulse, saw+pulse, all three.
        [0.42, 0.62, 0.55, 0.36].map(|limit| (0..0x1000).map(|w| pull_down(w, limit)).collect())
    })
}

/// Bits of `w` that stay high when the pull of the low bits around them,
/// weighted by distance, is under `limit` (0..1).
fn pull_down(w: u16, limit: f64) -> u16 {
    let mut out = 0;
    for bit in 0..12i32 {
        if w & (1 << bit) == 0 {
            continue;
        }
        let (mut low, mut all) = (0.0, 0.0);
        for other in (0..12i32).filter(|o| *o != bit) {
            let weight = 0.5f64.powi((bit - other).abs());
            all += weight;
            if w & (1 << other) == 0 {
                low += weight;
            }
        }
        if low / all < limit {
            out |= 1 << bit;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A running voice with waveform bits `ctrl`.
    fn wave(ctrl: u8) -> Wave {
        let mut w = Wave::new();
        w.freq = 0x4000;
        w.pw = 0x100;
        w.set_ctrl(ctrl);
        w
    }

    fn run(w: &mut Wave, n: usize) -> Vec<u16> {
        (0..n)
            .map(|_| {
                w.clock();
                w.select(false);
                w.out
            })
            .collect()
    }

    #[test]
    fn combined_waveforms_are_thinner_than_the_plain_and() {
        for ctrl in [0x30, 0x50, 0x60, 0x70] {
            let out = run(&mut wave(ctrl), 1024);
            let and = |a: u32| {
                let tri = if a & ACC_MSB != 0 { !a } else { a } >> 11 & 0xFFE;
                let saw = a >> 12;
                let pulse = if saw >= 0x100 { 0xFFF } else { 0 };
                (if ctrl & 0x10 != 0 { tri } else { 0xFFF })
                    & (if ctrl & 0x20 != 0 { saw } else { 0xFFF })
                    & (if ctrl & 0x40 != 0 { pulse } else { 0xFFF })
            };
            let mut thinner = 0;
            for (i, o) in out.iter().enumerate() {
                let full = and(((i as u32 + 1) * 0x4000) & 0xFF_FFFF) as u16;
                assert_eq!(o & !full, 0, "only bits of the AND");
                thinner += usize::from(*o != full);
            }
            assert!(thinner > 100, "{ctrl:#x}: {thinner}");
            assert!(out.iter().any(|o| *o > 0x700), "{ctrl:#x} is audible");
        }
    }

    #[test]
    fn noise_with_another_waveform_dies_and_the_test_bit_revives_it() {
        let mut w = wave(0x80);
        let busy = |o: &[u16]| o.windows(2).filter(|p| p[0] != p[1]).count();
        assert!(busy(&run(&mut w, 20_000)) > 200);
        w.set_ctrl(0xA0);
        run(&mut w, 200_000);
        w.set_ctrl(0x80);
        assert_eq!(busy(&run(&mut w, 20_000)), 0, "register is empty");
        w.set_ctrl(0x88);
        w.set_ctrl(0x80);
        assert!(busy(&run(&mut w, 20_000)) > 20, "one bit restarts it");
    }

    #[test]
    fn no_waveform_keeps_the_last_level_for_a_while() {
        let mut w = wave(0x20);
        run(&mut w, 700);
        let last = w.out;
        assert!(last > 0x800);
        w.set_ctrl(0);
        assert_eq!(run(&mut w, 1000).last(), Some(&last));
        run(&mut w, FLOAT_CYCLES as usize);
        assert_eq!(w.out, 0);
    }

    #[test]
    fn test_bit_holds_the_pulse_high() {
        let mut w = wave(0x48);
        assert!(run(&mut w, 100).iter().all(|o| *o == 0xFFF));
    }
}
