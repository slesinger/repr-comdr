//! ADSR envelope generator, counter for counter.
//!
//! A 15-bit rate counter runs at phi2; when it equals the period of the
//! current rate it restarts and the 8-bit envelope counter takes a step.
//! In decay and release a second divider stretches the steps as the level
//! falls, which bends the straight line into an exponential-like curve.
//!
//! The comparison is for equality only. A program that switches to a
//! shorter period than the rate counter has already reached waits until the
//! 15-bit counter wraps: up to 33 ms with no envelope movement, the "ADSR
//! bug" every C64 music routine works around with a hard restart.

/// Attack time for the full sweep in ms, per register value (data sheet,
/// at a 1 MHz clock).
const ATTACK_MS: [u32; 16] = [
    2, 8, 16, 24, 38, 56, 68, 80, 100, 250, 500, 800, 1000, 3000, 5000, 8000,
];

/// Rate counter period of ADSR value `rate`, phi2 cycles: the data sheet
/// time spread over 256 steps, plus the cycle that restarts the counter.
/// The slowest comes out as $7A13, the value measured on real chips.
const fn period(rate: usize) -> u16 {
    let cycles = ATTACK_MS[rate] * 1000;
    // Rounded (a half goes down), except that 250 ms (976.6) is 976.
    let steps = if rate == 9 {
        cycles / 256
    } else {
        (cycles + 127) / 256
    };
    steps as u16 + 1
}

const PERIODS: [u16; 16] = {
    let mut p = [0; 16];
    let mut i = 0;
    while i < 16 {
        p[i] = period(i);
        i += 1;
    }
    p
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Attack,
    DecaySustain,
    Release,
}

#[derive(Clone, Debug)]
pub(super) struct Envelope {
    pub level: u8,
    stage: Stage,
    gate: bool,
    attack: u8,
    decay: u8,
    sustain: u8,
    release: u8,
    /// 15-bit rate counter and the period it is compared with.
    rate: u16,
    period: u16,
    /// Decay/release steps still swallowed by the exponential divider.
    divider: u8,
    divide_by: u8,
    /// Reached zero: the counter stays there until the next attack.
    hold_zero: bool,
}

impl Envelope {
    pub fn new() -> Self {
        Envelope {
            level: 0,
            stage: Stage::Release,
            gate: false,
            attack: 0,
            decay: 0,
            sustain: 0,
            release: 0,
            rate: 0,
            period: PERIODS[0],
            divider: 0,
            divide_by: 1,
            hold_zero: true,
        }
    }

    pub fn set_gate(&mut self, gate: bool) {
        if gate && !self.gate {
            self.stage = Stage::Attack;
            self.hold_zero = false;
        } else if !gate && self.gate {
            self.stage = Stage::Release;
        }
        self.gate = gate;
        self.select_period();
    }

    pub fn set_attack_decay(&mut self, val: u8) {
        self.attack = val >> 4;
        self.decay = val & 0x0F;
        self.select_period();
    }

    pub fn set_sustain_release(&mut self, val: u8) {
        self.sustain = (val >> 4) * 0x11;
        self.release = val & 0x0F;
        self.select_period();
    }

    fn select_period(&mut self) {
        let rate = match self.stage {
            Stage::Attack => self.attack,
            Stage::DecaySustain => self.decay,
            Stage::Release => self.release,
        };
        self.period = PERIODS[rate as usize];
    }

    /// Silent and going to stay so until the next gate.
    pub fn at_rest(&self) -> bool {
        self.hold_zero && self.level == 0 && self.stage != Stage::Attack
    }

    /// `cycles` clocks of an envelope [`at_rest`](Self::at_rest): only the
    /// rate counter moves.
    pub fn skip(&mut self, cycles: u32) {
        let mut left = cycles;
        while left > 0 {
            // Clocks until the counter restarts at zero.
            let to_restart = if self.rate < self.period {
                u32::from(self.period - self.rate)
            } else {
                0x8000 - u32::from(self.rate)
            };
            if left < to_restart {
                self.rate += left as u16;
                return;
            }
            left -= to_restart;
            self.rate = 0;
            // Whole periods change nothing.
            left %= u32::from(self.period);
        }
    }

    #[inline]
    pub fn clock(&mut self) {
        self.rate = (self.rate + 1) & 0x7FFF;
        if self.rate == self.period {
            self.rate = 0;
            self.step();
        }
    }

    fn step(&mut self) {
        if self.stage != Stage::Attack {
            self.divider += 1;
            if self.divider < self.divide_by {
                return;
            }
        }
        self.divider = 0;
        if self.hold_zero {
            return;
        }
        match self.stage {
            Stage::Attack => {
                self.level = self.level.wrapping_add(1);
                if self.level == 0xFF {
                    self.stage = Stage::DecaySustain;
                    self.select_period();
                }
            }
            // Equality again: a sustain level raised above the envelope is
            // never met on the way down, the note dies away.
            Stage::DecaySustain if self.level == self.sustain => {}
            // A gate on and off again before the first attack step leaves
            // zero without the hold: the counter wraps to full level.
            Stage::DecaySustain | Stage::Release => self.level = self.level.wrapping_sub(1),
        }
        // The divider changes when the level passes these values.
        self.divide_by = match self.level {
            0xFF => 1,
            93 => 2,
            54 => 4,
            26 => 8,
            14 => 16,
            6 => 30,
            0 => {
                self.hold_zero = true;
                1
            }
            _ => self.divide_by,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cycles_until(e: &mut Envelope, level: u8) -> u32 {
        for n in 0..40_000_000 {
            if e.level == level {
                return n;
            }
            e.clock();
        }
        panic!("never reached {level}");
    }

    #[test]
    fn periods_match_the_known_counter_values() {
        assert_eq!(
            PERIODS,
            [
                9, 32, 63, 95, 149, 220, 267, 313, 392, 977, 1954, 3126, 3907, 11720, 19532, 0x7A13
            ]
        );
    }

    #[test]
    fn attack_is_linear_and_decay_is_bent() {
        let mut e = Envelope::new();
        e.set_attack_decay(0x22);
        e.set_gate(true);
        // 255 steps of 63 cycles: the data sheet's 16 ms.
        assert_eq!(cycles_until(&mut e, 0xFF), 255 * 63);
        let first = cycles_until(&mut e, 0x80);
        let second = cycles_until(&mut e, 0x01);
        assert!(second > first * 4, "{first} then {second}");
        // Decay takes about three times the attack time (48 ms).
        let ms = f64::from(first + second) / 985.0;
        assert!((45.0..60.0).contains(&ms), "{ms} ms");
    }

    #[test]
    fn a_shorter_period_can_wait_for_the_counter_to_wrap() {
        let mut e = Envelope::new();
        e.set_sustain_release(0x0F);
        for _ in 0..1000 {
            e.clock();
        }
        // Attack 0 has a period of 9, the counter is past it.
        e.set_gate(true);
        let late = cycles_until(&mut e, 1);
        assert_eq!(late, 0x8000 - 1000 + 9);
    }

    #[test]
    fn sustain_holds_and_a_raised_sustain_does_not_catch() {
        let mut e = Envelope::new();
        e.set_sustain_release(0x80);
        e.set_gate(true);
        cycles_until(&mut e, 0xFF);
        for _ in 0..100_000 {
            e.clock();
        }
        assert_eq!(e.level, 0x88);
        e.set_sustain_release(0xA0);
        cycles_until(&mut e, 0);
        assert!(e.at_rest());
    }

    #[test]
    fn a_too_short_gate_wraps_the_counter() {
        let mut e = Envelope::new();
        e.set_gate(true);
        e.set_gate(false);
        assert_eq!(cycles_until(&mut e, 0xFF), 9);
    }

    #[test]
    fn skipping_equals_clocking() {
        for start in [0u16, 5, 9, 700, 0x7FFF] {
            for n in [1u32, 8, 9, 10, 500, 32_768, 40_001] {
                let mut a = Envelope::new();
                a.rate = start;
                let mut b = a.clone();
                a.skip(n);
                for _ in 0..n {
                    b.clock();
                }
                assert_eq!((a.rate, a.level), (b.rate, b.level), "{start} {n}");
            }
        }
    }
}
