//! The disk that comes with the 1541-II (issue #106) and the cassette with
//! the datasette (#139): our own diagnostic programs and a small demo with music, assembled from `rom/disk/*.s`.

use crate::d64::{Disk, FileType};
use crate::firmware::assemble_builtin;
use crate::tape::Tape;

/// File name on the disk and source.
const PROGRAMS: [(&str, &str); 5] = [
    ("DEMO", include_str!("../rom/disk/demo.s")),
    ("SID CHECK", include_str!("../rom/disk/sidcheck.s")),
    ("KEY CHECK", include_str!("../rom/disk/keycheck.s")),
    ("RAM CHECK", include_str!("../rom/disk/ramcheck.s")),
    ("COLOURS", include_str!("../rom/disk/colours.s")),
];

/// A program file: load address, then the code.
fn program(name: &str, src: &str) -> Vec<u8> {
    let image = assemble_builtin(name, src);
    let mut prg = image.origin.to_le_bytes().to_vec();
    prg.extend(&image.bytes);
    prg
}

/// The disk in the drive by default.
pub fn disk() -> Disk {
    let mut disk = Disk::blank("REPR-COMDR TOOLS", "RC");
    for (name, src) in PROGRAMS {
        disk.write(name.as_bytes(), FileType::Prg, &program(name, src))
            .expect("the tools fit on a disk");
    }
    disk
}

/// The same programs on the cassette in the datasette.
pub fn tape() -> Tape {
    let files = PROGRAMS.map(|(name, src)| (name, program(name, src)));
    Tape::record("REPR-COMDR TOOLS", &files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{Machine, Wiring};

    /// Load a tool the way BASIC would and SYS 2061.
    fn start(name: &str, wiring: Wiring) -> Machine {
        let d = disk();
        let prg = d.read(&d.find(name.as_bytes()).unwrap());
        let mut m = Machine::new(wiring, None);
        m.run_frames(100);
        m.start_program(&prg, 2061);
        m
    }

    fn row(m: &Machine, r: usize) -> String {
        m.screen_text()[r].clone()
    }

    #[test]
    fn the_disk_lists_its_tools() {
        let d = disk();
        assert_eq!(d.entries().len(), PROGRAMS.len());
        assert_eq!(d.find(b"DEMO*").unwrap().name, b"DEMO");
        // LOAD"*",8,1 gets the demo, the first file.
        assert_eq!(d.find(b"*").unwrap().name, b"DEMO");
        let prg = d.read(&d.find(b"DEMO").unwrap());
        assert_eq!(&prg[..12], b"\x01\x08\x0B\x08\x0A\x00\x9E2061\x00");
    }

    #[test]
    fn the_demo_plays_and_scrolls() {
        let mut m = start("DEMO", Wiring::healthy());
        m.run_frames(120);
        let text = row(&m, 23);
        assert!(text.contains("HELLO FROM"), "{text}");
        let blocks = (0x0428..0x06A8).filter(|a| m.ram(*a) == 0xA0).count();
        assert!((150..500).contains(&blocks), "the logo: {blocks}");
        m.take_audio();
        let mut loud = 0;
        for _ in 0..50 {
            m.run_frames(5);
            let a = m.take_audio();
            let mean = a.iter().sum::<f32>() / a.len() as f32;
            let rms = (a.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / a.len() as f32).sqrt();
            loud += u32::from(rms > 0.01);
        }
        assert!(loud >= 45, "music all the time: {loud}/50");
        // It loops: 35 bars of 16 notes, 8 frames each, take about 90 s.
        m.run_frames(35 * 16 * 8);
        assert!(!row(&m, 23).is_empty());
    }

    #[test]
    fn ram_check_names_the_chip() {
        let mut m = start("RAM CHECK", Wiring::healthy());
        m.run_frames(1200);
        assert!(row(&m, 7).ends_with("(U10): OK"), "{}", row(&m, 7));
        assert!(row(&m, 9).ends_with("(U11): OK"), "{}", row(&m, 9));
        // One bit that does not keep its value, away from the program itself.
        let mut m = start("RAM CHECK", Wiring::healthy());
        for _ in 0..1200 {
            m.run_frames(1);
            m.ram_mut()[0x5000..0x5100]
                .iter_mut()
                .for_each(|b| *b &= !0x40);
        }
        assert!(row(&m, 7).ends_with("(U10): OK"), "{}", row(&m, 7));
        assert!(row(&m, 9).ends_with("(U11): BAD"), "{}", row(&m, 9));
        assert!(row(&m, 12).ends_with("$40"), "{}", row(&m, 12));
    }

    #[test]
    fn key_check_remembers_the_keys() {
        let mut m = start("KEY CHECK", Wiring::healthy());
        m.run_frames(5);
        assert!(row(&m, 7).starts_with("  PA1 3   W   A"), "{}", row(&m, 7));
        // Key W: column 1, row 1 -> screen row 7, characters 10-12.
        let cell = 7 * 40 + 10;
        assert_eq!(m.color_ram(cell), 11);
        m.set_key(1, 1, true);
        m.run_frames(3);
        assert_eq!(m.color_ram(cell), 1);
        m.set_key(1, 1, false);
        m.run_frames(3);
        assert_eq!(m.color_ram(cell), 5);
        assert_eq!(m.color_ram(cell + 4), 11, "its neighbour stays dark");
    }

    #[test]
    fn sid_check_hears_the_chip() {
        let mut m = start("SID CHECK", Wiring::healthy());
        m.run_frames(12 * 4 * 8);
        assert!(row(&m, 13).ends_with("ANSWERS"), "{}", row(&m, 13));
        let dead = Wiring {
            sid: false,
            ..Wiring::healthy()
        };
        let mut m = start("SID CHECK", dead);
        m.run_frames(12 * 4 * 8);
        assert!(row(&m, 13).ends_with("NO ANSWER"), "{}", row(&m, 13));
    }

    #[test]
    fn colours_shows_all_sixteen_and_run_stop_resets() {
        let mut m = start("COLOURS", Wiring::healthy());
        m.run_frames(5);
        for c in 0..16 {
            assert_eq!(m.color_ram(3 * 40 + 4 + 2 * c), c as u8);
        }
        m.set_key(7, 7, true);
        m.run_frames(5);
        m.set_key(7, 7, false);
        m.run_frames(100);
        assert!(m.screen_text().iter().any(|l| l.contains("READY.")));
    }
}
