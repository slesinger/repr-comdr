//! CPU-side memory map of the C64 as selected by the PLA (906114-01).
//!
//! Implemented from the documented banking table (Commodore 64 Programmer's
//! Reference Guide, memory map; LORAM/HIRAM/CHAREN from the 6510 port,
//! GAME/EXROM from the expansion port), not from the PLA fuse map. Cartridge
//! modes beyond "no cartridge" are a TODO.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Ram,
    BasicRom,
    KernalRom,
    CharRom,
    Io,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lines {
    pub loram: bool,
    pub hiram: bool,
    pub charen: bool,
    pub game: bool,
    pub exrom: bool,
}

impl Lines {
    /// State after reset: port bits default to 1, no cartridge.
    pub const DEFAULT: Lines = Lines {
        loram: true,
        hiram: true,
        charen: true,
        game: true,
        exrom: true,
    };
}

/// What a CPU read at `addr` selects. Writes to ROM areas always go to RAM
/// underneath; callers handle that.
pub fn cpu_read_target(addr: u16, l: Lines) -> Target {
    assert!(l.game && l.exrom, "cartridge modes not implemented yet");
    match addr {
        0xA000..=0xBFFF if l.loram && l.hiram => Target::BasicRom,
        0xD000..=0xDFFF if l.loram || l.hiram => {
            if l.charen {
                Target::Io
            } else {
                Target::CharRom
            }
        }
        0xE000..=0xFFFF if l.hiram => Target::KernalRom,
        _ => Target::Ram,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(loram: bool, hiram: bool, charen: bool) -> Lines {
        Lines {
            loram,
            hiram,
            charen,
            ..Lines::DEFAULT
        }
    }

    #[test]
    fn default_map() {
        let d = Lines::DEFAULT;
        assert_eq!(cpu_read_target(0x0801, d), Target::Ram);
        assert_eq!(cpu_read_target(0xA000, d), Target::BasicRom);
        assert_eq!(cpu_read_target(0xC000, d), Target::Ram);
        assert_eq!(cpu_read_target(0xD020, d), Target::Io);
        assert_eq!(cpu_read_target(0xFFFC, d), Target::KernalRom);
    }

    #[test]
    fn basic_out_kernal_in() {
        let m = l(false, true, true);
        assert_eq!(cpu_read_target(0xA000, m), Target::Ram);
        assert_eq!(cpu_read_target(0xE000, m), Target::KernalRom);
        assert_eq!(cpu_read_target(0xD000, m), Target::Io);
    }

    #[test]
    fn char_rom_visible() {
        assert_eq!(
            cpu_read_target(0xD000, l(true, true, false)),
            Target::CharRom
        );
        assert_eq!(
            cpu_read_target(0xD000, l(true, false, false)),
            Target::CharRom
        );
    }

    #[test]
    fn all_ram() {
        for charen in [false, true] {
            let m = l(false, false, charen);
            for a in [0xA000u16, 0xD000, 0xE000, 0xFFFF] {
                assert_eq!(
                    cpu_read_target(a, m),
                    Target::Ram,
                    "addr {a:04X} charen {charen}"
                );
            }
        }
    }
}
