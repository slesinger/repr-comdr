//! The datasette (issue #139): a tape as a row of pulses and the recorder
//! that plays it into the cassette port. The C64 sees what it sees on the
//! real one: the sense line goes low while PLAY is down, the program switches
//! the motor on, and each pulse makes a falling edge on CIA 1's /FLAG pin.
//! Decoding is up to the KERNAL, so turbo loaders on `.tap` images work as
//! far as the CIA timers do. It only reads; SAVE to tape is not there.
//!
//! Formats: the `.tap` file after <https://ist.uwaterloo.ca/~schepers/formats/TAP.TXT>,
//! the KERNAL's way to write a program after
//! <https://www.c64-wiki.com/wiki/Datassette_Encoding>.

use std::sync::Arc;

/// Times between falling edges as the KERNAL writes them, in CPU cycles.
const SHORT: u32 = 0x30 * 8;
const MEDIUM: u32 = 0x42 * 8;
const LONG: u32 = 0x56 * 8;
/// Leaders in short pulses: 10 s before a header, 2 s before the program.
const LEADER_HEADER: usize = 0x6A00;
const LEADER_DATA: usize = 0x1A00;
const GAP: usize = 60;
/// Blank tape between two recordings, as one long time without an edge.
const SILENCE: u32 = 400_000;
/// Overflow in a version 0 `.tap`: the pulse is longer than 255 * 8 cycles.
const OVERFLOW: u32 = 256 * 8;

/// What is recorded on a cassette.
#[derive(Debug, Clone)]
pub struct Tape {
    pub name: String,
    pulses: Arc<[u32]>,
    cycles: u64,
}

impl Tape {
    fn new(name: &str, pulses: Vec<u32>) -> Tape {
        Tape {
            name: name.into(),
            cycles: pulses.iter().map(|p| u64::from(*p)).sum(),
            pulses: pulses.into(),
        }
    }

    /// A `.tap` image, version 0 or 1.
    pub fn from_file(name: &str, data: &[u8]) -> Result<Tape, String> {
        if data.len() < 0x14 || &data[..12] != b"C64-TAPE-RAW" {
            return Err("This is not a .tap tape image.".into());
        }
        let version = data[0x0C];
        if version > 1 {
            return Err(format!(
                "A .tap file of version {version} is not supported."
            ));
        }
        let mut pulses = Vec::with_capacity(data.len());
        let mut rest = data[0x14..].iter().map(|b| u32::from(*b));
        while let Some(b) = rest.next() {
            pulses.push(match (b, version) {
                (0, 0) => OVERFLOW,
                (0, _) => {
                    let (Some(l), Some(m), Some(h)) = (rest.next(), rest.next(), rest.next())
                    else {
                        break;
                    };
                    (l | (m << 8) | (h << 16)).max(1)
                }
                (b, _) => b * 8,
            });
        }
        if pulses.is_empty() {
            return Err("The tape image is empty.".into());
        }
        Ok(Tape::new(name, pulses))
    }

    /// Program files (load address first), recorded like SAVE does.
    pub fn record(name: &str, programs: &[(&str, Vec<u8>)]) -> Tape {
        let mut out = Vec::new();
        for (file, prg) in programs {
            let start = u16::from_le_bytes([prg[0], prg[1]]);
            let end = start + (prg.len() - 2) as u16;
            let mut header = [b' '; 192];
            header[0] = 1; // a BASIC program
            header[1..3].copy_from_slice(&start.to_le_bytes());
            header[3..5].copy_from_slice(&end.to_le_bytes());
            for (to, c) in header[5..21].iter_mut().zip(file.bytes()) {
                *to = c;
            }
            block(&mut out, LEADER_HEADER, &header);
            out.push(SILENCE);
            block(&mut out, LEADER_DATA, &prg[2..]);
            out.push(SILENCE);
        }
        Tape::new(name, out)
    }

    /// Playing time.
    pub fn seconds(&self) -> f64 {
        self.cycles as f64 / f64::from(crate::sid::PAL_CLOCK_HZ as f32)
    }
}

/// Two copies of the data, each with a countdown and a checksum.
fn block(out: &mut Vec<u32>, leader: usize, data: &[u8]) {
    out.extend(std::iter::repeat_n(SHORT, leader));
    for first in [0x89u8, 0x09] {
        for n in 0..9 {
            byte(out, first - n);
        }
        for b in data {
            byte(out, *b);
        }
        byte(out, data.iter().fold(0, |a, b| a ^ b));
        out.push(LONG);
        out.extend(std::iter::repeat_n(SHORT, GAP));
    }
}

/// Marker, eight bits from the lowest, odd parity.
fn byte(out: &mut Vec<u32>, b: u8) {
    out.extend([LONG, MEDIUM]);
    let parity = b.count_ones() % 2 == 0;
    for one in (0..8).map(|i| b & (1 << i) != 0).chain([parity]) {
        out.extend(if one {
            [MEDIUM, SHORT]
        } else {
            [SHORT, MEDIUM]
        });
    }
}

/// The recorder on the cassette port.
#[derive(Debug, Clone)]
pub struct Datasette {
    tape: Tape,
    /// The pulse under the head and how much of it has passed.
    at: usize,
    into: u32,
    /// Cycles of tape before the head.
    wound: u64,
    play: bool,
    turning: bool,
}

impl Datasette {
    pub fn new(tape: Tape) -> Self {
        Datasette {
            tape,
            at: 0,
            into: 0,
            wound: 0,
            play: false,
            turning: false,
        }
    }

    pub fn tape(&self) -> &Tape {
        &self.tape
    }

    /// Another cassette; the keys pop up to open the door.
    pub fn insert(&mut self, tape: Tape) {
        *self = Datasette::new(tape);
    }

    /// PLAY, or STOP.
    pub fn set_play(&mut self, down: bool) {
        self.play = down;
        self.turning &= down;
    }

    /// Back to the start of the tape (takes no time here).
    pub fn rewind(&mut self) {
        *self = Datasette::new(self.tape.clone());
    }

    /// PLAY is down: the switch pulls the sense line low.
    pub fn play(&self) -> bool {
        self.play
    }

    /// The tape moves right now.
    pub fn turning(&self) -> bool {
        self.turning
    }

    /// How much of the tape has passed, 0 to 1.
    pub fn position(&self) -> f32 {
        ((self.wound + u64::from(self.into)) as f64 / self.tape.cycles as f64) as f32
    }

    /// The level of the read line: low in the first half of a pulse.
    pub fn read_line(&self) -> bool {
        self.turning
            .then(|| self.tape.pulses.get(self.at))
            .flatten()
            .is_none_or(|p| self.into * 2 >= *p)
    }

    /// Let `cycles` pass with the motor supplied or not. True: a falling edge
    /// on the read line.
    pub fn step(&mut self, cycles: u64, motor: bool) -> bool {
        self.turning = self.play && motor && self.at < self.tape.pulses.len();
        if !self.turning {
            return false;
        }
        let mut edge = false;
        let mut left = cycles;
        while let Some(&p) = self.tape.pulses.get(self.at) {
            let rest = u64::from(p - self.into);
            if left < rest {
                self.into += left as u32;
                break;
            }
            left -= rest;
            self.into = 0;
            self.wound += u64::from(p);
            self.at += 1;
            edge = true;
        }
        edge
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Read the pulses back the way the KERNAL does, by their lengths.
    fn decode(pulses: &[u32]) -> Vec<Vec<u8>> {
        let mut blocks = Vec::new();
        let mut now: Vec<u8> = Vec::new();
        let mut i = 0;
        while i + 1 < pulses.len() {
            if (pulses[i], pulses[i + 1]) != (LONG, MEDIUM) {
                if !now.is_empty() {
                    blocks.push(std::mem::take(&mut now));
                }
                i += 1;
                continue;
            }
            let bits: Vec<bool> = pulses[i + 2..i + 20]
                .chunks(2)
                .map(|p| p == [MEDIUM, SHORT])
                .collect();
            assert_eq!(bits.iter().filter(|b| **b).count() % 2, 1, "odd parity");
            now.push((0..8).fold(0, |a, n| a | (u8::from(bits[n]) << n)));
            i += 20;
        }
        blocks
    }

    #[test]
    fn a_recorded_program_reads_back() {
        let t = Tape::record("T", &[("HI", vec![0x01, 0x08, 1, 2, 3])]);
        let b = decode(&t.pulses);
        assert_eq!(b.len(), 4, "header and program, twice each");
        assert_eq!(
            b[0][..9],
            [0x89, 0x88, 0x87, 0x86, 0x85, 0x84, 0x83, 0x82, 0x81]
        );
        assert_eq!(b[1][..2], [0x09, 0x08]);
        assert_eq!(b[0][9..], b[1][9..]);
        assert_eq!(b[0][9..17], [1, 0x01, 0x08, 0x04, 0x08, b'H', b'I', b' ']);
        assert_eq!(b[0].len(), 9 + 192 + 1);
        assert_eq!(b[2][9..], [1, 2, 3, 0], "the checksum is 1 ^ 2 ^ 3");
        assert!((15.0..20.0).contains(&t.seconds()), "{}", t.seconds());
    }

    #[test]
    fn tap_files_of_both_versions() {
        let tap = |version: u8, data: &[u8]| {
            let mut f = b"C64-TAPE-RAW".to_vec();
            f.extend([version, 0, 0, 0]);
            f.extend((data.len() as u32).to_le_bytes());
            f.extend(data);
            Tape::from_file("X", &f)
        };
        assert_eq!(*tap(0, &[0x30, 0, 0x42]).unwrap().pulses, [384, 2048, 528]);
        assert_eq!(
            *tap(1, &[0x30, 0, 1, 2, 3]).unwrap().pulses,
            [384, 0x030201]
        );
        assert_eq!(*tap(1, &[0x30, 0, 1]).unwrap().pulses, [384], "cut short");
        assert!(tap(2, &[0x30]).is_err());
        assert!(tap(0, &[]).is_err());
        assert!(Tape::from_file("X", b"something else entirely").is_err());
    }

    #[test]
    fn the_tape_moves_with_play_and_motor_only() {
        let mut d = Datasette::new(Tape::new("X", vec![100, 200]));
        assert!(!d.step(500, true) && !d.turning());
        d.set_play(true);
        assert!(!d.step(500, false) && d.position() == 0.0);
        assert!(!d.step(40, true) && !d.read_line());
        assert!(!d.step(20, true) && d.read_line());
        assert!(d.step(50, true) && !d.read_line(), "the next falling edge");
        assert!((d.position() - 110.0 / 300.0).abs() < 1e-3);
        assert!(d.step(500, true));
        assert!(!d.step(1, true) && !d.turning(), "the end of the tape");
        assert_eq!(d.position(), 1.0);
        d.rewind();
        assert!(!d.play() && d.position() == 0.0);
    }
}
