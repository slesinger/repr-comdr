//! Sound synthesis for the SID 8580, written from scratch for repr-comdr
//! from the published register description, the data sheet and descriptions
//! of measured chips (MIT, no code or tables from reSID or other emulators).
//!
//! The chip is clocked cycle by cycle at phi2:
//!
//! - [`wave`]: 24-bit accumulator, four waveforms, combined waveforms, the
//!   23-bit noise register, test bit, ring modulation, hard sync.
//! - [`envelope`]: the rate, exponential and envelope counters, with the
//!   delay known as the ADSR bug.
//! - [`filter`]: a two-integrator state-variable filter set by the two
//!   external capacitors (C70/C71 on 250469): a cutoff proportional to 1/C,
//!   so a wrong, open, shorted or leaky capacitor changes the sound like on
//!   the real board.
//! - [`output`]: the audio path of the board and the resampling.
//!
//! Approximated: combined waveforms (a model of bits pulling each other low,
//! not sampled from a chip), the resonance curve, leakage times. Not
//! modelled: filter distortion and EXT IN. The 6581, which the player can
//! fit instead ([`Model`]), is only a rough estimate.

mod envelope;
mod filter;
pub mod output;
mod wave;

use envelope::Envelope;
use filter::Filter;
use wave::Wave;

/// PAL system clock (phi2), Hz.
pub const PAL_CLOCK_HZ: f64 = 985_248.0;

/// Filter capacitor the chip is designed for: 22 nF on the 8580 (the 6581
/// uses 470 pF; schematic 250469 Rev B note and the 8580 data sheet).
pub const NOMINAL_FILTER_PF: u32 = 22_000;

/// DC level at the input of the volume control, in units of one voice at
/// full level. It makes samples played through `$D418` audible: loud on the
/// 6581, faint on the 8580, where the offset is nearly gone (estimate).
const VOLUME_DC: f32 = 0.1;
const VOLUME_DC_6581: f32 = 1.0;

/// Cycles the chip's internal data bus remembers the last byte (estimate,
/// roughly half a second on the 8580).
const BUS_HOLD_CYCLES: u32 = 500_000;

/// One of the two filter capacitors as the SID sees it on its pins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterCap {
    /// `pf` picofarads; `leak_ohms` a DC leakage across it (a cracked or
    /// contaminated ceramic). An open or missing capacitor is a few pF of
    /// stray capacitance.
    Present { pf: u32, leak_ohms: Option<u32> },
    /// Shorted: the integrator cannot hold a voltage.
    Shorted,
}

impl FilterCap {
    pub const NOMINAL: FilterCap = FilterCap::Present {
        pf: NOMINAL_FILTER_PF,
        leak_ohms: None,
    };
    /// What is left with the capacitor gone: pads and traces only.
    pub const STRAY: FilterCap = FilterCap::Present {
        pf: 5,
        leak_ohms: None,
    };
}

/// Which SID it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Model {
    #[default]
    Mos8580,
    /// The old one: a darker, curved filter and a strong DC offset, which
    /// makes `$D418` samples loud. Rough estimates, no measured chip.
    Mos6581,
    /// Simple replacements that never drive the data bus.
    WriteOnly,
}

/// SID sound generator. Feed it register writes, clock it, read the level.
#[derive(Clone, Debug)]
pub struct Sid {
    regs: [u8; 32],
    waves: [Wave; 3],
    envelopes: [Envelope; 3],
    filter: Filter,
    /// Level of the output pin in the last cycle, about -1..1.
    level: f32,
    /// Last byte on the chip's internal data bus and how long it stays.
    bus: u8,
    bus_hold: u32,
    model: Model,
}

impl Default for Sid {
    fn default() -> Self {
        Self::new()
    }
}

impl Sid {
    pub fn new() -> Self {
        Sid {
            regs: [0; 32],
            waves: std::array::from_fn(|_| Wave::new()),
            envelopes: std::array::from_fn(|_| Envelope::new()),
            filter: Filter::new(),
            level: 0.0,
            bus: 0,
            bus_hold: 0,
            model: Model::default(),
        }
    }

    /// The capacitors on CAP1A/CAP1B and CAP2A/CAP2B.
    pub fn set_filter_caps(&mut self, caps: [FilterCap; 2]) {
        self.filter.set_caps(caps);
    }

    pub fn set_model(&mut self, model: Model) {
        self.model = model;
        self.filter.set_old_curve(model == Model::Mos6581);
    }

    /// A CPU write to SID register `reg` (0-31).
    pub fn write(&mut self, reg: u8, val: u8) {
        let reg = (reg & 0x1F) as usize;
        self.regs[reg] = val;
        self.remember(val);
        if reg < 21 {
            let (v, base) = (reg / 7, reg / 7 * 7);
            let word = |lo: usize| u32::from(self.regs[lo]) | u32::from(self.regs[lo + 1]) << 8;
            match reg - base {
                0 | 1 => self.waves[v].freq = word(base),
                2 | 3 => self.waves[v].pw = word(base + 2) & 0xFFF,
                4 => {
                    self.waves[v].set_ctrl(val);
                    self.envelopes[v].set_gate(val & 1 != 0);
                }
                5 => self.envelopes[v].set_attack_decay(val),
                _ => self.envelopes[v].set_sustain_release(val),
            }
            return;
        }
        match reg {
            0x15 | 0x16 => self
                .filter
                .set_cutoff(u32::from(self.regs[0x15] & 0x07) | u32::from(self.regs[0x16]) << 3),
            0x17 => self.filter.set_resonance(val >> 4),
            _ => {}
        }
    }

    /// A CPU read of SID register `reg` (0-31). Only the last four registers
    /// drive the bus. The others are write-only: they return what the chip's
    /// internal bus still remembers, the last byte written or read, then 0.
    pub fn read(&mut self, reg: u8) -> u8 {
        if self.model == Model::WriteOnly {
            return 0;
        }
        let val = match reg & 0x1F {
            // POTX/POTY: no paddles on the control ports, the pots read as
            // infinite resistance.
            0x19 | 0x1A => 0xFF,
            0x1B => self.osc3(),
            0x1C => self.envelope(2),
            _ if self.bus_hold > 0 => return self.bus,
            _ => return 0,
        };
        self.remember(val);
        val
    }

    fn remember(&mut self, val: u8) {
        self.bus = val;
        self.bus_hold = BUS_HOLD_CYCLES;
    }

    /// Advance by one phi2 cycle and return the level of the output pin,
    /// about -1..1 (three voices at full level; resonance can exceed it).
    pub fn clock(&mut self) -> f32 {
        self.bus_hold = self.bus_hold.saturating_sub(1);
        // Oscillators first, all three, so sync and ring modulation see
        // their source voice at the same moment. Voice i is synced and ring
        // modulated by voice i-1 (voice 1 by voice 3).
        for w in &mut self.waves {
            w.clock();
        }
        for i in 0..3 {
            if self.waves[i].synced() && self.waves[(i + 2) % 3].msb_rose {
                self.waves[i].acc = 0;
            }
        }
        let msb = [0, 1, 2].map(|i: usize| self.waves[i].msb());
        let mode_vol = self.regs[0x18];
        let route = self.regs[0x17];
        let (mut direct, mut filtered) = (0.0, 0.0);
        for i in 0..3 {
            self.waves[i].select(msb[(i + 2) % 3]);
            self.envelopes[i].clock();
            let out = (f32::from(self.waves[i].out) - 2048.0) / 2048.0
                * (f32::from(self.envelopes[i].level) / 255.0);
            if route & (1 << i) != 0 {
                filtered += out;
            } else if !(i == 2 && mode_vol & 0x80 != 0) {
                // 3OFF only disconnects voice 3 from the unfiltered path.
                direct += out;
            }
        }
        let dc = if self.model == Model::Mos6581 {
            VOLUME_DC_6581
        } else {
            VOLUME_DC
        };
        let mix = direct + self.filter.clock(filtered, mode_vol) + dc;
        self.level = mix / 3.0 * f32::from(mode_vol & 0x0F) / 15.0;
        self.level
    }

    /// Advance by `cycles` and put the level of each into `out`.
    pub fn run(&mut self, cycles: u32, out: &mut output::Output) {
        let mut left = cycles;
        if left > 2 && self.at_rest() {
            // A silent chip, most of the time in this game: its level is
            // steady and the counters can jump ahead.
            for i in 0..3 {
                self.waves[i].skip(left - 1);
                self.envelopes[i].skip(left - 1);
            }
            self.filter.settle();
            self.bus_hold = self.bus_hold.saturating_sub(left - 1);
            let level = self.clock();
            out.push_many(level, left);
            left = 0;
        }
        for _ in 0..left {
            out.push(self.clock());
        }
    }

    /// No voice sounds and none will before the next register write.
    fn at_rest(&self) -> bool {
        self.envelopes.iter().all(Envelope::at_rest)
            && self.filter.at_rest()
            && self.waves.iter().all(|w| w.can_skip() && !w.synced())
    }

    /// Envelope level of voice `i` (0-255), as register $1C reads for voice 3.
    pub fn envelope(&self, i: usize) -> u8 {
        self.envelopes[i].level
    }

    /// Register $1B (OSC3): the upper 8 bits of voice 3's waveform, before
    /// the envelope.
    pub fn osc3(&self) -> u8 {
        (self.waves[2].out >> 4) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(sid: &mut Sid, wave: u8) {
        sid.write(0x18, 0x0F);
        sid.write(0x00, 0x00);
        sid.write(0x01, 0x1D); // ~440 Hz at the PAL clock
        sid.write(0x02, 0x00);
        sid.write(0x03, 0x08);
        sid.write(0x05, 0x00); // attack 2 ms, decay 6 ms
        sid.write(0x06, 0xF0); // sustain full
        sid.write(0x04, wave | 1);
    }

    /// `n` samples, one every 22 cycles, without the DC level of the pin.
    fn render(sid: &mut Sid, n: usize) -> Vec<f32> {
        let dc = VOLUME_DC / 3.0 * f32::from(sid.regs[0x18] & 0x0F) / 15.0;
        (0..n)
            .map(|_| (0..22).fold(0.0, |_, _| sid.clock()) - dc)
            .collect()
    }

    #[test]
    fn silent_without_gate_or_volume() {
        let mut s = Sid::new();
        assert!(render(&mut s, 1000).iter().all(|x| *x == 0.0));
        tone(&mut s, 0x20);
        s.write(0x18, 0);
        assert!(render(&mut s, 1000).iter().all(|x| *x == 0.0));
    }

    #[test]
    fn sawtooth_has_the_programmed_pitch() {
        let mut s = Sid::new();
        tone(&mut s, 0x20);
        let out = render(&mut s, 44_000); // ~1 s at 22 cycles per sample
        let wraps = out.windows(2).filter(|w| w[1] < w[0] - 0.1).count();
        // freq 0x1D00 = 7424 -> 7424 * 985248 / 2^24 = 436 Hz.
        assert!((420..=450).contains(&wraps), "{wraps} periods");
        let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(peak > 0.25 && peak <= 0.34, "peak {peak}");
    }

    #[test]
    fn envelope_attacks_sustains_and_releases() {
        let mut s = Sid::new();
        tone(&mut s, 0x10);
        s.write(0x06, 0x80); // sustain 8 -> 136
        render(&mut s, 2000);
        assert_eq!(s.envelope(0), 136);
        s.write(0x04, 0x10); // gate off, release 6 ms
        render(&mut s, 1000);
        assert_eq!(s.envelope(0), 0);
    }

    #[test]
    fn noise_and_pulse_produce_sound() {
        for wave in [0x40, 0x80, 0x10] {
            let mut s = Sid::new();
            tone(&mut s, wave);
            let out = render(&mut s, 4000);
            let distinct = out
                .iter()
                .map(|x| (x * 1000.0) as i32)
                .collect::<std::collections::BTreeSet<_>>();
            assert!(distinct.len() >= 2, "wave {wave:#x}");
        }
    }

    #[test]
    fn test_bit_stops_the_oscillator() {
        let mut s = Sid::new();
        tone(&mut s, 0x20 | 0x08);
        let out = render(&mut s, 1000);
        assert!(out.windows(2).skip(500).all(|w| w[0] == w[1]));
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Voice 1 sawtooth at ~3.5 kHz through the low pass at FC = `fc_hi`.
    fn filtered_tone(caps: [FilterCap; 2], fc_hi: u8) -> f32 {
        let mut s = Sid::new();
        s.set_filter_caps(caps);
        tone(&mut s, 0x20);
        s.write(0x01, 0xE8); // ~3.5 kHz
        s.write(0x16, fc_hi);
        s.write(0x17, 0x01); // voice 1 through the filter, no resonance
        s.write(0x18, 0x1F); // low pass, volume 15
        let out = render(&mut s, 8000);
        rms(&out[2000..])
    }

    #[test]
    fn low_pass_follows_the_cutoff() {
        let open = filtered_tone([FilterCap::NOMINAL; 2], 0xFF);
        let closed = filtered_tone([FilterCap::NOMINAL; 2], 0x08);
        assert!(closed < open * 0.2, "closed {closed} open {open}");
    }

    #[test]
    fn broken_filter_caps_change_the_sound() {
        let good = filtered_tone([FilterCap::NOMINAL; 2], 0x08);
        // Open C70/C71: a few pF of stray capacitance, the filter no longer
        // closes, the tone comes through.
        let open = filtered_tone([FilterCap::STRAY; 2], 0x08);
        assert!(open > good * 4.0, "open {open} good {good}");
        // Shorted: the integrators hold nothing, the low pass is silent.
        let short = filtered_tone([FilterCap::Shorted, FilterCap::NOMINAL], 0xFF);
        assert!(short < 0.01, "short {short}");
        // A heavy leak acts like a short.
        let leaky = FilterCap::Present {
            pf: NOMINAL_FILTER_PF,
            leak_ohms: Some(50),
        };
        assert!(filtered_tone([leaky, FilterCap::NOMINAL], 0xFF) < 0.05);
    }

    #[test]
    fn unfiltered_voices_ignore_the_caps() {
        let mut a = Sid::new();
        let mut b = Sid::new();
        b.set_filter_caps([FilterCap::Shorted; 2]);
        for s in [&mut a, &mut b] {
            tone(s, 0x20);
        }
        assert_eq!(render(&mut a, 3000), render(&mut b, 3000));
    }

    #[test]
    fn hard_sync_and_ring_modulation_change_the_wave() {
        let plain = {
            let mut s = Sid::new();
            tone(&mut s, 0x10);
            render(&mut s, 3000)
        };
        for bit in [0x02, 0x04] {
            let mut s = Sid::new();
            tone(&mut s, 0x10 | bit);
            s.write(0x0E, 0x00);
            s.write(0x0F, 0x07); // voice 3 at ~110 Hz as the source
            let out = render(&mut s, 3000);
            assert_ne!(out, plain, "bit {bit:#x}");
        }
    }

    #[test]
    fn a_silent_chip_skips_to_the_same_state() {
        let mut a = Sid::new();
        for (reg, val) in [(0x01, 0x31), (0x04, 0x80), (0x0F, 0x77), (0x12, 0x20)] {
            a.write(reg, val);
        }
        a.write(0x18, 0x0F);
        let mut b = a.clone();
        let mut out = output::Output::new(44_100.0);
        assert!(a.at_rest());
        for n in [3, 22, 1000, 50_000] {
            a.run(n, &mut out);
            for _ in 0..n {
                b.clock();
            }
            assert_eq!(format!("{a:?}"), format!("{b:?}"), "{n} cycles");
        }
    }

    #[test]
    fn sync_resets_on_the_rising_msb_of_the_source() {
        let mut s = Sid::new();
        tone(&mut s, 0x22);
        s.write(0x0F, 0x40); // voice 3 fast enough to reach its MSB soon
        while !s.waves[2].msb_rose {
            s.clock();
        }
        assert_eq!(s.waves[0].acc, 0);
        assert!(s.waves[2].acc < 0x81_0000, "half way, not at the wrap");
    }

    #[test]
    fn write_only_registers_return_the_last_byte_for_a_while() {
        let mut s = Sid::new();
        assert_eq!(s.read(0x00), 0);
        s.write(0x18, 0x1F);
        assert_eq!(s.read(0x04), 0x1F);
        assert_eq!(s.read(0x19), 0xFF);
        assert_eq!(s.read(0x18), 0xFF, "a read leaves its byte too");
        for _ in 0..BUS_HOLD_CYCLES {
            s.clock();
        }
        assert_eq!(s.read(0x18), 0);
    }

    #[test]
    fn volume_register_samples_are_faint() {
        let mut s = Sid::new();
        s.write(0x18, 0x0F);
        let high = s.clock();
        s.write(0x18, 0x00);
        let step = high - s.clock();
        assert!(step > 0.01 && step < 0.1, "{step}");
    }
}
