//! Modern and odd parts to fit instead of the original ones (#134): not a
//! repair the customer asked for, just for fun. Each one changes something
//! the player can hear, see or measure. The descriptions are our own words;
//! `source` is where the facts come from. What the real products do besides
//! that is not simulated.

/// A part that goes into the place of `designator`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Alternative {
    pub id: &'static str,
    pub designator: &'static str,
    pub name: &'static str,
    /// For the menu and the bench log.
    pub about: &'static str,
    pub source: &'static str,
}

/// Name of the way back to the part the board came with.
pub const ORIGINAL: &str = "original";

pub const ALL: &[Alternative] = &[
    Alternative {
        id: "armsid",
        designator: "U9",
        name: "ARMSID",
        about: "A SID in software on a small ARM board. It filters by itself, so C70 and C71 do nothing any more.",
        source: "https://files.commodore.software/reference-material/manuals/commodore-64-manuals/hardware-manuals/arm2sid-quick-guide-rev2-web.pdf",
    },
    Alternative {
        id: "swinsid",
        designator: "U9",
        name: "SwinSID Nano",
        about: "A cheap SID on a microcontroller. It plays, but nobody can read its registers: the diagnostic cartridge does not like it.",
        source: "https://www.c64-wiki.com/wiki/swinsid",
    },
    Alternative {
        id: "6581",
        designator: "U9",
        name: "MOS 6581 on an adapter",
        about: "The old SID of the first C64s, on an adapter that makes its 12 V. Darker filter, much louder samples.",
        source: "https://ist.uwaterloo.ca/~schepers/MJK/8580-6581.html",
    },
    Alternative {
        id: "kawari",
        designator: "U7",
        name: "VIC-II Kawari",
        about: "A VIC-II in an FPGA with its own HDMI socket and its own colours. The TV goes on HDMI, past the modulator.",
        source: "https://videogameperfection.com/products/vic-ii-kawari/",
    },
    Alternative {
        id: "eprom",
        designator: "U4",
        name: "EPROM with a night KERNAL",
        about: "The same KERNAL on an EPROM adapter, patched to green letters on black.",
        source: "https://www.pcbway.com/project/shareproject/BASIC_ROM_KERNAL_ROM_REPLACEMENT_ADAPTER_FOR_COMMODORE_64C_251913_01_24538956.html",
    },
    Alternative {
        id: "av_board",
        designator: "M1",
        name: "A/V board instead of the modulator",
        about: "The whole can comes out, aerial socket and all, and a small board with a fresh video amplifier goes in.",
        source: "https://breadbox64.com/c64-rf-modulator-battle/",
    },
];

pub fn for_part(designator: &str) -> impl Iterator<Item = &'static Alternative> {
    ALL.iter().filter(move |a| a.designator == designator)
}

pub fn by_id(id: &str) -> Option<&'static Alternative> {
    ALL.iter().find(|a| a.id == id)
}
