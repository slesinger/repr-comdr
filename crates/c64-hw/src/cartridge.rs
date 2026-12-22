//! Cartridges in the expansion port: images, and the bank switching logic
//! some of them carry (#120).
//!
//! The registers are implemented from public descriptions of the hardware:
//! Peter Schepers' CRT.TXT (ist.uwaterloo.ca/~schepers/formats/CRT.TXT) and
//! the EasyFlash Programmer's Guide (skoe.de/easyflash). The freezers follow
//! "Inside Replay" (the Retro Replay's register description), its
//! "Essentials" and the Action Replay and Nordic Power pages, all on
//! ar.c64.org/wiki. Other freezers (Final Cartridge III, Super Snapshot...)
//! are not supported.

use crate::firmware;

const BANK: usize = 0x2000;

/// The logic on the cartridge's board that switches its ROM banks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mapper {
    /// No logic: 8 KB, 16 KB or Ultimax.
    Plain,
    /// Bank = low six bits written to $DE00.
    Ocean,
    /// $DE00, bank bits 0-2 on data bits 3-5 and bank bit 3 on data bit 0;
    /// $86 switches the ROM off.
    FunPlay,
    /// 16 KB banks at $DF00, bits 0-1; bit 2 leaves only $8000, together
    /// with bit 3 it switches the ROM off. Bit 3 locks the register.
    SuperGames,
    /// Bank = low address bits of any access to $DE00-$DE3F.
    GameSystem,
    /// Bank = low address bits of a read from $DE00-$DE0F.
    Dinamic,
    /// Bank written to $DE00, bit 7 switches the ROM off.
    MagicDesk,
    /// Two flash chips: bank at $DE00, /GAME and /EXROM at $DE02, 256 bytes
    /// of RAM at $DF00. Its boot switch stands at "Boot": reset = Ultimax.
    EasyFlash,
    /// Freezer, versions 4.x to 6: four ROM banks, 8 KB of RAM, register at
    /// $DE00, the last page of the bank or of the RAM at $DF00.
    ActionReplay,
    /// The Action Replay's board with one more mode: ROM at $8000 together
    /// with RAM at $A000. Sold as Atomic Power too.
    NordicPower,
    /// The Action Replay's successor: eight ROM banks, 32 KB of RAM, a second
    /// register at $DE01 and both can be read.
    RetroReplay,
}

impl Mapper {
    fn from_crt(hardware: usize) -> Result<Mapper, String> {
        Ok(match hardware {
            0 => Mapper::Plain,
            5 => Mapper::Ocean,
            7 => Mapper::FunPlay,
            8 => Mapper::SuperGames,
            15 => Mapper::GameSystem,
            17 => Mapper::Dinamic,
            19 => Mapper::MagicDesk,
            32 => Mapper::EasyFlash,
            1 => Mapper::ActionReplay,
            9 => Mapper::NordicPower,
            36 => Mapper::RetroReplay,
            3 | 20 | 30 | 35 | 50 => {
                return Err("this freezer cartridge is not supported yet".into());
            }
            n => {
                return Err(format!(
                    "this kind of bank switching (CRT type {n}) is not supported yet"
                ));
            }
        })
    }

    /// Which bank a CHIP packet belongs to: Fun Play images store the value
    /// for $DE00 instead of a number.
    fn chip_bank(self, stored: usize) -> usize {
        match self {
            Mapper::FunPlay => fun_play_bank(stored as u8),
            _ => stored,
        }
    }

    fn max_banks(self) -> usize {
        match self {
            Mapper::Plain => 1,
            Mapper::SuperGames | Mapper::ActionReplay | Mapper::NordicPower => 4,
            // 128 KB of flash: two images, a jumper chooses one.
            Mapper::FunPlay | Mapper::Dinamic | Mapper::RetroReplay => 16,
            Mapper::MagicDesk => 128,
            Mapper::Ocean | Mapper::GameSystem | Mapper::EasyFlash => 64,
        }
    }

    /// A freezer has a Freeze and a Reset button.
    fn is_freezer(self) -> bool {
        matches!(
            self,
            Mapper::ActionReplay | Mapper::NordicPower | Mapper::RetroReplay
        )
    }

    /// One ROM, seen through both windows with the same bank.
    fn one_rom(self) -> bool {
        self == Mapper::Ocean || self.is_freezer()
    }

    fn ram_size(self) -> usize {
        match self {
            Mapper::EasyFlash => 0x100,
            Mapper::ActionReplay | Mapper::NordicPower => BANK,
            Mapper::RetroReplay => 4 * BANK,
            _ => 0,
        }
    }
}

fn fun_play_bank(v: u8) -> usize {
    usize::from((v >> 3) & 7 | (v & 1) << 3)
}

/// The live state of a cartridge's logic, as reset leaves it.
#[derive(Debug, Clone)]
pub(crate) struct CartPort {
    bank: usize,
    /// /GAME and /EXROM (true = high).
    pub game: bool,
    pub exrom: bool,
    /// The register no longer listens (a freezer: until the next freeze).
    locked: bool,
    ram: Vec<u8>,
    freezer: Freezer,
}

/// What only the freezers' boards have.
#[derive(Debug, Clone, Default)]
struct Freezer {
    /// The RAM answers instead of the ROM.
    ram_on: bool,
    /// Nordic Power: ROM at $8000, RAM at $A000.
    ram_at_a000: bool,
    /// The Freeze button is held.
    button: bool,
    /// The button was pressed: /IRQ and /NMI are pulled until the CPU answers.
    pending: bool,
    /// CPU writes in a row. Only an interrupt (or BRK) makes three.
    writes: u8,
    /// Frozen: Ultimax mode, whatever the register says about the lines.
    frozen: bool,
    /// Retro Replay, $DE01: the bits that can be written once.
    once: bool,
    allow_bank: bool,
    no_freeze: bool,
    reu_map: bool,
}

const OFF: (bool, bool) = (true, true);
const K8: (bool, bool) = (true, false);
const K16: (bool, bool) = (false, false);
const ULTIMAX: (bool, bool) = (false, true);

impl CartPort {
    pub fn new(cart: Option<&Cartridge>) -> CartPort {
        let (game, exrom) = cart.map_or((true, true), Cartridge::game_exrom);
        CartPort {
            bank: 0,
            game,
            exrom,
            locked: false,
            ram: vec![0; cart.map_or(0, |c| c.mapper.ram_size())],
            freezer: Freezer::default(),
        }
    }

    /// The /RESET line: the logic starts again, the RAM keeps its contents.
    pub fn reset(&mut self, cart: Option<&Cartridge>) {
        let ram = std::mem::take(&mut self.ram);
        let button = self.freezer.button;
        *self = CartPort::new(cart);
        self.ram = ram;
        self.freezer.button = button;
    }

    /// Press or let go of the Freeze button.
    pub fn set_freeze(&mut self, cart: &Cartridge, down: bool) {
        let f = &mut self.freezer;
        if cart.mapper.is_freezer() && down && !f.button && !f.frozen && !f.no_freeze {
            f.pending = true;
            f.writes = 0;
        }
        f.button = down;
    }

    /// The cartridge pulls /IRQ and /NMI.
    pub fn pulls_interrupts(&self) -> bool {
        self.freezer.pending
    }

    /// The board watches the bus for the three writes in a row with which the
    /// CPU answers an interrupt. Then it takes over, just in time to deliver
    /// the interrupt vector from its own ROM.
    pub fn watch(&mut self, write: bool) {
        let f = &mut self.freezer;
        if !f.pending {
            return;
        }
        f.writes = if write { f.writes + 1 } else { 0 };
        if f.writes == 3 {
            f.pending = false;
            f.frozen = true;
            f.ram_on = false;
            f.ram_at_a000 = false;
            self.locked = false;
            self.bank = 0;
            self.set_lines(ULTIMAX);
        }
    }

    /// $DE00 of the freezers. Bits: 0 = /GAME low, 1 = /EXROM high, 2 = off
    /// until the next freeze or reset, 3, 4 and 7 = bank, 5 = RAM, 6 = leave
    /// the freeze mode (until then bits 0 and 1 do nothing).
    fn freezer_write(&mut self, cart: &Cartridge, v: u8) {
        self.set_replay_bank(v);
        let f = &mut self.freezer;
        f.ram_on = v & 0x20 != 0;
        f.ram_at_a000 = false;
        if v & 4 != 0 {
            self.locked = true;
            f.ram_on = false;
            f.frozen = false;
            self.set_lines(OFF);
            return;
        }
        if v & 0x40 != 0 {
            f.frozen = false;
        }
        if f.frozen {
            return;
        }
        // The Action Replay is off with RAM only at $DF00 here.
        f.ram_at_a000 = cart.mapper == Mapper::NordicPower && v & 0xE7 == 0x22;
        let lines = if f.ram_at_a000 {
            K16
        } else {
            (v & 1 == 0, v & 2 != 0)
        };
        self.set_lines(lines);
    }

    fn set_replay_bank(&mut self, v: u8) {
        self.bank = usize::from((v >> 3) & 3 | (v >> 5) & 4);
    }

    /// Retro Replay's $DE01: bank bits as in $DE00, and 1 = RAM banks also in
    /// the I/O area, 2 = no freezing, 6 = I/O mirror at $DE02 instead of
    /// $DF00 to make room for a RAM expansion. These three can be set once.
    fn replay_extended_write(&mut self, v: u8) {
        self.set_replay_bank(v);
        let f = &mut self.freezer;
        if !f.once {
            f.once = true;
            f.allow_bank = v & 2 != 0;
            f.no_freeze = v & 4 != 0;
            f.reu_map = v & 0x40 != 0;
        }
    }

    /// Retro Replay's registers as they read back. Bit 0 (flash jumper) and
    /// bit 5 (the flash's top address line) stay 0.
    fn replay_status(&self) -> u8 {
        let f = &self.freezer;
        let bank = self.bank as u8;
        (bank & 3) << 3
            | (bank & 4) << 5
            | u8::from(f.allow_bank) << 1
            | u8::from(f.button) << 2
            | u8::from(f.reu_map) << 6
    }

    /// The I/O area mirrors the end of the selected bank.
    fn freezer_mirrors(&self, cart: &Cartridge, addr: u16) -> bool {
        let at_de00 = cart.mapper == Mapper::RetroReplay && self.freezer.reu_map;
        cart.mapper.is_freezer()
            && !self.locked
            && match addr {
                0xDE02..=0xDEFF => at_de00,
                0xDF00..=0xDFFF => !at_de00,
                _ => false,
            }
    }

    /// Where `addr` ($DE00-$DFFF) is in the freezer's RAM.
    fn mirror_cell(&self, addr: u16) -> usize {
        let bank = if self.freezer.allow_bank {
            self.bank
        } else {
            0
        };
        self.cell(bank, addr)
    }

    fn cell(&self, bank: usize, addr: u16) -> usize {
        (bank * BANK + usize::from(addr) % BANK) % self.ram.len().max(1)
    }

    /// The RAM cell the freezer shows at `addr` in its $8000 or $A000 window.
    fn window_cell(&self, cart: &Cartridge, addr: u16) -> Option<usize> {
        let f = &self.freezer;
        let ram = match addr {
            _ if !f.ram_on => false,
            0x8000..=0x9FFF => !(f.ram_at_a000 || f.frozen && cart.mapper == Mapper::RetroReplay),
            0xA000..=0xBFFF => f.ram_at_a000,
            _ => false,
        };
        ram.then(|| self.cell(self.bank, addr))
    }

    /// The CPU writes to a window at $8000 or $A000. Outside Ultimax mode the
    /// PLA selects the C64's RAM for writes, not the cartridge; that the
    /// freezer decodes the address itself and stores the byte too is our
    /// reading of "RAM at $8000", no source spells it out.
    pub fn window_write(&mut self, cart: &Cartridge, addr: u16, v: u8) {
        if let Some(c) = self.window_cell(cart, addr) {
            self.ram[c] = v;
        }
    }

    fn set_lines(&mut self, (game, exrom): (bool, bool)) {
        self.game = game;
        self.exrom = exrom;
    }

    /// The CPU reads $DE00-$DFFF: what the cartridge puts on the bus, if
    /// anything. The address alone may switch a bank.
    pub fn io_read(&mut self, cart: &Cartridge, addr: u16) -> Option<u8> {
        match (cart.mapper, addr) {
            (Mapper::GameSystem, 0xDE00..=0xDEFF) => self.bank = usize::from(addr & 0x3F),
            (Mapper::Dinamic, 0xDE00..=0xDEFF) => self.bank = usize::from(addr & 0x0F),
            (Mapper::EasyFlash, 0xDF00..=0xDFFF) => {
                return Some(self.ram[usize::from(addr & 0xFF)]);
            }
            (Mapper::RetroReplay, 0xDE00 | 0xDE01) if !self.locked => {
                return Some(self.replay_status());
            }
            _ if self.freezer_mirrors(cart, addr) => {
                return if self.freezer.ram_on {
                    Some(self.ram[self.mirror_cell(addr)])
                } else {
                    self.byte(&cart.roml, addr)
                };
            }
            _ => {}
        }
        None
    }

    /// The CPU writes to $DE00-$DFFF.
    pub fn io_write(&mut self, cart: &Cartridge, addr: u16, v: u8) {
        match (cart.mapper, addr) {
            (Mapper::Ocean, 0xDE00..=0xDEFF) => self.bank = usize::from(v & 0x3F),
            (Mapper::FunPlay, 0xDE00..=0xDEFF) => {
                if v & 0x86 == 0x86 {
                    self.set_lines(OFF);
                } else {
                    self.bank = fun_play_bank(v);
                    self.set_lines(K8);
                }
            }
            (Mapper::SuperGames, 0xDF00..=0xDFFF) if !self.locked => {
                self.bank = usize::from(v & 3);
                self.locked = v & 8 != 0;
                self.set_lines(match v & 0x0C {
                    0x0C => OFF,
                    0x04 => K8,
                    _ => K16,
                });
            }
            (Mapper::GameSystem, 0xDE00..=0xDEFF) => self.bank = usize::from(addr & 0x3F),
            (Mapper::MagicDesk, 0xDE00..=0xDEFF) => {
                self.bank = usize::from(v & 0x7F);
                self.set_lines(if v & 0x80 != 0 { OFF } else { K8 });
            }
            // A1 tells the two registers apart.
            (Mapper::EasyFlash, 0xDE00..=0xDEFF) if addr & 2 == 0 => {
                self.bank = usize::from(v & 0x3F);
            }
            (Mapper::EasyFlash, 0xDE00..=0xDEFF) => {
                // Bit 2: /GAME follows bit 0, else the boot switch (low).
                let game_low = v & 4 == 0 || v & 1 != 0;
                self.set_lines(match (game_low, v & 2 != 0) {
                    (true, true) => K16,
                    (true, false) => ULTIMAX,
                    (false, true) => K8,
                    (false, false) => OFF,
                });
            }
            (Mapper::EasyFlash, 0xDF00..=0xDFFF) => self.ram[usize::from(addr & 0xFF)] = v,
            (Mapper::ActionReplay | Mapper::NordicPower, 0xDE00..=0xDEFF)
            | (Mapper::RetroReplay, 0xDE00)
                if !self.locked =>
            {
                self.freezer_write(cart, v);
            }
            (Mapper::RetroReplay, 0xDE01) if !self.locked => self.replay_extended_write(v),
            _ if self.freezer.ram_on && self.freezer_mirrors(cart, addr) => {
                let c = self.mirror_cell(addr);
                self.ram[c] = v;
            }
            _ => {}
        }
    }

    /// The byte at `addr` of the 8 KB window at $8000.
    pub fn roml(&self, cart: &Cartridge, addr: u16) -> Option<u8> {
        match self.window_cell(cart, addr) {
            Some(c) => Some(self.ram[c]),
            None => self.byte(&cart.roml, addr),
        }
    }

    /// The byte at `addr` of the window at $A000 (Ultimax: $E000).
    pub fn romh(&self, cart: &Cartridge, addr: u16) -> Option<u8> {
        if let Some(c) = self.window_cell(cart, addr) {
            return Some(self.ram[c]);
        }
        self.byte(
            if cart.mapper.one_rom() {
                &cart.roml
            } else {
                &cart.romh
            },
            addr,
        )
    }

    /// Banks past the end repeat the first ones: the address lines above
    /// them are not connected.
    fn byte(&self, rom: &[u8], addr: u16) -> Option<u8> {
        let banks = rom.len() / BANK;
        (banks > 0).then(|| rom[self.bank % banks * BANK + usize::from(addr) % BANK])
    }
}

/// A cartridge in the expansion port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cartridge {
    pub name: String,
    /// Ultimax mode: /GAME low, /EXROM high; ROMH at $E000.
    pub ultimax: bool,
    pub mapper: Mapper,
    /// 8 KB at $8000 for each bank, empty = not fitted.
    pub roml: Vec<u8>,
    /// 8 KB at $E000 (Ultimax) or $A000 for each bank, empty = not fitted.
    pub romh: Vec<u8>,
}

impl Cartridge {
    /// Our own diagnostic cartridge (rom/diag.s), assembled on the fly.
    pub fn diagnostic() -> Cartridge {
        Cartridge {
            name: "repr-comdr diagnostic cartridge".into(),
            ultimax: true,
            mapper: Mapper::Plain,
            roml: Vec::new(),
            romh: firmware::diag_romh().to_vec(),
        }
    }

    /// Our own SID test cartridge (rom/sidtest.s): scales on every voice
    /// and waveform, then a volume sweep.
    pub fn sid_test() -> Cartridge {
        Cartridge {
            name: "repr-comdr SID test cartridge".into(),
            ultimax: true,
            mapper: Mapper::Plain,
            roml: Vec::new(),
            romh: firmware::sidtest_romh().to_vec(),
        }
    }

    /// A cartridge image: a .crt file (see [`Mapper`] for the kinds) or a raw
    /// dump of $8000 with 8 or 16 KB.
    pub fn from_file(name: &str, data: &[u8]) -> Result<Cartridge, String> {
        let mut cart = Cartridge {
            name: name.into(),
            ultimax: false,
            mapper: Mapper::Plain,
            roml: Vec::new(),
            romh: Vec::new(),
        };
        if !data.starts_with(b"C64 CARTRIDGE   ") {
            match data.len() {
                0x2000 => cart.roml = data.to_vec(),
                0x4000 => {
                    cart.roml = data[..0x2000].to_vec();
                    cart.romh = data[0x2000..].to_vec();
                }
                n => return Err(format!("{n} bytes: not a .crt file, nor 8 or 16 KB of ROM")),
            }
            return Ok(cart);
        }
        let short = || "the .crt file is cut short".to_string();
        let be16 = |at: usize| {
            data.get(at..at + 2)
                .map(|b| usize::from(u16::from_be_bytes([b[0], b[1]])))
                .ok_or_else(short)
        };
        let be32 = |at: usize| Ok::<_, String>((be16(at)? << 16) | be16(at + 2)?);
        cart.mapper = Mapper::from_crt(be16(0x16)?)?;
        let lines = data.get(0x18..0x1A).ok_or_else(short)?;
        cart.ultimax = match cart.mapper {
            Mapper::Plain => lines[0] != 0 && lines[1] == 0,
            m => m == Mapper::EasyFlash,
        };
        let mut at = be32(0x10)?;
        while at < data.len() {
            let (len, load, size) = (be32(at + 4)?, be16(at + 0x0C)?, be16(at + 0x0E)?);
            let rom = data.get(at + 0x10..at + 0x10 + size).ok_or_else(short)?;
            if data[at..at + 4] != *b"CHIP" || size == 0 || size > 0x4000 {
                return Err("the .crt file is damaged".into());
            }
            let bank = match cart.mapper {
                Mapper::Plain => 0, // some files number the chips
                m => m.chip_bank(be16(at + 0x0A)?),
            };
            if bank >= cart.mapper.max_banks() {
                return Err(format!("the .crt file has a bank {bank}, too many"));
            }
            let (low, high) = rom.split_at(size.min(BANK));
            match load {
                0x8000 => {
                    put_bank(&mut cart.roml, bank, low);
                    if !high.is_empty() {
                        put_bank(&mut cart.romh, bank, high);
                    }
                }
                // Ocean's second chip answers at $A000 but has bank numbers
                // of its own, so all of them fit in one row.
                // A freezer has just the one ROM.
                0xA000 if cart.mapper.one_rom() => put_bank(&mut cart.roml, bank, low),
                0xA000 | 0xE000 => put_bank(&mut cart.romh, bank, low),
                // A 4 KB Ultimax ROM at the very top.
                0xF000 => put_bank(&mut cart.romh, bank, &low[..size.min(0x1000)]),
                a => {
                    return Err(format!(
                        "the cartridge has a ROM at ${a:04X}, not supported"
                    ));
                }
            }
            at += len.max(0x10);
        }
        if cart.roml.is_empty() && cart.romh.is_empty() {
            return Err("the .crt file has no ROM in it".into());
        }
        // Without its bank jumper a Retro Replay runs the flash's upper half.
        let half = 8 * BANK;
        if cart.mapper == Mapper::RetroReplay
            && cart
                .roml
                .get(half..)
                .is_some_and(|r| r.iter().any(|&b| b != 0xFF))
        {
            cart.roml.drain(..half);
        }
        Ok(cart)
    }

    /// It has a Freeze and a Reset button.
    pub fn is_freezer(&self) -> bool {
        self.mapper.is_freezer()
    }

    /// /GAME and /EXROM after reset (true = high).
    fn game_exrom(&self) -> (bool, bool) {
        match self.mapper {
            _ if self.ultimax => (false, true),
            Mapper::Plain => (self.romh.is_empty(), false),
            // The 512 KB board (Terminator 2) shows only $8000.
            Mapper::Ocean => (self.roml.len() > 32 * BANK, false),
            Mapper::SuperGames => (false, false),
            _ => (true, false),
        }
    }

    /// A plain ROMH cartridge as a .crt file (the format C64 emulators and the C64
    /// Ultimate load), so the same ROM runs on real hardware.
    pub fn to_crt(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(0x40 + 0x10 + self.romh.len());
        v.extend_from_slice(b"C64 CARTRIDGE   ");
        v.extend_from_slice(&0x40u32.to_be_bytes());
        v.extend_from_slice(&0x0100u16.to_be_bytes()); // version 1.0
        v.extend_from_slice(&0u16.to_be_bytes()); // hardware type 0: normal
        // EXROM and GAME line state: 0 = active (low).
        let (exrom, game) = if self.ultimax { (1u8, 0u8) } else { (0, 1) };
        v.push(exrom);
        v.push(game);
        v.extend_from_slice(&[0; 6]);
        let mut name = [0u8; 32];
        for (d, s) in name.iter_mut().zip(self.name.to_ascii_uppercase().bytes()) {
            *d = s;
        }
        v.extend_from_slice(&name);
        v.extend_from_slice(b"CHIP");
        v.extend_from_slice(&(0x10 + self.romh.len() as u32).to_be_bytes());
        v.extend_from_slice(&0u16.to_be_bytes()); // ROM
        v.extend_from_slice(&0u16.to_be_bytes()); // bank 0
        let load: u16 = if self.ultimax { 0xE000 } else { 0xA000 };
        v.extend_from_slice(&load.to_be_bytes());
        v.extend_from_slice(&(self.romh.len() as u16).to_be_bytes());
        v.extend_from_slice(&self.romh);
        v
    }
}

/// Put a ROM into its bank. Smaller ones repeat inside their 8 KB window, an
/// empty socket reads $FF.
fn put_bank(rom: &mut Vec<u8>, bank: usize, data: &[u8]) {
    let at = bank * BANK;
    if rom.len() < at + BANK {
        rom.resize(at + BANK, 0xFF);
    }
    for (d, s) in rom[at..at + BANK].iter_mut().zip(data.iter().cycle()) {
        *d = *s;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::{Machine, Wiring};

    /// A .crt with one CHIP packet per (bank, load address, bytes).
    fn crt(hardware: u16, chips: &[(u16, u16, Vec<u8>)]) -> Vec<u8> {
        let mut v = b"C64 CARTRIDGE   ".to_vec();
        v.extend(0x40u32.to_be_bytes());
        v.extend([1, 0]);
        v.extend(hardware.to_be_bytes());
        v.resize(0x40, 0);
        for (bank, load, rom) in chips {
            v.extend(b"CHIP");
            v.extend((0x10 + rom.len() as u32).to_be_bytes());
            v.extend([0, 0]);
            for n in [*bank, *load, rom.len() as u16] {
                v.extend(n.to_be_bytes());
            }
            v.extend(rom);
        }
        v
    }

    /// 8 KB banks at $8000, each filled with its number.
    fn banks(hardware: u16, n: u16) -> Cartridge {
        let chips: Vec<_> = (0..n).map(|b| (b, 0x8000, vec![b as u8; BANK])).collect();
        Cartridge::from_file("test", &crt(hardware, &chips)).unwrap()
    }

    fn port(cart: &Cartridge) -> CartPort {
        CartPort::new(Some(cart))
    }

    #[test]
    fn cartridge_files() {
        let rom = |v: u8| vec![v; 0x2000];
        let c = Cartridge::from_file("8k", &rom(1)).unwrap();
        assert_eq!((c.roml.len(), c.romh.len(), c.ultimax), (0x2000, 0, false));
        let c = Cartridge::from_file("16k", &[rom(1), rom(2)].concat()).unwrap();
        assert_eq!((c.roml[0], c.romh[0]), (1, 2));
        // Our own .crt comes back as it was.
        let diag = Cartridge::diagnostic();
        let again = Cartridge::from_file(&diag.name, &diag.to_crt()).unwrap();
        assert_eq!(again, diag);
        assert!(Cartridge::from_file("cut", &diag.to_crt()[..100]).is_err());
        assert!(Cartridge::from_file("text", b"hello").is_err());
        for (hardware, word) in [(3, "freezer"), (85, "type 85")] {
            let e = Cartridge::from_file("x", &crt(hardware, &[(0, 0x8000, rom(1))])).unwrap_err();
            assert!(e.contains(word), "{e}");
        }
        assert!(Cartridge::from_file("x", &crt(5, &[(64, 0x8000, rom(1))])).is_err());
    }

    #[test]
    fn ocean_switches_both_windows() {
        let mut chips: Vec<_> = (0..16).map(|b| (b, 0x8000, vec![b as u8; BANK])).collect();
        chips.extend((16..32).map(|b| (b, 0xA000, vec![b as u8; BANK])));
        let c = Cartridge::from_file("256k", &crt(5, &chips)).unwrap();
        let mut p = port(&c);
        assert_eq!((p.game, p.exrom), K16);
        p.io_write(&c, 0xDE00, 0x80 | 7);
        assert_eq!(p.roml(&c, 0x8000), Some(7));
        p.io_write(&c, 0xDE00, 0x80 | 21);
        assert_eq!(p.romh(&c, 0xBFFF), Some(21));
        // 512 KB: only $8000, BASIC or RAM stays at $A000.
        let big = banks(5, 64);
        let mut p = port(&big);
        assert_eq!((p.game, p.exrom), K8);
        p.io_write(&big, 0xDE00, 0x80 | 63);
        assert_eq!(p.roml(&big, 0x9000), Some(63));
    }

    #[test]
    fn magic_desk_and_fun_play_switch_off() {
        let c = banks(19, 8);
        let mut p = port(&c);
        p.io_write(&c, 0xDE00, 5);
        assert_eq!((p.roml(&c, 0x8000), (p.game, p.exrom)), (Some(5), K8));
        p.io_write(&c, 0xDE00, 0x80);
        assert_eq!((p.game, p.exrom), OFF);
        p.io_write(&c, 0xDE00, 2);
        assert_eq!((p.roml(&c, 0x8000), (p.game, p.exrom)), (Some(2), K8));

        // The packets carry the register value: $39 is the last bank.
        let chips: Vec<_> = [0x00, 0x08, 0x01, 0x39]
            .map(|v| (v, 0x8000, vec![v as u8; BANK]))
            .to_vec();
        let c = Cartridge::from_file("fun", &crt(7, &chips)).unwrap();
        assert_eq!(c.roml.len(), 16 * BANK);
        let mut p = port(&c);
        for v in [0x08, 0x01, 0x39] {
            p.io_write(&c, 0xDE00, v);
            assert_eq!(p.roml(&c, 0x8000), Some(v));
        }
        p.io_write(&c, 0xDE00, 0x86);
        assert_eq!((p.game, p.exrom), OFF);
    }

    #[test]
    fn super_games_register_locks() {
        let chips: Vec<_> = (0..4)
            .map(|b| {
                (
                    b,
                    0x8000,
                    [vec![b as u8; BANK], vec![0x10 | b as u8; BANK]].concat(),
                )
            })
            .collect();
        let c = Cartridge::from_file("sg", &crt(8, &chips)).unwrap();
        let mut p = port(&c);
        p.io_write(&c, 0xDF00, 2);
        assert_eq!(
            (p.roml(&c, 0x8000), p.romh(&c, 0xA000)),
            (Some(2), Some(0x12))
        );
        p.io_write(&c, 0xDF00, 0x05);
        assert_eq!((p.game, p.exrom), K8);
        p.io_write(&c, 0xDF00, 0x09);
        p.io_write(&c, 0xDF00, 3);
        assert_eq!(
            (p.roml(&c, 0x8000), (p.game, p.exrom)),
            (Some(1), K16),
            "locked"
        );
        let mut p = port(&c);
        p.io_write(&c, 0xDF00, 0x0C);
        assert_eq!((p.game, p.exrom), OFF);
    }

    #[test]
    fn the_address_selects_the_bank() {
        let c = banks(15, 64);
        let mut p = port(&c);
        p.io_write(&c, 0xDE2A, 0);
        assert_eq!(p.roml(&c, 0x8000), Some(0x2A));
        let c = banks(17, 16);
        let mut p = port(&c);
        p.io_write(&c, 0xDE05, 0);
        assert_eq!(p.roml(&c, 0x8000), Some(0), "Dinamic wants a read");
        assert_eq!(p.io_read(&c, 0xDE05), None);
        assert_eq!(p.roml(&c, 0x8000), Some(5));
    }

    #[test]
    fn easyflash_registers() {
        let c = Cartridge::from_file(
            "ef",
            &crt(
                32,
                &[(0, 0x8000, vec![1; BANK]), (3, 0xA000, vec![2; BANK])],
            ),
        )
        .unwrap();
        let mut p = port(&c);
        assert_eq!((p.game, p.exrom), ULTIMAX, "boot");
        for (v, lines) in [
            (0, ULTIMAX),
            (2, K16),
            (4, OFF),
            (5, ULTIMAX),
            (6, K8),
            (0x87, K16),
        ] {
            p.io_write(&c, 0xDE02, v);
            assert_eq!((p.game, p.exrom), lines, "$DE02 = {v}");
        }
        p.io_write(&c, 0xDE00, 3);
        assert_eq!(p.romh(&c, 0xA000), Some(2));
        p.io_write(&c, 0xDF10, 0x55);
        assert_eq!(p.io_read(&c, 0xDF10), Some(0x55));
    }

    /// A program on the emulated CPU boots from an EasyFlash, leaves Ultimax
    /// mode from RAM and copies a byte out of each of two banks.
    #[test]
    fn a_program_switches_banks() {
        let stub: &[u8] = &[
            0xA9, 0x37, 0x85, 0x01, // LDA #$37, STA $01
            0xA9, 0x2F, 0x85, 0x00, // LDA #$2F, STA $00
            0xA9, 0x07, 0x8D, 0x02, 0xDE, // 16 KB mode
            0xA9, 0x05, 0x8D, 0x00, 0xDE, // bank 5
            0xAD, 0x00, 0x80, 0x8D, 0x00, 0x04, // $8000 -> $0400
            0xAD, 0x00, 0xA0, 0x8D, 0x01, 0x04, // $A000 -> $0401
            0xA9, 0x06, 0x8D, 0x00, 0xDE, // bank 6
            0xAD, 0x00, 0x80, 0x8D, 0x02, 0x04, // $8000 -> $0402
            0xA9, 0x04, 0x8D, 0x02, 0xDE, // cartridge off
            0xAD, 0x00, 0x80, 0x8D, 0x03, 0x04, // RAM at $8000 -> $0403
        ];
        let end = 0x0200 + stub.len() as u16;
        let mut boot = vec![0xEA; BANK];
        let n = stub.len() as u8 + 3;
        // LDX #n-1; LDA $E020,X; STA $0200,X; DEX; BPL; JMP $0200
        let copy = [
            0xA2,
            n - 1,
            0xBD,
            0x20,
            0xE0,
            0x9D,
            0x00,
            0x02,
            0xCA,
            0x10,
            0xF7,
            0x4C,
            0x00,
            0x02,
        ];
        boot[..copy.len()].copy_from_slice(&copy);
        boot[0x20..0x20 + stub.len()].copy_from_slice(stub);
        boot[0x20 + stub.len()..0x23 + stub.len()].copy_from_slice(&[
            0x4C,
            end as u8,
            (end >> 8) as u8,
        ]);
        boot[0x1FFC..0x1FFE].copy_from_slice(&[0x00, 0xE0]);
        let image = crt(
            32,
            &[
                (0, 0xA000, boot),
                (5, 0x8000, vec![0x51; BANK]),
                (5, 0xA000, vec![0x52; BANK]),
                (6, 0x8000, vec![0x61; BANK]),
            ],
        );
        let cart = Cartridge::from_file("ef", &image).unwrap();
        let mut m = Machine::new(Wiring::healthy(), Some(cart));
        m.run_frames(2);
        assert_eq!([0x400, 0x401, 0x402].map(|a| m.ram(a)), [0x51, 0x52, 0x61]);
        assert_eq!(m.ram(0x403), m.ram(0x8000), "RAM is back at $8000");
    }

    /// Press Freeze and let the CPU answer with its three writes.
    fn freeze(p: &mut CartPort, c: &Cartridge) {
        p.set_freeze(c, true);
        assert!(p.pulls_interrupts());
        for write in [true, true, false, true, true, true] {
            assert!(!p.freezer.frozen, "not before three writes in a row");
            p.watch(write);
        }
        p.set_freeze(c, false);
        assert!(p.freezer.frozen && !p.pulls_interrupts());
    }

    #[test]
    fn action_replay_banks_ram_and_freeze() {
        let c = banks(1, 4);
        assert!(c.is_freezer() && !banks(19, 4).is_freezer());
        let mut p = port(&c);
        assert_eq!((p.game, p.exrom), K8, "reset");
        for (v, lines) in [(0x08, K8), (0x11, K16), (0x1B, ULTIMAX), (0x02, OFF)] {
            p.io_write(&c, 0xDE00, v);
            assert_eq!((p.game, p.exrom), lines, "$DE00 = {v:02X}");
            let bank = v >> 3 & 3;
            assert_eq!(p.roml(&c, 0x8000), Some(bank));
            assert_eq!(p.romh(&c, 0xE000), Some(bank));
            assert_eq!(p.io_read(&c, 0xDF00), Some(bank), "ROM at $DF00");
        }
        // RAM at $8000, its last page at $DF00 too; the ROM stays at $E000.
        p.io_write(&c, 0xDE00, 0x2B);
        p.window_write(&c, 0x9F05, 0x55);
        assert_eq!(p.io_read(&c, 0xDF05), Some(0x55));
        p.io_write(&c, 0xDF06, 0x66);
        assert_eq!(p.roml(&c, 0x9F06), Some(0x66));
        assert_eq!(p.romh(&c, 0xFF06), Some(1));
        // Switched off for good, only Freeze or reset brings it back.
        p.io_write(&c, 0xDE00, 0x0C);
        p.io_write(&c, 0xDE00, 0x00);
        assert_eq!((p.game, p.exrom), OFF);
        assert_eq!(p.io_read(&c, 0xDF00), None);
        freeze(&mut p, &c);
        assert_eq!((p.game, p.exrom), ULTIMAX);
        assert_eq!(p.romh(&c, 0xFFFA), Some(0), "vectors from bank 0");
        p.io_write(&c, 0xDE00, 0x10);
        assert_eq!((p.game, p.exrom), ULTIMAX, "until bit 6");
        assert_eq!(p.romh(&c, 0xE000), Some(2), "banks work");
        p.io_write(&c, 0xDE00, 0x60);
        assert_eq!((p.game, p.exrom), K8);
        assert_eq!(p.io_read(&c, 0xDF05), Some(0x55), "RAM survives");
        p.io_write(&c, 0xDE00, 0x04);
        p.reset(Some(&c));
        assert_eq!((p.game, p.exrom), K8, "reset brings it back");
        assert_eq!(p.ram[0x1F05], 0x55, "and keeps the RAM");
    }

    #[test]
    fn nordic_power_has_ram_at_a000() {
        for (hardware, nordic) in [(1, false), (9, true)] {
            let c = banks(hardware, 4);
            let mut p = port(&c);
            p.io_write(&c, 0xDE00, 0x2A);
            assert_eq!((p.game, p.exrom), if nordic { K16 } else { OFF });
            p.window_write(&c, 0xBF10, 0x77);
            p.window_write(&c, 0x8010, 0x88);
            if nordic {
                assert_eq!(p.roml(&c, 0x8010), Some(1), "ROM bank 1");
                assert_eq!(p.romh(&c, 0xBF10), Some(0x77));
                assert_eq!(p.romh(&c, 0xA010), Some(0), "$8000 is not RAM");
            }
            assert_eq!(p.io_read(&c, 0xDF10), Some(if nordic { 0x77 } else { 0 }));
            p.io_write(&c, 0xDE00, 0x20);
            assert_eq!((p.game, p.exrom), K8, "else as an Action Replay");
        }
    }

    #[test]
    fn retro_replay_registers() {
        let c = banks(36, 8);
        let mut p = port(&c);
        p.io_write(&c, 0xDE00, 0x90);
        assert_eq!(p.roml(&c, 0x8000), Some(6), "bank bits 3, 4 and 7");
        assert_eq!(p.io_read(&c, 0xDE00), Some(0x90));
        assert_eq!(p.io_read(&c, 0xDE40), None);
        // RAM bank 2; the I/O area sees bank 0 until AllowBank is set.
        p.io_write(&c, 0xDE00, 0x30);
        p.window_write(&c, 0x9F20, 0x21);
        p.window_write(&c, 0x9E20, 0x22);
        assert_eq!(p.io_read(&c, 0xDF20), Some(0));
        p.io_write(&c, 0xDE01, 0x12 | 0x40);
        assert_eq!(p.io_read(&c, 0xDE01), Some(0x52));
        assert_eq!(p.io_read(&c, 0xDE20), Some(0x22), "mirror moved");
        assert_eq!(p.io_read(&c, 0xDF20), None, "room for a RAM expansion");
        p.io_write(&c, 0xDE01, 0x08);
        assert_eq!(p.io_read(&c, 0xDE01), Some(0x4A), "set once, bank follows");
        // Frozen: RAM only in the I/O area.
        freeze(&mut p, &c);
        p.io_write(&c, 0xDE00, 0x30);
        assert_eq!(p.roml(&c, 0x9F20), Some(2));
        assert_eq!(p.io_read(&c, 0xDE20), Some(0x22));
        p.set_freeze(&c, true);
        assert!(!p.pulls_interrupts(), "one freeze at a time");
        assert_eq!(p.io_read(&c, 0xDE00), Some(0x56), "the button reads back");
        // Bit 2 of $DE01 disables the button.
        let mut p = port(&c);
        p.io_write(&c, 0xDE01, 0x04);
        p.set_freeze(&c, true);
        assert!(!p.pulls_interrupts());
        // 128 KB: the upper image, unless the flash is empty there.
        assert_eq!(banks(36, 16).roml[0], 8);
        let mut chips: Vec<_> = (0..8).map(|b| (b, 0x8000, vec![b as u8; BANK])).collect();
        chips.push((15, 0x8000, vec![0xFF; BANK]));
        let c = Cartridge::from_file("rr", &crt(36, &chips)).unwrap();
        assert_eq!(port(&c).roml(&c, 0x8000), Some(0));
    }

    /// A tiny freezer of our own: Freeze interrupts a running program, saves
    /// A and $02 in the cartridge's RAM, waits until $C6 is not 0 (the test
    /// pokes it) and lets the program go on.
    fn freezer_image(hardware: u16) -> Cartridge {
        let source = "
        * = $E000
nmi:    pha
        lda #$20                ; RAM at $DF00, still frozen
        sta $DE00
        pla
        sta $DF00
        lda $02
        sta $DF01
        lda #$00                ; ROM again
        sta $DE00
        jmp low - $6000         ; the same ROM at $8000: $E000 is about to go
low:    lda #$40                ; out of the freeze mode
        sta $DE00
        inc $0400
wait:   lda $C6
        beq wait
        jmp $0340
        * = $E100               ; the way back, runs in the C64's RAM at $0340
        lda #$20                ; RAM at $8000
        sta $DE00
        lda $9F01
        sta $0401
        lda $9F00
        pha
        lda #$04                ; cartridge off
        sta $DE00
        pla
        rti
        * = $E200               ; start of the test program, runs at $C000
        inc $02
        bne @skip
        inc $03
@skip:  jmp $C000
        * = $FFFA
        .word nmi, nmi, nmi
";
        let rom = firmware::assemble_builtin("freezer", source).window(0xE000, 0x2000);
        Cartridge::from_file("freezer", &crt(hardware, &[(0, 0x8000, rom)])).unwrap()
    }

    #[test]
    fn freeze_interrupts_a_program_and_lets_it_go_on() {
        for hardware in [1, 9, 36] {
            let cart = freezer_image(hardware);
            let back = cart.roml[0x100..0x140].to_vec();
            let game = cart.roml[0x200..0x300].to_vec();
            let mut m = Machine::new(Wiring::healthy(), Some(cart));
            m.run_frames(100);
            m.start_program(&[&[0x00, 0xC0][..], &game].concat(), 0xC000);
            // The cartridge switched itself off, as it does for a game.
            m.poke(0xDE00, 0x04);
            m.poke(0xC6, 0);
            m.poke(0x0400, 0);
            m.ram_mut()[0x340..0x380].copy_from_slice(&back);
            m.run_frames(3);
            let count = |m: &Machine| u16::from_le_bytes([m.ram(2), m.ram(3)]);
            let before = count(&m);
            m.run_frames(1);
            assert_ne!(count(&m), before, "the program runs");
            m.set_freeze(true);
            m.run_frames(2);
            m.set_freeze(false);
            let frozen = count(&m);
            m.run_frames(5);
            assert_eq!((count(&m), m.ram(0x400)), (frozen, 1), "type {hardware}");
            m.poke(0xC6, 1);
            m.run_frames(2);
            assert_ne!(count(&m), frozen, "type {hardware} goes on");
            assert_eq!(m.ram(0x401), frozen as u8, "saved in the cartridge");
            assert!((0xC000..0xC010).contains(&m.pc()));
        }
    }

    #[test]
    fn reset_button_starts_the_kernal_again() {
        let mut m = Machine::new(Wiring::healthy(), Some(freezer_image(1)));
        m.run_frames(100);
        let screen = m.screen_text();
        assert!(screen.iter().any(|l| l.contains("READY")));
        m.start_program(&[0x00, 0xC0, 0x4C, 0x00, 0xC0], 0xC000);
        m.poke(0x0400, 1);
        m.run_frames(1);
        m.reset();
        m.run_frames(100);
        assert_eq!(m.screen_text(), screen);
        assert!(!(0xC000..0xC003).contains(&m.pc()));
    }
}
