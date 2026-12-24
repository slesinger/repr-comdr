//! Our own firmware for the board's ROM sockets and the diagnostic cartridge.
//!
//! No Commodore ROM images ship with the game; players can use their own
//! ([`Firmware::from_images`]). U4 (BASIC+KERNAL) and U5
//! (characters) hold our own MIT replacements built from `rom/*.s` with our
//! assembler ([`crate::asm`]) the first time they are needed.

use std::sync::{Arc, OnceLock};

use crate::asm;

pub const KERNAL_SOURCE: &str = include_str!("../rom/kernal.s");
pub const DIAG_SOURCE: &str = include_str!("../rom/diag.s");
pub const SIDTEST_SOURCE: &str = include_str!("../rom/sidtest.s");
pub const FONT: &str = include_str!("../rom/font.s");
pub const FONT_LOWER: &str = include_str!("../rom/font_lower.s");
pub const FONT_GFX: &str = include_str!("../rom/font_gfx.s");

/// Contents of the board ROMs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Firmware {
    /// $A000-$BFFF (first half of U4).
    pub basic: Vec<u8>,
    /// $E000-$FFFF (second half of U4).
    pub kernal: Vec<u8>,
    /// 4 KB character ROM (U5): upper case set, reversed, lower case set,
    /// reversed; 8 bytes per character.
    pub chargen: Vec<u8>,
}

fn includes(name: &str) -> Option<String> {
    match name {
        "font.s" => Some(FONT.to_string()),
        "font_lower.s" => Some(FONT_LOWER.to_string()),
        "font_gfx.s" => Some(FONT_GFX.to_string()),
        "lib.s" => Some(include_str!("../rom/disk/lib.s").to_string()),
        _ => None,
    }
}

/// Assemble a built-in source; built-in sources are tested, so a failure is
/// a bug in the repository.
pub fn assemble_builtin(name: &str, src: &str) -> asm::Image {
    asm::assemble(name, src, &includes)
        .unwrap_or_else(|e| panic!("built-in ROM source does not assemble: {e}"))
}

impl Firmware {
    /// The open firmware, assembled once per process.
    pub fn open() -> Arc<Firmware> {
        static FW: OnceLock<Arc<Firmware>> = OnceLock::new();
        FW.get_or_init(|| {
            let kernal = assemble_builtin("kernal.s", KERNAL_SOURCE).window(0xE000, 0x2000);
            let mut basic = vec![0xFF; 0x2000];
            let sig = b"REPR-COMDR OPEN ROM (MIT): NO BASIC YET";
            basic[..sig.len()].copy_from_slice(sig);
            Arc::new(Firmware {
                basic,
                kernal,
                chargen: chargen(),
            })
        })
        .clone()
    }

    /// The same firmware with a KERNAL that starts with light green letters on
    /// black: ours assembled with other colours, or three bytes patched in
    /// the original one. An unknown KERNAL stays as it is.
    pub fn night(&self) -> Firmware {
        static NIGHT: OnceLock<Vec<u8>> = OnceLock::new();
        const GREEN: u8 = 13;
        let mut fw = self.clone();
        if !self.has_basic() {
            fw.kernal = NIGHT
                .get_or_init(|| {
                    let src = KERNAL_SOURCE
                        .replace("LBLUE    = 14", "LBLUE    = 13")
                        .replace("\nBLUE     = 6", "\nBLUE     = 0")
                        .replace(
                            ".byte LBLUE                     ; $D020",
                            ".byte BLUE ; $D020",
                        )
                        .replace("OPEN KERNAL", "NITE KERNAL");
                    assemble_builtin("kernal.s", &src).window(0xE000, 0x2000)
                })
                .clone();
            return fw;
        }
        // $E535 text colour, $ECD9 border, $ECDA background.
        for (at, was, new) in [(0x0535, 14, GREEN), (0x0CD9, 14, 0), (0x0CDA, 6, 0)] {
            if fw.kernal[at] == was {
                fw.kernal[at] = new;
            }
        }
        fw
    }

    /// The player's own ROM images (dumped from their machine). BASIC and
    /// KERNAL come together, each as 8 KB or as the 16 KB of the 250469's
    /// combined ROM; an empty image keeps our own.
    pub fn from_images(basic: &[u8], kernal: &[u8], chargen: &[u8]) -> Result<Firmware, String> {
        let mut fw = Firmware::open().as_ref().clone();
        if basic.is_empty() != kernal.is_empty() {
            let missing = if basic.is_empty() { "BASIC" } else { "KERNAL" };
            return Err(format!(
                "BASIC and KERNAL only work together: choose the {missing} ROM too"
            ));
        }
        if !basic.is_empty() {
            fw.basic = match basic.len() {
                0x2000 => basic.to_vec(),
                0x4000 => basic[..0x2000].to_vec(),
                n => return Err(format!("BASIC ROM: {n} bytes, expected 8192 or 16384")),
            };
            fw.kernal = match kernal.len() {
                0x2000 => kernal.to_vec(),
                0x4000 => kernal[0x2000..].to_vec(),
                n => return Err(format!("KERNAL ROM: {n} bytes, expected 8192 or 16384")),
            };
            let word = |rom: &[u8], at: usize| u16::from_le_bytes([rom[at], rom[at + 1]]);
            if word(&fw.kernal, 0x1FFC) < 0xE000 {
                return Err("KERNAL ROM: this is not a KERNAL (no reset vector into it)".into());
            }
            // Cold start vector: BASIC starts in its own ROM or the KERNAL's.
            if word(&fw.basic, 0) < 0xA000 {
                return Err("BASIC ROM: this is not a BASIC (no start vector)".into());
            }
        }
        match chargen.len() {
            0 => {}
            0x1000 => fw.chargen = chargen.to_vec(),
            n => return Err(format!("CHARACTER ROM: {n} bytes, expected 4096")),
        }
        Ok(fw)
    }

    /// The board runs the player's KERNAL and BASIC.
    pub fn has_basic(&self) -> bool {
        self.basic != Firmware::open().basic
    }
}

/// Character ROM: our font (codes 0-63) and graphics (64-127) form the upper
/// case set; the lower case set puts a-z at 1-26 and A-Z at 65-90. Codes
/// 128-255 of each set are the reversed glyphs, like on the real chip.
fn chargen() -> Vec<u8> {
    let glyphs = |src: &str, count: usize| {
        let img = assemble_builtin("chargen", &format!("* = 0\n{src}"));
        assert_eq!(img.bytes.len(), count * 8, "glyph count");
        img.bytes
    };
    let font = glyphs(".include \"font.s\"", 64);
    let gfx = glyphs(".include \"font_gfx.s\"", 64);
    let lower = glyphs(".include \"font_lower.s\"", 26);

    let mut upper = [font.clone(), gfx.clone()].concat();
    let mut lower_set = upper.clone();
    lower_set[8..8 + 26 * 8].copy_from_slice(&lower);
    lower_set[(64 + 1) * 8..(64 + 27) * 8].copy_from_slice(&font[8..27 * 8]);

    let mut rom = Vec::with_capacity(4096);
    for set in [&mut upper, &mut lower_set] {
        rom.extend_from_slice(set);
        rom.extend(set.iter().map(|b| !b));
    }
    rom
}

/// Our diagnostic cartridge ROMH image (8 KB at $E000), assembled once.
pub fn diag_romh() -> &'static [u8] {
    static ROM: OnceLock<Vec<u8>> = OnceLock::new();
    ROM.get_or_init(|| assemble_builtin("diag.s", DIAG_SOURCE).window(0xE000, 0x2000))
}

/// Our SID test cartridge ROMH image (8 KB at $E000), assembled once.
pub fn sidtest_romh() -> &'static [u8] {
    static ROM: OnceLock<Vec<u8>> = OnceLock::new();
    ROM.get_or_init(|| assemble_builtin("sidtest.s", SIDTEST_SOURCE).window(0xE000, 0x2000))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_firmware_layout() {
        let fw = Firmware::open();
        assert_eq!(fw.basic.len(), 0x2000);
        assert_eq!(fw.kernal.len(), 0x2000);
        assert_eq!(fw.chargen.len(), 0x1000);
        let reset = u16::from_le_bytes([fw.kernal[0x1FFC], fw.kernal[0x1FFD]]);
        assert_eq!(reset, 0xE000);
        // 'A' upper case, its reverse, and lower case 'a' differ.
        let a = &fw.chargen[8..16];
        assert!(a.iter().any(|b| *b != 0));
        assert!(
            fw.chargen[0x408..0x410]
                .iter()
                .zip(a)
                .all(|(r, n)| *r == !n)
        );
        assert_ne!(&fw.chargen[0x808..0x810], a);
        // Lower case set: shifted A (65) is the upper case A.
        assert_eq!(&fw.chargen[0x800 + 65 * 8..0x800 + 66 * 8], a);
        // Reverse space is a solid block (the cursor).
        assert!(
            fw.chargen[0x400 + 32 * 8..0x400 + 33 * 8]
                .iter()
                .all(|b| *b == 0xFF)
        );
    }

    #[test]
    fn own_images_are_checked() {
        let open = Firmware::open();
        let own = |b: &[u8], k: &[u8], c: &[u8]| Firmware::from_images(b, k, c);
        assert_eq!(own(&[], &[], &[]).unwrap(), *open, "nothing chosen: ours");
        assert!(!own(&[], &[], &open.chargen).unwrap().has_basic());
        let mut basic = vec![0u8; 0x2000];
        basic[..2].copy_from_slice(&0xE394u16.to_le_bytes());
        let mut kernal = open.kernal.clone();
        kernal[0x100] ^= 0xFF;
        let fw = own(&basic, &kernal, &[]).unwrap();
        assert!(fw.has_basic());
        // The combined 16 KB ROM of the 250469 for both.
        let both = [basic.clone(), kernal.clone()].concat();
        assert_eq!(own(&both, &both, &[]).unwrap(), fw);
        assert!(own(&basic, &[], &[]).unwrap_err().contains("KERNAL"));
        assert!(own(&kernal, &basic, &[]).is_err(), "swapped files");
        assert!(own(&basic, &kernal[..100], &[]).is_err());
        assert!(own(&[], &[], &basic).is_err());
    }
}
