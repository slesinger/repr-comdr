//! The running machine: a real 6510 (the `mos6502` core) on a C64 bus whose
//! chips follow the board's state.
//!
//! The simulation decides at power-up which chips are alive (powered, not
//! dead) and which pins are stuck; that is the [`Wiring`]. The bus then
//! routes every CPU access through the PLA decode to the chip that answers.
//! A dead chip does not drive the data bus, so the CPU reads what is left on
//! it (open bus); a stuck data pin forces its bit. Symptoms are therefore not
//! scripted: a program (like the diagnostic cartridge) sees exactly the
//! hardware it runs on, and the logic probe sees the resulting bus activity.
//!
//! Simplifications (documented in docs/architecture.md): instruction-level
//! timing (the core counts cycles per instruction, the bus is sampled once per
//! instruction, not per half-cycle; [`BusCycles`] knows when its last access
//! happens), CIA timers A/B and registers without the clock (TOD), SID sound
//! from our own cycle by cycle model ([`crate::sid`]), open bus = last byte
//! the CPU saw on the bus.

use mos6502::cpu::CPU;
use mos6502::instruction::Nmos6502;
use mos6502::memory::Bus;

use std::sync::Arc;

use crate::cartridge::CartPort;
pub use crate::cartridge::Cartridge;
use crate::drive::{Drive, Pulls};
use crate::firmware::Firmware;
use crate::pla::{self, Lines, Target};
use crate::sid::{Sid, output::Output as SidOutput};
use crate::sim::LogicLevel;
use crate::tape::Datasette;
use crate::vic::{Vic, VicMem};

mod trace;
pub use trace::{Edges, Level, VicBus};

/// PAL timing: 63 cycles per line, 312 lines per frame.
pub const CYCLES_PER_LINE: u64 = 63;
pub const LINES_PER_FRAME: u64 = 312;
pub const CYCLES_PER_FRAME: u64 = CYCLES_PER_LINE * LINES_PER_FRAME;
/// How far back (in frames, 2 s) the logic probe looks for activity.
pub const PROBE_WINDOW_FRAMES: usize = 100;

/// Output picture: 320x200 display window with a 32/36 pixel border.
pub const FRAME_W: usize = 384;
pub const FRAME_H: usize = 272;
pub(crate) const BORDER_Y: usize = 36;
/// First frame line of the KERNAL typing area (text row 6, below READY.).
pub const TYPING_TOP: usize = BORDER_Y + 6 * 8;

/// The 16 VIC-II colours as sRGB. Values from Philip "Pepto" Timmermann's
/// measurements of a PAL VIC-II (www.pepto.de/projects/colorvic/); numbers
/// only, recorded in THIRD_PARTY.md.
pub const PALETTE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0xFF, 0xFF, 0xFF],
    [0x68, 0x37, 0x2B],
    [0x70, 0xA4, 0xB2],
    [0x6F, 0x3D, 0x86],
    [0x58, 0x8D, 0x43],
    [0x35, 0x28, 0x79],
    [0xB8, 0xC7, 0x6F],
    [0x6F, 0x4F, 0x25],
    [0x43, 0x39, 0x00],
    [0x9A, 0x67, 0x59],
    [0x44, 0x44, 0x44],
    [0x6C, 0x6C, 0x6C],
    [0x9A, 0xD2, 0x84],
    [0x6C, 0x5E, 0xB5],
    [0x95, 0x95, 0x95],
];

/// One memory chip's contribution to the data bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChipLink {
    /// Powered and not dead.
    pub alive: bool,
    /// Data bits this chip drives (e.g. $0F for the DRAM holding D0-D3).
    pub mask: u8,
    /// Bits whose output is stuck, and the level they are stuck at.
    pub stuck_mask: u8,
    pub stuck_val: u8,
    /// DRAM only: multiplexed address pins (A0-A7) stuck, and their level.
    /// A stuck pin forces that bit of both the row and the column address.
    pub addr_mask: u8,
    pub addr_val: u8,
    /// ROM only: address inputs (A0-A15 of the chip) stuck, and their level.
    pub line_mask: u16,
    pub line_val: u16,
}

impl ChipLink {
    pub const fn good(mask: u8) -> Self {
        ChipLink {
            alive: true,
            mask,
            stuck_mask: 0,
            stuck_val: 0,
            addr_mask: 0,
            addr_val: 0,
            line_mask: 0,
            line_val: 0,
        }
    }

    /// The ROM byte this chip really returns for offset `a` in its image.
    pub(crate) fn rom_offset(&self, a: usize) -> usize {
        (a & !usize::from(self.line_mask)) | usize::from(self.line_val & self.line_mask)
    }

    /// The cell this chip really accesses for CPU/VIC address `addr`.
    pub(crate) fn cell(&self, addr: u16) -> usize {
        let m = u16::from(self.addr_mask) * 0x101;
        let v = u16::from(self.addr_val) * 0x101;
        ((addr & !m) | (v & m)) as usize
    }

    pub(crate) fn apply_stuck(&self, v: u8) -> u8 {
        (v & !self.stuck_mask) | (self.stuck_val & self.stuck_mask)
    }
}

/// Health of every chip on the bus, decided by the simulation at power-up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wiring {
    pub pla: bool,
    pub vic: bool,
    pub sid: bool,
    pub cia1: bool,
    pub cia2: bool,
    /// DRAM chips; together their masks cover D0-D7.
    pub dram: Vec<ChipLink>,
    /// Colour RAM (1K x 4); on 250469 it sits inside the Super PLA.
    pub color_ram: ChipLink,
    /// BASIC+KERNAL ROM (U4 on 250469) and character ROM (U5).
    pub rom: ChipLink,
    pub char_rom: ChipLink,
    /// CPU pins stuck: address bits and data bits forced on every access.
    pub cpu_addr_stuck: (u16, u16),
    pub cpu_data_stuck: (u8, u8),
    /// Data bus lines held by a shorted output on another chip hanging on
    /// the bus (VIC-II, SID, CIA): forced on every CPU access and every
    /// VIC-II fetch until that chip is out of the circuit.
    pub bus_data_stuck: (u8, u8),
    /// Data legs of VIC-II, SID, CIA 1 and CIA 2 (in that order) that do
    /// not reach the bus (cold joint, broken trace): the chip never drives
    /// that bit (the CPU reads what the bus last held) and the chip's open
    /// NMOS input reads 1 on writes.
    pub io_data_open: [u8; 4],
    /// Port pins of CIA 1 and CIA 2 stuck (mask, value): PA in the low
    /// byte, PB in the high byte.
    pub cia_port_stuck: [(u16, u16); 2],
    /// Our test harness is plugged in: loopback plugs on the keyboard
    /// connector (CIA 1 PA0-7 <-> PB0-7) and the user port (CIA 2 PB0-3
    /// <-> PB4-7). Our own design, see rom/diag.s.
    pub harness: bool,
    /// The SID's filter capacitors (CAP1A/B, CAP2A/B) as the chip sees them.
    pub sid_filter: [crate::sid::FilterCap; 2],
    pub sid_model: crate::sid::Model,
    /// The open collector drivers between CIA 2 and the serial bus work
    /// (U22 on 250469); without them the C64 cannot pull any line low.
    pub serial: bool,
    /// The cassette port (CN3): the motor gets its supply when the program
    /// asks for it, always or never; the sense and read contacts reach the
    /// board.
    pub tape_motor: crate::sim::TapeMotor,
    pub tape_sense: bool,
    pub tape_read: bool,
}

impl Wiring {
    /// Everything working, 2 x 64Kx4 DRAM like on 250469.
    pub fn healthy() -> Self {
        Wiring {
            pla: true,
            vic: true,
            sid: true,
            cia1: true,
            cia2: true,
            dram: vec![ChipLink::good(0x0F), ChipLink::good(0xF0)],
            color_ram: ChipLink::good(0x0F),
            rom: ChipLink::good(0xFF),
            char_rom: ChipLink::good(0xFF),
            cpu_addr_stuck: (0, 0),
            cpu_data_stuck: (0, 0),
            bus_data_stuck: (0, 0),
            io_data_open: [0; 4],
            cia_port_stuck: [(0, 0); 2],
            harness: false,
            sid_filter: [crate::sid::FilterCap::NOMINAL; 2],
            sid_model: crate::sid::Model::default(),
            serial: true,
            tape_motor: crate::sim::TapeMotor::Ok,
            tape_sense: true,
            tape_read: true,
        }
    }
}

/// Bus signals the logic probe can look at while the machine runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Sig {
    // 0-15 address, 16-23 data
    Rw = 24,
    Casram,
    Kernal,
    Basic,
    Charom,
    Romh,
    Roml,
    Io,
    Cia1,
    Cia2,
    // Decoded from `Io` by address, see trace.rs.
    VicCs,
    SidCs,
    ColorCs,
    Io1,
    Io2,
    /// /CS of the BASIC+KERNAL ROM: U3 joins the two selects.
    RomCs,
    RamRw,
    /// /PC of the CIAs.
    Pc1,
    Pc2,
}

const ALL_SELECTS: [Sig; 9] = [
    Sig::Casram,
    Sig::Kernal,
    Sig::Basic,
    Sig::Charom,
    Sig::Romh,
    Sig::Roml,
    Sig::Io,
    Sig::Cia1,
    Sig::Cia2,
];

fn sig_for_net(net: &str) -> Option<u8> {
    let numbered = |prefix: char, max: u8| {
        net.strip_prefix(prefix)
            .and_then(|n| n.parse::<u8>().ok())
            .filter(|n| *n <= max)
    };
    if let Some(n) = numbered('A', 15) {
        return Some(n);
    }
    if let Some(n) = numbered('D', 7) {
        return Some(16 + n);
    }
    Some(match net {
        "RW" => Sig::Rw,
        // DRAM side of the series resistor R101: the same signal.
        "CASRAM" | "CASRAM_D" => Sig::Casram,
        "KERNAL_CS" => Sig::Kernal,
        "BASIC_CS" => Sig::Basic,
        "CHAROM_CS" => Sig::Charom,
        "ROMH" => Sig::Romh,
        "ROML" => Sig::Roml,
        "IO" => Sig::Io,
        "CIA1_CS" => Sig::Cia1,
        "CIA2_CS" => Sig::Cia2,
        "VIC_CS" => Sig::VicCs,
        "SID_CS" => Sig::SidCs,
        "COLOR_CS" => Sig::ColorCs,
        "IO1" => Sig::Io1,
        "IO2" => Sig::Io2,
        "ROM_CS" => Sig::RomCs,
        "RAM_RW" => Sig::RamRw,
        "CIA1_PC" => Sig::Pc1,
        "CIA2_PC" => Sig::Pc2,
        _ => return None,
    } as u8)
}

/// Which levels each signal showed during a time window.
#[derive(Debug, Clone, Copy, Default)]
struct Activity {
    driven: u64,
    low: u64,
    high: u64,
}

impl Activity {
    fn drive(&mut self, sig: u8, high: bool) {
        let bit = 1u64 << sig;
        self.driven |= bit;
        if high {
            self.high |= bit;
        } else {
            self.low |= bit;
        }
    }

    fn level(&self, sig: u8) -> LogicLevel {
        let bit = 1u64 << sig;
        match (
            self.driven & bit != 0,
            self.low & bit != 0,
            self.high & bit != 0,
        ) {
            (false, ..) => LogicLevel::Floating,
            (true, true, true) => LogicLevel::Pulsing,
            (true, false, true) => LogicLevel::High,
            _ => LogicLevel::Low,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct Timer {
    latch: u16,
    /// Counter value at `since` (cycle), and whether it counts.
    value: u16,
    since: u64,
    running: bool,
    one_shot: bool,
}

impl Timer {
    fn now(&self, cycles: u64) -> u16 {
        if !self.running {
            return self.value;
        }
        let elapsed = cycles.saturating_sub(self.since);
        let v = u64::from(self.value);
        if elapsed <= v {
            return (v - elapsed) as u16;
        }
        if self.one_shot {
            return self.latch;
        }
        let period = u64::from(self.latch) + 1;
        (u64::from(self.latch) - (elapsed - v - 1) % period) as u16
    }

    fn freeze(&mut self, cycles: u64) {
        self.value = self.now(cycles);
        self.since = cycles;
    }

    /// Bring the timer up to `cycles`; how often it ran through zero.
    fn advance(&mut self, cycles: u64) -> u64 {
        let elapsed = cycles.saturating_sub(self.since);
        let v = u64::from(self.value);
        if !self.running || elapsed <= v {
            return 0; // nothing happened: keep counting from `since`
        }
        let times = if self.one_shot {
            1
        } else {
            1 + (elapsed - v - 1) / (u64::from(self.latch) + 1)
        };
        self.freeze(cycles);
        self.running &= !self.one_shot;
        times
    }
}

/// MOS 6526: data registers, data direction, timers A/B with their
/// interrupts. No TOD, no serial register.
#[derive(Debug, Clone, Default)]
struct Cia {
    regs: [u8; 16],
    ta: Timer,
    tb: Timer,
    /// Interrupt flags (timer A bit 0, timer B bit 1) and which of them pull
    /// the /IRQ pin.
    flags: u8,
    mask: u8,
}

impl Cia {
    /// Timer B counts the underflows of timer A instead of clock cycles.
    fn cascaded(&self) -> bool {
        self.regs[0x0F] & 0x60 == 0x40
    }

    /// Let the timers catch up with the clock and raise their flags.
    fn sync(&mut self, cycles: u64) {
        let a = self.ta.advance(cycles);
        if a > 0 {
            self.flags |= 1;
            if !self.ta.running {
                self.regs[0x0E] &= !1;
            }
        }
        let b = if self.cascaded() {
            self.count_a(a)
        } else {
            self.tb.advance(cycles)
        };
        if b > 0 {
            self.flags |= 2;
            if self.tb.one_shot {
                self.regs[0x0F] &= !1;
            }
        }
    }

    /// Timer B in cascade: `a` more underflows of timer A.
    fn count_a(&mut self, a: u64) -> u64 {
        if self.regs[0x0F] & 1 == 0 || a == 0 {
            return 0;
        }
        let v = u64::from(self.tb.value);
        if a <= v {
            self.tb.value -= a as u16;
            return 0;
        }
        let period = u64::from(self.tb.latch) + 1;
        let over = if self.tb.one_shot { 0 } else { a - v - 1 };
        self.tb.value = (period - 1 - over % period) as u16;
        1 + over / period
    }

    /// The /IRQ pin is pulled low.
    fn irq(&self) -> bool {
        self.flags & self.mask != 0
    }

    /// What the CIA drives on its ports: outputs at their register value,
    /// inputs released (high through the pull-ups). PA low byte, PB high.
    fn driven(&self) -> u16 {
        let a = self.regs[0] | !self.regs[2];
        let b = self.regs[1] | !self.regs[3];
        u16::from(a) | (u16::from(b) << 8)
    }

    /// `ports` = the levels on the port pins (PA low byte, PB high byte).
    fn read(&mut self, reg: u8, cycles: u64, ports: u16) -> u8 {
        self.sync(cycles);
        match reg {
            0x00 => ports as u8,
            0x01 => (ports >> 8) as u8,
            0x04 => self.ta.now(cycles) as u8,
            0x05 => (self.ta.now(cycles) >> 8) as u8,
            0x06 => self.tb.now(cycles) as u8,
            0x07 => (self.tb.now(cycles) >> 8) as u8,
            0x0D => {
                // Reading tells which timers fired and clears the flags.
                let v = self.flags | (u8::from(self.irq()) << 7);
                self.flags = 0;
                v
            }
            r => self.regs[r as usize],
        }
    }

    fn write(&mut self, reg: u8, v: u8, cycles: u64) {
        self.sync(cycles);
        let (timer, lo) = match reg {
            0x0D => {
                if v & 0x80 != 0 {
                    self.mask |= v & 0x1F;
                } else {
                    self.mask &= !v;
                }
                return;
            }
            0x04 | 0x05 => (&mut self.ta, reg == 0x04),
            0x06 | 0x07 => (&mut self.tb, reg == 0x06),
            0x0E | 0x0F => {
                let t = if reg == 0x0E {
                    &mut self.ta
                } else {
                    &mut self.tb
                };
                t.freeze(cycles);
                if v & 0x10 != 0 {
                    t.value = t.latch;
                }
                t.running = v & 0x01 != 0;
                t.one_shot = v & 0x08 != 0;
                self.regs[reg as usize] = v & !0x10;
                if self.cascaded() {
                    self.tb.running = false; // not by the clock, see count_a
                }
                return;
            }
            r => {
                self.regs[r as usize] = v;
                return;
            }
        };
        timer.latch = if lo {
            (timer.latch & 0xFF00) | u16::from(v)
        } else {
            (timer.latch & 0x00FF) | (u16::from(v) << 8)
        };
        // Writing the high byte of a stopped timer loads it.
        if !lo && !timer.running {
            timer.value = timer.latch;
        }
    }
}

/// Deterministic noise for what a floating line reads as when the VIC-II
/// fetches it (dead RAM shows as garbage on the screen).
pub(crate) fn noise(addr: u32) -> u8 {
    let mut x = addr.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    (x >> 24) as u8
}

/// How an instruction uses the bus, cycle by cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BusCycles {
    /// Cycles without the penalties for branches and page crossings.
    len: u8,
    /// Bit n = cycle n (0 = opcode fetch) writes. The CPU can only be
    /// stopped on a read.
    writes: u8,
    /// Read-modify-write: the old value is written back first.
    rmw: bool,
}

impl BusCycles {
    /// From the opcode matrix of the NMOS 6502.
    fn of(op: u8) -> Self {
        // Columns of the opcode matrix: the low five bits.
        const LEN: [u8; 32] = [
            2, 6, 2, 8, 3, 3, 5, 5, 3, 2, 2, 2, 4, 4, 6, 6, //
            2, 5, 2, 8, 4, 4, 6, 6, 2, 4, 2, 7, 4, 4, 7, 7,
        ];
        let col = op & 0x1F;
        let len = match op {
            0x00 => 7,
            0x20 | 0x40 | 0x60 => 6,
            0x4C => 3,
            0x6C => 5,
            0x28 | 0x68 => 4,
            0x88 | 0xA8 | 0xC8 | 0xE8 => 2,
            // Stores never skip the page crossing cycle.
            0x91 => 6,
            0x99 | 0x9D => 5,
            // The $8x-$Bx rows only load and store.
            0x83 | 0xA3 => 6,
            0x93 => 6,
            0xB3 => 5,
            0x87 | 0xA7 => 3,
            0x97 | 0xB7 | 0x8E | 0x8F | 0xAE | 0xAF | 0xBB | 0xBE | 0xBF => 4,
            0x86 | 0xA6 => 3,
            0x96 | 0xB6 => 4,
            0x9B | 0x9C | 0x9E | 0x9F => 5,
            _ => LEN[usize::from(col)],
        };
        let row = op >> 5;
        let rmw = !matches!(row, 4 | 5)
            && matches!(
                col,
                0x03 | 0x06 | 0x07 | 0x0E | 0x0F | 0x13 | 0x16 | 0x17 | 0x1B | 0x1E | 0x1F
            );
        let store = row == 4
            && matches!(
                col,
                0x01 | 0x03..=0x07 | 0x0C..=0x0F | 0x11 | 0x13..=0x17 | 0x19 | 0x1B..=0x1F
            );
        let writes = match op {
            0x00 => 0b1_1100,
            0x20 => 0b1_1000,
            0x08 | 0x48 => 0b100,
            _ if rmw => 0b11 << (len - 2),
            _ if store => 1 << (len - 1),
            _ => 0,
        };
        BusCycles { len, writes, rmw }
    }
}

/// Where the CPU is inside the current step of the core.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The next read is an opcode.
    Fetch,
    Execute(BusCycles),
    /// The core has looked at the interrupt lines after an instruction.
    Polled,
    /// ... and any access after that is the entry into the handler.
    Interrupt,
}

/// Cycles from an interrupt to the first instruction of its handler.
const INTERRUPT_CYCLES: u8 = 7;
/// Those of them that push PC and status.
const INTERRUPT_WRITES: u8 = 0b1_1100;

/// Everything the CPU sees.
pub struct C64Bus {
    wiring: Wiring,
    fw: Arc<Firmware>,
    cart: Option<Cartridge>,
    /// What the cartridge's logic was last told.
    port: CartPort,
    ram: Vec<u8>,
    color: [u8; 1024],
    /// Pressed keys: bit r of `keys[c]` = key at keyboard column c, row r.
    keys: [u8; 8],
    /// RESTORE is held: it pulls /NMI, it is not in the matrix.
    restore: bool,
    /// Lines of CIA 1 the joysticks pull low (PA low byte, PB high byte).
    joysticks: u16,
    vic: Vic,
    sid: [u8; 32],
    /// The SID's sound generator, clocked along with the bus.
    sound: SidSound,
    cia1: Cia,
    cia2: Cia,
    /// The disk drive on the serial bus, if its cable is plugged in.
    drive: Option<Drive>,
    /// The datasette on the cassette port.
    deck: Option<Datasette>,
    port_ddr: u8,
    port_data: u8,
    /// Last byte on the data bus: what a read of an undriven bus returns.
    open_bus: u8,
    /// The cycle the bus is at. Set to the start of an instruction, then
    /// moved to its last access when its opcode is known.
    now: u64,
    step: Step,
    /// Cycles of the current instruction already spent, 0 = none fetched.
    planned: u8,
    activity: Activity,
    /// The oscilloscope's memory.
    trace: trace::Trace,
}

impl C64Bus {
    /// Levels on the port pins of CIA `n` (0 or 1): what it drives, pulled
    /// low by whatever the harness loops back (wired AND, like a keyboard
    /// matrix), then stuck pins.
    fn cia_ports(&self, n: usize) -> u16 {
        let cia = if n == 0 { &self.cia1 } else { &self.cia2 };
        let own = cia.driven();
        let mut lines = own;
        if self.wiring.harness {
            lines &= if n == 0 {
                // Keyboard connector loopback: PA x <-> PB x.
                own.rotate_left(8)
            } else {
                // User port loopback: PB0-3 <-> PB4-7.
                let b = own >> 8;
                let swapped = ((b & 0x0F) << 4) | ((b >> 4) & 0x0F);
                0x00FF | (swapped << 8)
            };
        }
        if n == 0 {
            lines &= !self.joysticks;
            // A pressed key connects column line PA c to row line PB r:
            // a column driven low pulls the row low (and vice versa).
            for (c, &rows) in self.keys.iter().enumerate() {
                for r in 0..8 {
                    if rows & (1 << r) != 0 {
                        let (pa, pb) = (1u16 << c, 1u16 << (8 + r));
                        if lines & pa == 0 || lines & pb == 0 {
                            lines &= !(pa | pb);
                        }
                    }
                }
            }
        }
        if n == 1 {
            // PA6 and PA7 watch CLK and DATA, whoever pulls them.
            let (c64, drive) = (self.serial_pulls(), self.drive_pulls());
            if c64.clk || drive.clk {
                lines &= !0x40;
            }
            if c64.data || drive.data {
                lines &= !0x80;
            }
        }
        let (mask, val) = self.wiring.cia_port_stuck[n];
        (lines & !mask) | (val & mask)
    }

    /// Serial lines the C64 pulls low: CIA 2 PA3 (ATN), PA4 (CLK) and PA5
    /// (DATA) through inverting open collector drivers.
    fn serial_pulls(&self) -> Pulls {
        if !(self.wiring.serial && self.wiring.cia2) {
            return Pulls::default();
        }
        let (mask, val) = self.wiring.cia_port_stuck[1];
        let out = self.cia2.regs[0] & self.cia2.regs[2];
        let out = (out & !(mask as u8)) | (val & mask) as u8;
        Pulls {
            atn: out & 0x08 != 0,
            clk: out & 0x10 != 0,
            data: out & 0x20 != 0,
        }
    }

    /// A key of the datasette pulls the sense line low.
    fn tape_sensed(&self) -> bool {
        self.wiring.tape_sense && self.deck.as_ref().is_some_and(Datasette::play)
    }

    /// The program holds the 6510's port bit P5 low: motor on.
    fn calls_tape_motor(&self) -> bool {
        self.port_ddr & !self.port_data & 0x20 != 0
    }

    /// The tape moves on; a falling edge sets CIA 1's /FLAG interrupt.
    fn play_tape(&mut self, cycles: u64) {
        use crate::sim::TapeMotor::*;
        let motor = match self.wiring.tape_motor {
            Ok => self.calls_tape_motor(),
            AlwaysOn => true,
            Dead => false,
        };
        if let Some(d) = &mut self.deck
            && d.step(cycles, motor)
            && self.wiring.tape_read
        {
            self.cia1.flags |= 0x10;
        }
    }

    fn drive_pulls(&self) -> Pulls {
        self.drive.as_ref().map(Drive::pulls).unwrap_or_default()
    }

    fn new(wiring: Wiring, cart: Option<Cartridge>, fw: Arc<Firmware>) -> Self {
        // DRAM powers up with a stripe pattern, like real 4164/41464s.
        let ram = (0..0x10000)
            .map(|a| if a & 0x40 == 0 { 0x00 } else { 0xFF })
            .collect();
        let sound = SidSound::new(wiring.sid_filter, wiring.sid_model);
        C64Bus {
            wiring,
            fw,
            port: CartPort::new(cart.as_ref()),
            cart,
            ram,
            color: [0; 1024],
            keys: [0; 8],
            restore: false,
            joysticks: 0,
            vic: Vic::new(),
            sid: [0; 32],
            sound,
            cia1: Cia::default(),
            cia2: Cia::default(),
            drive: None,
            deck: None,
            port_ddr: 0,
            port_data: 0,
            open_bus: 0xFF,
            now: 0,
            // The CPU starts with the reset vector, not with an opcode.
            step: Step::Interrupt,
            planned: 0,
            activity: Activity::default(),
            trace: trace::Trace::default(),
        }
    }

    fn lines(&self) -> Lines {
        // Port pins that are inputs are pulled up.
        let p = self.port_data | !self.port_ddr;
        Lines {
            loram: p & 1 != 0,
            hiram: p & 2 != 0,
            charen: p & 4 != 0,
            game: self.port.game,
            exrom: self.port.exrom,
        }
    }

    /// Bring the VIC-II up to and including cycle `to`.
    fn run_vic(&mut self, to: u64) {
        if !self.wiring.vic {
            return;
        }
        let (bank, ultimax) = (self.vic_bank(), self.lines().ultimax());
        // Not `vic_mem()`: the chip itself is borrowed mutably here.
        let mem = VicMem {
            wiring: &self.wiring,
            ram: &self.ram,
            color: &self.color,
            chargen: &self.fw.chargen,
            ultimax: self
                .cart
                .as_ref()
                .filter(|_| ultimax)
                .map(|c| (&self.port, c)),
            bank,
            cpu_data: self.open_bus,
        };
        self.vic.run(to, &mem);
    }

    fn vic_mem(&self) -> VicMem<'_> {
        let ultimax = self.lines().ultimax();
        VicMem {
            wiring: &self.wiring,
            ram: &self.ram,
            color: &self.color,
            chargen: &self.fw.chargen,
            ultimax: self
                .cart
                .as_ref()
                .filter(|_| ultimax)
                .map(|c| (&self.port, c)),
            bank: self.vic_bank(),
            cpu_data: self.open_bus,
        }
    }

    /// The 16 KB the VIC-II looks at: CIA 2 PA0 and PA1, inverted.
    fn vic_bank(&self) -> u16 {
        if self.wiring.cia2 {
            let pins = self.cia2.regs[0] | !self.cia2.regs[2];
            3 - u16::from(pins & 3)
        } else {
            0
        }
    }

    /// The first cycle from `t` on in which the CPU can read: the VIC-II
    /// stops it on bad lines and for sprite data.
    fn wait_for_bus(&mut self, mut t: u64) -> u64 {
        self.run_vic(t);
        while self.vic.ba_low() {
            t += 1;
            self.run_vic(t);
        }
        t
    }

    /// Spend cycles number `from..to` of an instruction after cycle `t`,
    /// those in `writes` without waiting. Returns the cycle of the last one.
    fn spend(&mut self, mut t: u64, from: u8, to: u8, writes: u8) -> u64 {
        for n in from..to {
            t += 1;
            if writes & (1 << n) == 0 {
                t = self.wait_for_bus(t);
            } else {
                self.run_vic(t);
            }
            self.trace.slot(n, t);
        }
        t
    }

    /// Spend what the core's step took beyond the planned cycles: penalties
    /// and the entry into an interrupt handler. `counted` is the core's own
    /// cycle count. Returns the first cycle of the next instruction.
    fn finish_step(&mut self, counted: u64) -> u64 {
        let mut t = self.now;
        // A jammed CPU fetches nothing, but the clock goes on.
        let missing = counted.saturating_sub(u64::from(self.planned)) as u8;
        if self.planned == 0 {
            t += u64::from(missing) - 1;
            self.run_vic(t);
        } else {
            t = self.spend(t, 0, missing, 0);
        }
        if self.step == Step::Interrupt {
            t = self.spend(t, 0, INTERRUPT_CYCLES, INTERRUPT_WRITES);
        }
        t + 1
    }

    /// Value of the RAM as the DRAM chips return it (CPU side).
    fn dram_read(&self, addr: u16) -> (u8, u8) {
        let mut v = 0u8;
        let mut driven = 0u8;
        for chip in &self.wiring.dram {
            if !chip.alive {
                continue;
            }
            v |= chip.apply_stuck(self.ram[chip.cell(addr)]) & chip.mask;
            driven |= chip.mask;
        }
        (v, driven)
    }

    fn dram_write(&mut self, addr: u16, val: u8) {
        for chip in &self.wiring.dram {
            if chip.alive {
                let stored = chip.apply_stuck(val);
                let cell = &mut self.ram[chip.cell(addr)];
                *cell = (*cell & !chip.mask) | (stored & chip.mask);
            }
        }
    }

    fn select(&mut self, active: Option<Sig>) {
        if !self.wiring.pla {
            return; // PLA outputs float
        }
        self.trace.select(active);
        for s in ALL_SELECTS {
            self.activity.drive(s as u8, Some(s) != active);
        }
    }

    fn record(&mut self, addr: u16, data: u8, driven: u8, write: bool) {
        for i in 0..16 {
            self.activity.drive(i, addr & (1 << i) != 0);
        }
        for i in 0..8 {
            if driven & (1 << i) != 0 {
                self.activity.drive(16 + i, data & (1 << i) != 0);
            }
        }
        self.activity.drive(Sig::Rw as u8, !write);
        self.record_selects(addr, write, self.trace.selected());
        self.trace.access(self.now, addr, data, driven, write);
    }

    /// Read through the PLA decode. Returns (value, bits actually driven).
    fn bus_read(&mut self, addr: u16) -> (u8, u8) {
        if !self.wiring.pla {
            return (0, 0);
        }
        let l = self.lines();
        let ultimax = l.ultimax();
        let romh = |s: &Self| s.cart.as_ref().and_then(|c| s.port.romh(c, addr));
        let roml = |s: &Self| s.cart.as_ref().and_then(|c| s.port.roml(c, addr));
        if ultimax {
            return match addr {
                0x0000..=0x0FFF => {
                    self.select(Some(Sig::Casram));
                    self.dram_read(addr)
                }
                0xD000..=0xDFFF => self.io_read(addr),
                0xE000..=0xFFFF => {
                    self.select(Some(Sig::Romh));
                    (romh(self).unwrap_or(0), 0xFF)
                }
                0x8000..=0x9FFF if roml(self).is_some() => {
                    self.select(Some(Sig::Roml));
                    (roml(self).unwrap_or(0), 0xFF)
                }
                _ => {
                    self.select(None);
                    (0, 0)
                }
            };
        }
        match pla::cpu_read_target(addr, l) {
            Target::Ram => {
                self.select(Some(Sig::Casram));
                self.dram_read(addr)
            }
            Target::RomL => {
                self.select(Some(Sig::Roml));
                roml(self).map_or((0, 0), |v| (v, 0xFF))
            }
            Target::RomH => {
                self.select(Some(Sig::Romh));
                romh(self).map_or((0, 0), |v| (v, 0xFF))
            }
            Target::BasicRom => {
                self.select(Some(Sig::Basic));
                Self::rom_byte(self.wiring.rom, &self.fw.basic, addr)
            }
            Target::KernalRom => {
                self.select(Some(Sig::Kernal));
                Self::rom_byte(self.wiring.rom, &self.fw.kernal, addr)
            }
            Target::CharRom => {
                self.select(Some(Sig::Charom));
                Self::rom_byte(self.wiring.char_rom, &self.fw.chargen, addr)
            }
            Target::Io => self.io_read(addr),
        }
    }

    fn rom_byte(chip: ChipLink, image: &[u8], addr: u16) -> (u8, u8) {
        if !chip.alive {
            return (0, 0);
        }
        let v = image[chip.rom_offset(addr as usize) & (image.len() - 1)];
        (chip.apply_stuck(v), 0xFF)
    }

    fn io_read(&mut self, addr: u16) -> (u8, u8) {
        let (v, driven) = self.io_read_chip(addr);
        // A leg that never reaches the bus leaves that bit undriven.
        let open = self.io_open(addr);
        (v, driven & !open)
    }

    /// Data bits of the I/O chip at `addr` whose leg is open.
    fn io_open(&self, addr: u16) -> u8 {
        let o = self.wiring.io_data_open;
        match addr {
            0xD000..=0xD3FF => o[0],
            0xD400..=0xD7FF => o[1],
            0xDC00..=0xDCFF => o[2],
            0xDD00..=0xDDFF => o[3],
            _ => 0,
        }
    }

    fn io_read_chip(&mut self, addr: u16) -> (u8, u8) {
        let w = self.wiring.clone();
        match addr {
            0xD000..=0xD3FF => {
                self.select(Some(Sig::Io));
                if !w.vic {
                    return (0, 0);
                }
                let v = self.vic.read((addr & 0x3F) as u8);
                (v, 0xFF)
            }
            0xD400..=0xD7FF => {
                self.select(Some(Sig::Io));
                if !w.sid {
                    return (0, 0);
                }
                self.sound.catch_up(self.now);
                (self.sound.synth.read((addr & 0x1F) as u8), 0xFF)
            }
            0xD800..=0xDBFF => {
                self.select(Some(Sig::Io));
                let c = w.color_ram;
                if !c.alive {
                    return (0, 0);
                }
                let v = c.apply_stuck(self.color[(addr & 0x3FF) as usize]) & 0x0F;
                (v, 0x0F) // upper nibble is not connected: open bus
            }
            0xDC00..=0xDCFF => {
                self.select(Some(Sig::Cia1));
                if !w.cia1 {
                    return (0, 0);
                }
                let ports = self.cia_ports(0);
                (self.cia1.read((addr & 0x0F) as u8, self.now, ports), 0xFF)
            }
            0xDD00..=0xDDFF => {
                self.select(Some(Sig::Cia2));
                if !w.cia2 {
                    return (0, 0);
                }
                let ports = self.cia_ports(1);
                (self.cia2.read((addr & 0x0F) as u8, self.now, ports), 0xFF)
            }
            _ => {
                self.select(Some(Sig::Io));
                let cart = self.cart.as_ref();
                let v = cart.and_then(|c| self.port.io_read(c, addr));
                v.map_or((0, 0), |v| (v, 0xFF))
            }
        }
    }

    fn bus_write(&mut self, addr: u16, val: u8) {
        if !self.wiring.pla {
            return;
        }
        let l = self.lines();
        let target = if l.ultimax() {
            match addr {
                0x0000..=0x0FFF => Some(Target::Ram),
                0x8000..=0x9FFF => Some(Target::RomL),
                0xD000..=0xDFFF => Some(Target::Io),
                _ => None,
            }
        } else {
            // Writes to ROM areas land in the RAM underneath, and in the RAM
            // a freezer has put there.
            match pla::cpu_read_target(addr, l) {
                Target::Io => Some(Target::Io),
                Target::RomL | Target::RomH => {
                    self.cart_write(addr, val);
                    Some(Target::Ram)
                }
                _ => Some(Target::Ram),
            }
        };
        match target {
            Some(Target::Ram) => {
                self.select(Some(Sig::Casram));
                self.dram_write(addr, val);
            }
            Some(Target::Io) => self.io_write(addr, val),
            Some(Target::RomL) => {
                self.select(Some(Sig::Roml));
                self.cart_write(addr, val);
            }
            _ => self.select(None),
        }
    }

    fn cart_write(&mut self, addr: u16, val: u8) {
        if let Some(c) = &self.cart {
            self.port.window_write(c, addr, val);
        }
    }

    /// The /RESET line goes low: the CPU's port, both CIAs, the SID, the
    /// cartridge and the drive start again. The VIC-II has no reset pin and
    /// the RAM keeps its contents.
    fn reset(&mut self) {
        self.port_ddr = 0;
        self.port_data = 0;
        self.cia1 = Cia::default();
        self.cia2 = Cia::default();
        self.sound.catch_up(self.now);
        for r in 0..0x19 {
            self.sid[usize::from(r)] = 0;
            self.sound.synth.write(r, 0);
        }
        self.port.reset(self.cart.as_ref());
        if let Some(d) = &mut self.drive {
            d.reset();
        }
    }

    fn io_write(&mut self, addr: u16, val: u8) {
        let now = self.now;
        let open = self.io_open(addr);
        let val = val | open;
        match addr {
            0xD000..=0xD3FF => {
                self.select(Some(Sig::Io));
                if self.wiring.vic {
                    self.vic.write((addr & 0x3F) as u8, val);
                }
            }
            0xD400..=0xD7FF => {
                self.select(Some(Sig::Io));
                if self.wiring.sid {
                    self.sid[(addr & 0x1F) as usize] = val;
                    self.sound.catch_up(self.now);
                    self.sound.synth.write((addr & 0x1F) as u8, val);
                }
            }
            0xD800..=0xDBFF => {
                self.select(Some(Sig::Io));
                let c = self.wiring.color_ram;
                if c.alive {
                    self.color[(addr & 0x3FF) as usize] = c.apply_stuck(val) & 0x0F;
                }
            }
            0xDC00..=0xDCFF => {
                self.select(Some(Sig::Cia1));
                if self.wiring.cia1 {
                    self.cia1.write((addr & 0x0F) as u8, val, now);
                }
            }
            0xDD00..=0xDDFF => {
                self.select(Some(Sig::Cia2));
                if self.wiring.cia2 {
                    self.cia2.write((addr & 0x0F) as u8, val, now);
                }
            }
            _ => {
                self.select(Some(Sig::Io));
                if let Some(c) = &self.cart {
                    self.port.io_write(c, addr, val);
                }
            }
        }
    }
}

impl Bus for C64Bus {
    /// CIA 1, the VIC-II and a freezer share the /IRQ line.
    fn irq_pending(&mut self) -> bool {
        self.step = Step::Polled;
        self.cia1.sync(self.now);
        let others = self.port.pulls_interrupts() || (self.wiring.cia1 && self.cia1.irq());
        self.trace_irq(others || (self.wiring.vic && self.vic.irq()));
        // The CPU looks at the line in the last but one cycle.
        others || (self.wiring.vic && self.vic.irq_by(self.now.saturating_sub(1)))
    }

    /// CIA 2, the RESTORE key and a freezer share the /NMI line.
    fn nmi_pending(&mut self) -> bool {
        self.step = Step::Polled;
        self.cia2.sync(self.now);
        let pulled =
            self.restore || self.port.pulls_interrupts() || (self.wiring.cia2 && self.cia2.irq());
        self.trace_nmi(pulled);
        pulled
    }

    fn get_byte(&mut self, address: u16) -> u8 {
        match self.step {
            Step::Fetch => {
                self.now = self.wait_for_bus(self.now);
                let op = self.cpu_read(address);
                let cycles = BusCycles::of(op);
                self.step = Step::Execute(cycles);
                self.planned = cycles.len;
                self.trace.plan(cycles.len, cycles.writes);
                self.now = self.spend(self.now, 1, cycles.len, cycles.writes);
                return op;
            }
            Step::Polled => self.step = Step::Interrupt,
            _ => {}
        }
        self.cpu_read(address)
    }

    fn set_byte(&mut self, address: u16, value: u8) {
        match self.step {
            Step::Execute(c) if c.rmw && address & 0xF000 == 0xD000 => {
                // INC $D019 and friends count on this first write.
                let old = self.open_bus;
                self.cpu_write(address, old);
            }
            Step::Polled => self.step = Step::Interrupt,
            _ => {}
        }
        self.cpu_write(address, value);
    }
}

impl C64Bus {
    fn cpu_read(&mut self, address: u16) -> u8 {
        self.port.watch(false);
        let (am, av) = self.wiring.cpu_addr_stuck;
        let addr = (address & !am) | (av & am);
        // The 6510 I/O port lives inside the CPU.
        let (val, driven) = match addr {
            0x0000 => (self.port_ddr, 0xFF),
            0x0001 => {
                // Pins set as inputs: bit 4 (cassette sense) pulled up
                // unless PLAY is down, others reflect the pull-ups on the
                // board.
                let pins = if self.tape_sensed() { 0xCF } else { 0xDF };
                (
                    (self.port_data & self.port_ddr) | (!self.port_ddr & pins),
                    0xFF,
                )
            }
            _ => self.bus_read(addr),
        };
        let val = (val & driven) | (self.open_bus & !driven);
        let (dm, dv) = self.wiring.cpu_data_stuck;
        let (bm, bv) = self.wiring.bus_data_stuck;
        // A line held by another chip: the board net shows it always, the
        // CPU only when the value really comes over the bus (its port
        // registers at $00/$01 are inside the chip).
        let on_bus = (val & !bm) | (bv & bm);
        let val = if addr <= 1 { val } else { on_bus };
        let val = (val & !dm) | (dv & dm);
        let seen = (on_bus & !dm) | (dv & dm);
        self.record(addr, seen, driven | dm | bm, false);
        self.open_bus = val;
        val
    }

    fn cpu_write(&mut self, address: u16, value: u8) {
        let (am, av) = self.wiring.cpu_addr_stuck;
        let addr = (address & !am) | (av & am);
        let (dm, dv) = self.wiring.cpu_data_stuck;
        let value = (value & !dm) | (dv & dm);
        match addr {
            0x0000 => self.port_ddr = value,
            0x0001 => self.port_data = value,
            _ => {}
        }
        // Like the real 6510, the port addresses also reach the bus (RAM).
        let (bm, bv) = self.wiring.bus_data_stuck;
        let value = (value & !bm) | (bv & bm);
        self.bus_write(addr, value);
        self.record(addr, value, 0xFF, true);
        self.open_bus = value;
        self.port.watch(true);
    }
}

/// A decoded picture: `rgba` is FRAME_W x FRAME_H x 4 bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// CPU + bus. Created by the simulation at power-up.
pub struct Machine {
    cpu: CPU<C64Bus, Nmos6502>,
    /// Bus activity of the last complete frames, newest last. A logic probe
    /// stretches short pulses so the eye catches them; we look back
    /// [`PROBE_WINDOW_FRAMES`].
    history: std::collections::VecDeque<Activity>,
    frame_start: u64,
}

/// The SID's sound generator and the samples it has rendered. Lives on the
/// bus so a read of OSC3/ENV3 sees the chip at the cycle of the read.
struct SidSound {
    synth: Sid,
    /// The board's audio path behind it.
    output: SidOutput,
    /// Cycle the synth has been clocked up to.
    synth_cycle: u64,
    /// Cycle of the next audio sample (fractional).
    next_sample: f64,
    /// Rendered sound, at most [`AUDIO_BUFFER`] samples, oldest first.
    audio: std::collections::VecDeque<f32>,
    /// The last [`RECENT_AUDIO`] samples, kept for the oscilloscope.
    recent: std::collections::VecDeque<f32>,
}

impl SidSound {
    fn new(caps: [crate::sid::FilterCap; 2], model: crate::sid::Model) -> Self {
        let mut synth = Sid::new();
        synth.set_model(model);
        synth.set_filter_caps(caps);
        SidSound {
            synth,
            output: SidOutput::new(f64::from(AUDIO_RATE)),
            synth_cycle: 0,
            next_sample: 0.0,
            audio: std::collections::VecDeque::new(),
            recent: std::collections::VecDeque::new(),
        }
    }

    /// Clock the synth up to cycle `to`, taking the samples due before it.
    fn catch_up(&mut self, to: u64) {
        let step = crate::sid::PAL_CLOCK_HZ / f64::from(AUDIO_RATE);
        while self.next_sample < to as f64 {
            let at = self.next_sample as u64;
            self.advance(at);
            let sample = self.output.sample(self.next_sample - at as f64);
            self.audio.push_back(sample);
            if self.recent.len() == RECENT_AUDIO {
                self.recent.pop_front();
            }
            self.recent.push_back(sample);
            self.next_sample += step;
        }
        self.advance(to);
        let excess = self.audio.len().saturating_sub(AUDIO_BUFFER);
        self.audio.drain(..excess);
    }

    fn advance(&mut self, to: u64) {
        if to > self.synth_cycle {
            self.synth
                .run((to - self.synth_cycle) as u32, &mut self.output);
            self.synth_cycle = to;
        }
    }
}

/// Samples the oscilloscope can look back on (100 ms).
const RECENT_AUDIO: usize = AUDIO_RATE as usize / 10;

/// Sample rate of [`Machine::take_audio`].
pub const AUDIO_RATE: u32 = 44_100;
/// Sound kept for the player when nobody takes it (half a second).
const AUDIO_BUFFER: usize = AUDIO_RATE as usize / 2;

impl Machine {
    /// A machine with our open firmware in its ROMs.
    pub fn new(wiring: Wiring, cart: Option<Cartridge>) -> Self {
        Self::with_firmware(wiring, cart, Firmware::open())
    }

    pub fn with_firmware(wiring: Wiring, cart: Option<Cartridge>, fw: Arc<Firmware>) -> Self {
        let mut cpu = CPU::new(C64Bus::new(wiring, cart, fw), Nmos6502);
        cpu.reset();
        Machine {
            cpu,
            history: std::collections::VecDeque::new(),
            frame_start: 0,
        }
    }

    pub fn cycles(&self) -> u64 {
        self.cpu.cycles
    }

    pub fn wiring(&self) -> &Wiring {
        &self.cpu.memory.wiring
    }

    /// Run for at least `cycles` clock cycles (whole instructions).
    pub fn run(&mut self, cycles: u64) {
        let end = self.cpu.cycles + cycles;
        while self.cpu.cycles < end {
            let before = self.cpu.cycles;
            let bus = &mut self.cpu.memory;
            bus.now = before;
            bus.step = Step::Fetch;
            bus.planned = 0;
            self.cpu.single_step();
            // Defensive: never spin without time passing.
            let counted = (self.cpu.cycles - before).max(1);
            self.cpu.cycles = self.cpu.memory.finish_step(counted);
            let bus = &mut self.cpu.memory;
            let pulls = bus.serial_pulls();
            if let Some(d) = &mut bus.drive {
                d.step(self.cpu.cycles - before, pulls);
            }
            bus.play_tape(self.cpu.cycles - before);
            bus.sample_lines(self.cpu.cycles);
            if self.cpu.cycles - self.frame_start >= CYCLES_PER_FRAME {
                self.frame_start += CYCLES_PER_FRAME;
                self.end_frame();
            }
        }
    }

    pub fn run_frames(&mut self, frames: u64) {
        self.run(frames * CYCLES_PER_FRAME);
    }

    /// Sound rendered since the last call, mono, [`AUDIO_RATE`] Hz, -1..1.
    /// The SID behind a healthy audio path: whether it reaches the A/V
    /// socket is the simulation's call.
    pub fn take_audio(&mut self) -> Vec<f32> {
        self.cpu.memory.sound.audio.drain(..).collect()
    }

    /// The last 100 ms of SID output, oldest first, without taking it.
    pub fn recent_audio(&self) -> Vec<f32> {
        self.cpu.memory.sound.recent.iter().copied().collect()
    }

    /// Render the SID up to the start of the current frame.
    fn render_audio(&mut self) {
        let start = self.frame_start;
        self.cpu.memory.sound.catch_up(start);
    }

    fn end_frame(&mut self) {
        self.render_audio();
        let bus = &mut self.cpu.memory;
        let mut a = std::mem::take(&mut bus.activity);
        if bus.wiring.vic {
            // The VIC-II fetches from memory every cycle: the data bus and
            // the DRAM strobes toggle even when the CPU is lost.
            // A line held by a shorted pin stays at that level.
            let (bm, bv) = bus.wiring.bus_data_stuck;
            let (cm, cv) = bus.wiring.cpu_data_stuck;
            let (held, level) = (bm | cm, (bv & bm) | (cv & cm));
            for b in 0..8u8 {
                if !bus.wiring.pla {
                    break;
                }
                if held & (1 << b) != 0 {
                    a.drive(16 + b, level & (1 << b) != 0);
                } else {
                    a.drive(16 + b, true);
                    a.drive(16 + b, false);
                }
            }
            if bus.wiring.pla {
                a.drive(Sig::Casram as u8, true);
                a.drive(Sig::Casram as u8, false);
                if bus.vic_bus().shows_char_rom() {
                    a.drive(Sig::Charom as u8, false);
                    a.drive(Sig::Charom as u8, true);
                }
            }
        }
        bus.trace.end_frame();
        if self.history.len() == PROBE_WINDOW_FRAMES {
            self.history.pop_front();
        }
        self.history.push_back(a);
    }

    /// What a logic probe shows on a bus net, if the bus model knows it.
    pub fn probe(&self, net: &str) -> Option<LogicLevel> {
        if self.history.is_empty() {
            return None; // nothing seen yet
        }
        let all = self
            .history
            .iter()
            .fold(Activity::default(), |a, b| Activity {
                driven: a.driven | b.driven,
                low: a.low | b.low,
                high: a.high | b.high,
            });
        sig_for_net(net)
            .map(|s| all.level(s))
            .or_else(|| self.probe_line(net))
    }

    /// RAM content as stored in the chips (debugging and tests).
    pub fn ram(&self, addr: u16) -> u8 {
        self.cpu.memory.ram[addr as usize]
    }

    #[cfg(test)]
    pub(crate) fn ram_mut(&mut self) -> &mut [u8] {
        &mut self.cpu.memory.ram
    }

    /// Write as the CPU would, for tests.
    #[cfg(test)]
    pub(crate) fn poke(&mut self, addr: u16, val: u8) {
        self.cpu.memory.bus_write(addr, val);
    }

    /// Put a program file (load address first) into RAM and run it at
    /// `entry`: what LOAD and SYS do, for tests without the player's BASIC.
    #[cfg(test)]
    pub(crate) fn start_program(&mut self, prg: &[u8], entry: u16) {
        let at = usize::from(u16::from_le_bytes([prg[0], prg[1]]));
        self.ram_mut()[at..at + prg.len() - 2].copy_from_slice(&prg[2..]);
        self.cpu.registers.program_counter = entry;
    }

    /// Press (`down`) or release the key at keyboard matrix `column`, `row`.
    pub fn set_key(&mut self, column: usize, row: usize, down: bool) {
        self.cpu.memory.trace.dirty = true;
        let bit = 1u8 << (row & 7);
        let k = &mut self.cpu.memory.keys[column & 7];
        if down {
            *k |= bit;
        } else {
            *k &= !bit;
        }
    }

    /// The disk drive on the serial port: plug it in, pull it out, look.
    pub fn drive_mut(&mut self) -> &mut Option<Drive> {
        &mut self.cpu.memory.drive
    }

    pub fn drive(&self) -> Option<&Drive> {
        self.cpu.memory.drive.as_ref()
    }

    /// The datasette on the cassette port: plug it in, pull it out, look.
    pub fn deck_mut(&mut self) -> &mut Option<Datasette> {
        &mut self.cpu.memory.deck
    }

    pub fn deck(&self) -> Option<&Datasette> {
        self.cpu.memory.deck.as_ref()
    }

    /// The program wants the datasette's motor on.
    pub fn calls_tape_motor(&self) -> bool {
        self.cpu.memory.calls_tape_motor()
    }

    /// Joystick switches closed in control port 1 (CIA 1 port B) or 2 (port
    /// A), up to fire from bit 0.
    pub fn set_joystick(&mut self, port: u8, bits: u8) {
        let bus = &mut self.cpu.memory;
        let shift = if port == 1 { 8 } else { 0 };
        bus.joysticks = (bus.joysticks & !(0x1F << shift)) | (u16::from(bits & 0x1F) << shift);
        bus.trace.dirty = true;
    }

    /// Hold or let go of RESTORE.
    pub fn set_restore(&mut self, down: bool) {
        self.cpu.memory.restore = down;
        self.cpu.memory.trace.dirty = true;
    }

    /// Hold or let go of the Freeze button on the cartridge.
    pub fn set_freeze(&mut self, down: bool) {
        let bus = &mut self.cpu.memory;
        if let Some(c) = &bus.cart {
            bus.port.set_freeze(c, down);
        }
    }

    /// Pull the /RESET line, as a cartridge's Reset button does.
    pub fn reset(&mut self) {
        self.cpu.memory.now = self.cpu.cycles;
        self.cpu.memory.reset();
        self.cpu.memory.step = Step::Interrupt;
        self.cpu.reset();
    }

    /// Colour RAM nibble at `index` (0-1023), as stored.
    pub fn color_ram(&self, index: usize) -> u8 {
        self.cpu.memory.color[index & 0x3FF]
    }

    pub fn vic_reg(&self, reg: u8) -> u8 {
        self.cpu.memory.vic.reg(reg)
    }

    pub fn pc(&self) -> u16 {
        self.cpu.registers.program_counter
    }

    fn screen_base(&self) -> u16 {
        u16::from(self.vic_reg(0x18) >> 4) * 0x400
    }

    fn display_on(&self) -> bool {
        self.cpu.memory.wiring.vic && self.vic_reg(0x11) & 0x10 != 0
    }

    /// The 25 text lines as the VIC-II would fetch them, decoded from screen
    /// codes to ASCII ('?' for codes without an ASCII equivalent). Empty
    /// when the display is off.
    pub fn screen_text(&self) -> Vec<String> {
        if !self.display_on() {
            return Vec::new();
        }
        let base = self.screen_base();
        let mem = self.cpu.memory.vic_mem();
        (0..25)
            .map(|row| {
                (0..40)
                    .map(|col| screen_char(mem.read(base + row * 40 + col)))
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect()
    }

    pub fn border_color(&self) -> u8 {
        self.vic_reg(0x20) & 0x0F
    }

    /// The last complete picture the VIC-II has drawn.
    pub fn frame(&self) -> Frame {
        let picture = self.cpu.memory.vic.picture();
        let rgba = picture
            .iter()
            .flat_map(|&c| {
                let [r, g, b] = PALETTE[usize::from(c & 0x0F)];
                [r, g, b, 0xFF]
            })
            .collect();
        Frame {
            width: FRAME_W,
            height: FRAME_H,
            rgba,
        }
    }
}

/// ASCII for a screen code of the upper case set.
fn screen_char(code: u8) -> char {
    match code & 0x7F {
        0 => '@',
        c @ 1..=26 => (b'A' + c - 1) as char,
        27 => '[',
        29 => ']',
        c @ 32..=63 => c as char,
        _ => '?',
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bus_cycles_agree_with_the_cpu_core() {
        use mos6502::Variant;
        for op in 0..=255u8 {
            if let Some((instr, mode)) = Nmos6502::decode(op) {
                let c = BusCycles::of(op);
                assert_eq!(c.len, instr.base_cycles(mode), "opcode {op:02X}");
            }
        }
    }

    fn diag(wiring: Wiring) -> Machine {
        Machine::new(wiring, Some(Cartridge::diagnostic()))
    }

    fn row(m: &Machine, r: usize) -> String {
        m.screen_text().get(r).cloned().unwrap_or_default()
    }

    #[test]
    fn diagnostic_cart_plays_the_sound_test() {
        let mut m = diag(Wiring::healthy());
        m.run_frames(275); // the second pass is in its sound test
        let a = m.take_audio();
        assert!(
            a.len() >= AUDIO_BUFFER - AUDIO_RATE as usize / 50,
            "{}",
            a.len()
        );
        let loud = a.iter().filter(|x| x.abs() > 0.05).count();
        assert!(loud > a.len() / 4, "{loud} of {} samples audible", a.len());
        assert!(m.take_audio().is_empty(), "taken");

        let mut dead = diag(Wiring {
            sid: false,
            ..Wiring::healthy()
        });
        dead.run_frames(275);
        assert!(
            dead.take_audio().iter().all(|x| *x == 0.0),
            "dead SID is silent"
        );
    }

    #[test]
    fn sid_test_cart_marks_each_step_and_plays() {
        let mut m = Machine::new(Wiring::healthy(), Some(Cartridge::sid_test()));
        m.run_frames(10);
        let text = m.screen_text();
        assert!(text[0].contains("SID TEST CARTRIDGE"), "{text:#?}");
        assert!(text[14].contains("VOICE 3  NOISE"), "{text:#?}");
        // One step is ~0.8 s: after 3 s it plays step 3 (voice 1 noise).
        m.run_frames(140);
        let white = |m: &Machine, row: usize| m.color_ram(row * 40 + 1) & 0x0F == 1;
        let lit: Vec<usize> = (3..=15).filter(|r| white(&m, *r)).collect();
        assert_eq!(lit.len(), 1, "{lit:?}");
        let a = m.take_audio();
        assert!(a.iter().filter(|x| x.abs() > 0.05).count() > 1000);
    }

    #[test]
    fn sid_test_cart_filter_sweep_needs_the_filter_caps() {
        use crate::sid::FilterCap;
        // The sweep: the low pass opens from ~30 Hz to ~1.5 kHz and closes
        // again, so the brightness (RMS of the sample-to-sample change over
        // the RMS level) in 50 ms windows rises and falls. Returns the RMS
        // level and the max/min brightness ratio.
        let sweep = |caps: [FilterCap; 2]| {
            let mut m = Machine::new(
                Wiring {
                    sid_filter: caps,
                    ..Wiring::healthy()
                },
                Some(Cartridge::sid_test()),
            );
            let lit = |m: &Machine| m.color_ram(16 * 40 + 1) & 0x0F == 1;
            let mut frames = 0;
            while !lit(&m) {
                m.run_frames(1);
                frames += 1;
                assert!(frames < 900, "filter step never started");
            }
            m.take_audio();
            let mut a = Vec::new();
            for _ in 0..4 {
                // The step lasts ~85 frames; the buffer holds 0.5 s.
                m.run_frames(20);
                a.extend(m.take_audio());
            }
            let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
            let bright: Vec<f32> = a
                .chunks(AUDIO_RATE as usize / 20)
                .map(|w| {
                    let d: Vec<f32> = w.windows(2).map(|p| p[1] - p[0]).collect();
                    rms(&d) / rms(w).max(1e-6)
                })
                .collect();
            let max = bright.iter().copied().fold(0.0, f32::max);
            let min = bright.iter().copied().fold(f32::MAX, f32::min);
            (rms(&a), max / min.max(1e-6))
        };
        let (good_rms, good) = sweep([FilterCap::NOMINAL; 2]);
        let (open_rms, open) = sweep([FilterCap::STRAY; 2]);
        let (short_rms, _) = sweep([FilterCap::NOMINAL, FilterCap::Shorted]);
        assert!(good_rms > 0.02, "good sweep audible: {good_rms}");
        assert!(open_rms > 0.02, "open caps still buzz: {open_rms}");
        assert!(
            good > 3.0 && open < 1.5,
            "sweep moves the sound: {good} vs {open}"
        );
        assert!(
            short_rms < good_rms * 0.3,
            "shorted C71: {short_rms} vs {good_rms}"
        );
    }

    #[test]
    fn harness_loopback_test() {
        let run = |w: Wiring| {
            let mut m = diag(w);
            m.run_frames(150);
            (row(&m, 19), row(&m, 20))
        };
        let (kb, up) = run(Wiring::healthy());
        assert!(
            kb.ends_with("NO HARNESS") && up.ends_with("NO HARNESS"),
            "{kb:?} {up:?}"
        );
        let (kb, up) = run(Wiring {
            harness: true,
            ..Wiring::healthy()
        });
        assert!(kb.ends_with(" OK") && up.ends_with(" OK"), "{kb:?} {up:?}");
        let (kb, up) = run(Wiring {
            harness: true,
            cia_port_stuck: [(1 << 11, 0), (1 << 9, 1 << 9)], // CIA1 PB3 low, CIA2 PB1 high
            ..Wiring::healthy()
        });
        assert!(kb.contains("BAD ....3..."), "{kb:?}");
        assert!(up.contains("BAD"), "{up:?}");
    }

    #[test]
    fn diagnostic_cart_reads_back_osc3_and_env3() {
        let mut dead = diag(Wiring {
            sid: false,
            ..Wiring::healthy()
        });
        dead.run_frames(150);
        assert!(row(&dead, 10).ends_with("BAD"), "{:#?}", dead.screen_text());
        assert_eq!(dead.border_color(), 2, "a fault turns the border red");
    }

    #[test]
    fn osc3_and_env3_follow_voice_3_between_frames() {
        let mut m = Machine::new(Wiring::healthy(), None);
        let bus = &mut m.cpu.memory;
        bus.now = 1000;
        bus.io_write(0xD40E, 0xFF);
        bus.io_write(0xD40F, 0xFF);
        bus.io_write(0xD413, 0x00); // attack 2 ms
        bus.io_write(0xD414, 0xF0);
        bus.io_write(0xD412, 0x21); // sawtooth, gate on
        let a = bus.io_read(0xD41B).0;
        bus.now += 4;
        let b = bus.io_read(0xD41B).0;
        assert_ne!(a, b, "OSC3 moves within one frame");
        bus.now += 3000;
        assert_eq!(bus.io_read(0xD41C).0, 0xFF, "ENV3 after the attack");
        bus.io_write(0xD412, 0x28); // test bit
        bus.now += 4;
        assert_eq!(bus.io_read(0xD41B).0, 0, "test bit holds OSC3 at 0");
        assert_eq!(bus.io_read(0xD419).0, 0xFF, "POTX without paddles");
    }

    #[test]
    fn diagnostic_rom_assembles_with_vectors_and_font() {
        let c = Cartridge::diagnostic();
        assert_eq!(c.romh.len(), 0x2000);
        let reset = u16::from_le_bytes([c.romh[0x1FFC], c.romh[0x1FFD]]);
        assert_eq!(reset, 0xE000);
        // 'A' (screen code 1) is in the font at $F008.
        assert_ne!(&c.romh[0x1008..0x1010], &[0; 8]);
        let crt = c.to_crt();
        assert_eq!(&crt[..16], b"C64 CARTRIDGE   ");
        assert_eq!(
            (crt[0x18], crt[0x19]),
            (1, 0),
            "Ultimax: EXROM high, GAME low"
        );
        assert_eq!(&crt[0x40..0x44], b"CHIP");
        assert_eq!(crt.len(), 0x40 + 0x10 + 0x2000);
    }

    #[test]
    fn healthy_machine_passes_every_test() {
        let mut m = diag(Wiring::healthy());
        m.run_frames(150);
        let text = m.screen_text();
        assert!(row(&m, 0).contains("DIAGNOSTIC CARTRIDGE"), "{text:#?}");
        for r in 3..=10 {
            assert!(row(&m, r).ends_with("OK"), "row {r}: {text:#?}");
        }
        assert!(row(&m, 11).starts_with(" PASS 00"), "{text:#?}");
        assert_ne!(row(&m, 11), " PASS 0000", "{text:#?}");
        assert_eq!(m.border_color(), 11);
        // The bus is alive: address lines toggle, ROMH is selected.
        assert_eq!(m.probe("A0"), Some(LogicLevel::Pulsing));
        assert_eq!(m.probe("ROMH"), Some(LogicLevel::Pulsing));
        assert_eq!(m.probe("KERNAL_CS"), Some(LogicLevel::High));
        let f = m.frame();
        assert_eq!(f.rgba.len(), FRAME_W * FRAME_H * 4);
    }

    #[test]
    fn stuck_data_bit_flashes_the_bit_number() {
        let mut w = Wiring::healthy();
        w.dram[1].stuck_mask = 0x80; // D7 on the high nibble chip
        w.dram[1].stuck_val = 0x00;
        let mut m = diag(w);
        m.run_frames(5);
        assert!(m.screen_text().is_empty(), "display switched off");
        // Count white flashes over a few seconds, sampled each frame.
        let (mut flashes, mut was_white) = (0, false);
        for _ in 0..250 {
            m.run_frames(1);
            let white = m.border_color() == 1;
            if white && !was_white {
                flashes += 1;
            }
            was_white = white;
        }
        // 8 flashes per group (bit 7), a group takes well under 250 frames.
        assert!((8..=16).contains(&flashes), "flashes {flashes}");
    }

    #[test]
    fn dead_cia2_is_reported() {
        let mut w = Wiring::healthy();
        w.cia2 = false;
        let mut m = diag(w);
        m.run_frames(150);
        assert!(row(&m, 8).ends_with("OK"), "{:#?}", m.screen_text());
        assert!(row(&m, 9).ends_with("BAD"), "{:#?}", m.screen_text());
        assert_eq!(m.border_color(), 2);
        assert_eq!(m.probe("CIA2_CS"), Some(LogicLevel::Pulsing));
    }

    #[test]
    fn bad_color_ram_bit_is_reported() {
        let mut w = Wiring::healthy();
        w.color_ram.stuck_mask = 0x04;
        w.color_ram.stuck_val = 0x04;
        let mut m = diag(w);
        m.run_frames(150);
        assert!(
            row(&m, 7).ends_with("BAD .....2.."),
            "{:#?}",
            m.screen_text()
        );
        assert!(row(&m, 6).ends_with("OK"), "{:#?}", m.screen_text());
    }

    #[test]
    fn dead_pla_cpu_reads_garbage_selects_float() {
        let mut w = Wiring::healthy();
        w.pla = false;
        let mut m = diag(w);
        m.run_frames(10);
        assert_eq!(m.probe("ROMH"), Some(LogicLevel::Floating));
        assert_eq!(m.probe("KERNAL_CS"), Some(LogicLevel::Floating));
        assert!(m.screen_text().iter().all(|l| !l.contains("DIAGNOSTIC")));
    }

    #[test]
    fn garbage_on_the_bus_never_panics() {
        // Every opcode, documented or not, from an all-open bus.
        for fill in [0x02u8, 0x12, 0x8B, 0xFF] {
            let mut w = Wiring::healthy();
            w.pla = false;
            w.cpu_data_stuck = (0xFF, fill);
            let mut m = diag(w);
            m.run(20_000);
        }
    }

    /// Every pulse on the tape is one /FLAG interrupt request of CIA 1.
    #[test]
    fn tape_pulses_reach_the_flag_pin() {
        #[rustfmt::skip]
        let prg = [
            0x00, 0xC0,             // * = $C000
            0x78,                   // sei
            0xA9, 0x17, 0x85, 0x01, // motor on
            0xAD, 0x0D, 0xDC,       // wait: lda $DC0D
            0x29, 0x10,             // and #$10
            0xF0, 0xF9,             // beq wait
            0xE6, 0x02,             // inc $02
            0xD0, 0xF5,             // bne wait
            0xE6, 0x03,             // inc $03
            0x4C, 0x05, 0xC0,       // jmp wait
        ];
        for (read, expected) in [(true, 1000), (false, 0)] {
            let wiring = Wiring {
                tape_read: read,
                ..Wiring::healthy()
            };
            let mut m = Machine::new(wiring, None);
            m.run_frames(100);
            let mut deck = Datasette::new(crate::disk_tools::tape());
            deck.set_play(true);
            *m.deck_mut() = Some(deck);
            m.ram_mut()[2..4].fill(0);
            m.start_program(&prg, 0xC000);
            m.run(384 * 1000 + 100);
            let count = u16::from_le_bytes([m.ram(2), m.ram(3)]);
            assert_eq!(count, expected);
        }
    }

    /// A stand-in for the original ROMs that uses the hardware the way the
    /// C64's KERNAL does: a 60 Hz interrupt from CIA 1 timer A, the raster
    /// compare flag, RESTORE on /NMI, and a jump into the BASIC ROM.
    /// Counters: $02 IRQs, $03 NMIs, $04 raster flag, $05 one-shot, $06 BASIC.
    fn irq_firmware() -> Firmware {
        let kernal = "
        * = $E000
reset:  sei
        ldx #$FF
        txs
        lda #0
        sta $02
        sta $03
        sta $05
        lda #$1B                ; screen on, compare line 311 -> $D011 bit 7
        ora #$80
        sta $D011
        lda #$37
        sta $D012
        lda #$01
        sta $D019
@high:  lda $D011               ; lines 256-311
        bpl @high
@low:   lda $D011               ; back at the top
        bmi @low
        lda $D019
        and #$01
        sta $04
        lda #$08                ; timer B one-shot, polled like the serial bus
        sta $DC06
        lda #$00
        sta $DC07
        lda #$19
        sta $DC0F
@shot:  lda $DC0D
        and #$02
        beq @shot
        inc $05
        lda #$25                ; 16421 cycles: PAL 60 Hz
        sta $DC04
        lda #$40
        sta $DC05
        lda #$81
        sta $DC0D
        lda #$11
        sta $DC0E
        jmp ($A000)
irq:    pha
        lda $DC0D
        inc $02
        pla
        rti
nmi:    inc $03
        rti
        * = $FFFA
        .word nmi, reset, irq
";
        let basic = "
        * = $A000
        .word start
start:  lda #$42
        sta $06
        cli
loop:   jmp loop
";
        let rom =
            |src: &str, at: u16| crate::firmware::assemble_builtin("test", src).window(at, 0x2000);
        Firmware::from_images(&rom(basic, 0xA000), &rom(kernal, 0xE000), &[]).unwrap()
    }

    #[test]
    fn own_roms_get_their_interrupts() {
        let fw = Arc::new(irq_firmware());
        let mut m = Machine::with_firmware(Wiring::healthy(), None, fw.clone());
        m.run_frames(10);
        assert_eq!(m.ram(0x06), 0x42, "KERNAL jumped into BASIC");
        assert_eq!(
            (m.ram(0x04), m.ram(0x05)),
            (1, 1),
            "raster flag, one-shot timer"
        );
        let before = m.ram(0x02);
        m.run_frames(100); // 2 s
        let irqs = m.ram(0x02).wrapping_sub(before);
        assert!((118..=121).contains(&irqs), "{irqs} interrupts in 2 s");
        // The scope sees them on /IRQ: 60 falling edges a second.
        assert_eq!(m.probe("IRQ"), Some(LogicLevel::Pulsing));
        let now = m.cycles() as f64;
        let falls = m
            .edges("IRQ")
            .unwrap()
            .iter()
            .filter(|(t, l)| *l == Level::Low && *t > now - 985_248.0)
            .count();
        assert!((59..=61).contains(&falls), "{falls} falling edges in 1 s");
        for n in 1..=2 {
            m.set_restore(true);
            m.run_frames(2);
            assert_eq!(m.ram(0x03), n, "one NMI per press");
            m.set_restore(false);
            m.run_frames(1);
        }

        let dead = Wiring {
            cia1: false,
            ..Wiring::healthy()
        };
        let mut m = Machine::with_firmware(dead, None, fw);
        m.run_frames(100);
        assert_eq!(m.ram(0x02), 0, "no CIA 1, no interrupts");
    }

    #[test]
    fn timer_b_counts_timer_a() {
        let mut c = Cia::default();
        for (reg, v) in [(4, 9), (5, 0), (6, 2), (7, 0), (0x0F, 0x51), (0x0E, 0x11)] {
            c.write(reg, v, 0);
        }
        assert_eq!(c.read(0x0D, 25, 0), 1, "A fired twice, B not yet");
        assert_eq!(c.read(6, 25, 0), 0);
        assert_eq!(c.read(0x0D, 35, 0), 3, "the third time B fires");
        assert_eq!(c.read(0x0D, 35, 0), 0, "reading clears the flags");
    }

    #[test]
    fn cia_timer_counts_and_reloads() {
        let mut c = Cia::default();
        c.write(0x04, 0x10, 0);
        c.write(0x05, 0x00, 0);
        c.write(0x0E, 0x11, 100);
        assert_eq!(c.read(0x04, 100, 0xFFFF), 0x10);
        assert_eq!(c.read(0x04, 105, 0xFFFF), 0x0B);
        assert_eq!(c.read(0x04, 116, 0xFFFF), 0x00);
        assert_eq!(c.read(0x04, 117, 0xFFFF), 0x10, "reloads after underflow");
    }
}
