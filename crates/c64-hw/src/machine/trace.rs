//! What the running machine lets an oscilloscope see on its pins: the last
//! frame of real bus cycles and the last changes of the slow lines (CIA
//! ports, interrupts, processor port), turned into edges on demand.
//!
//! The CPU core counts whole cycles, so the place of an edge inside a cycle
//! is drawn from the usual C64 timing: the VIC-II has the bus in the first
//! half (PHI0 low), the CPU in the second.

use std::collections::VecDeque;

use super::*;
use crate::vic::BusUse;

/// Level of a digital line over a stretch of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Low,
    High,
    Float,
}

impl From<bool> for Level {
    fn from(high: bool) -> Self {
        if high { Level::High } else { Level::Low }
    }
}

/// A line's history: (time in CPU cycles, level from then on), oldest first.
pub type Edges = Vec<(f64, Level)>;

/// Bus cycles kept: one PAL frame.
const BUS_CYCLES: usize = CYCLES_PER_FRAME as usize;
/// Changes of the slow lines kept.
const LINE_CHANGES: usize = 4096;

#[derive(Debug, Clone, Copy)]
struct BusCycle {
    at: u64,
    addr: u16,
    data: u8,
    driven: u8,
    write: bool,
    select: Option<Sig>,
}

/// Slow lines, by bit number in the line word: CIA 1 ports 0-15, CIA 2
/// ports 16-31 (PA first), then these.
const IRQ: u8 = 32;
const NMI: u8 = 33;
const ATN: u8 = 34;
/// Processor port P0-P3 (/LORAM, /HIRAM, /CHAREN, cassette write).
const CPU_PORT: u8 = 35;
const GAME: u8 = 39;
const EXROM: u8 = 40;
const RESTORE: u8 = 41;
const CASS_SENSE: u8 = 42;
const CASS_READ: u8 = 43;

fn line_for_net(net: &str) -> Option<u8> {
    for (n, prefix) in ["CIA1_P", "CIA2_P"].iter().enumerate() {
        if let Some((port, bit)) = net.strip_prefix(prefix).and_then(|r| r.split_at_checked(1)) {
            let bit = bit.parse::<u8>().ok().filter(|b| *b < 8)?;
            let port = match port {
                "A" => 0,
                "B" => 8,
                _ => return None,
            };
            return Some(n as u8 * 16 + port + bit);
        }
    }
    Some(match net {
        "IRQ" => IRQ,
        "NMI" => NMI,
        "ATN" => ATN,
        "LORAM" => CPU_PORT,
        "HIRAM" => CPU_PORT + 1,
        "CHAREN" => CPU_PORT + 2,
        "CASS_WRITE" => CPU_PORT + 3,
        "CASS_SENSE" => CASS_SENSE,
        "CASS_READ" => CASS_READ,
        "GAME" => GAME,
        "EXROM" => EXROM,
        "RESTORE_RC" => RESTORE,
        _ => return None,
    })
}

/// Levels the slow lines showed during one frame.
#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    low: u64,
    high: u64,
}

/// The recorder, fed by the bus.
#[derive(Debug, Default)]
pub(super) struct Trace {
    bus: VecDeque<BusCycle>,
    selected: Option<Sig>,
    /// When the CPU has the bus in the running instruction, and which of
    /// those cycles write.
    slots: [u64; 8],
    planned: u8,
    writes: u8,
    /// The slot of the next access.
    next: u8,
    lines: u64,
    changes: VecDeque<(u64, u64)>,
    now: Seen,
    frames: VecDeque<Seen>,
    /// A CIA, the processor port, a key or the cartridge changed: look at
    /// the slow lines again.
    pub(super) dirty: bool,
}

impl Trace {
    pub(super) fn select(&mut self, active: Option<Sig>) {
        self.selected = active;
    }

    pub(super) fn selected(&self) -> Option<Sig> {
        self.selected
    }

    /// The opcode is read: the instruction takes `len` cycles.
    pub(super) fn plan(&mut self, len: u8, writes: u8) {
        self.planned = len.min(8);
        self.writes = writes;
        self.next = 1;
    }

    /// Cycle number `n` of the instruction runs at `at`.
    pub(super) fn slot(&mut self, n: u8, at: u64) {
        if let Some(s) = self.slots.get_mut(usize::from(n)) {
            *s = at;
        }
    }

    /// The core makes all accesses of an instruction at once, at `now`, its
    /// last cycle: spread them over the cycles they belong to.
    fn place(&mut self, now: u64, write: bool) -> u64 {
        while write && self.next < self.planned && self.writes & (1 << self.next) == 0 {
            self.next += 1;
        }
        if self.next >= self.planned {
            return now;
        }
        self.next += 1;
        self.slots[usize::from(self.next - 1)]
    }

    /// One access of the CPU.
    pub(super) fn access(&mut self, now: u64, addr: u16, data: u8, driven: u8, write: bool) {
        let at = self.place(now, write);
        let at = self.bus.back().map_or(at, |b| at.max(b.at + 1));
        if self.bus.len() == BUS_CYCLES {
            self.bus.pop_front();
        }
        let select = match self.selected.take() {
            Some(Sig::Io) => Some(io_select(addr)),
            s => s,
        };
        self.dirty |=
            addr <= 1 || matches!(select, Some(Sig::Cia1 | Sig::Cia2 | Sig::Io1 | Sig::Io2));
        self.bus.push_back(BusCycle {
            at,
            addr,
            data,
            driven,
            write,
            select,
        });
    }

    fn set_lines(&mut self, now: u64, word: u64) {
        if self.changes.is_empty() || word != self.lines {
            self.lines = word;
            if self.changes.len() == LINE_CHANGES {
                self.changes.pop_front();
            }
            self.changes.push_back((now, word));
        }
        self.now.low |= !word;
        self.now.high |= word;
    }

    pub(super) fn set_line_bit(&mut self, now: u64, bit: u8, high: bool) {
        let word = (self.lines & !(1 << bit)) | (u64::from(high) << bit);
        self.set_lines(now, word);
    }

    pub(super) fn end_frame(&mut self) {
        if self.frames.len() == PROBE_WINDOW_FRAMES {
            self.frames.pop_front();
        }
        self.frames.push_back(self.now);
        self.now = Seen {
            low: !self.lines,
            high: self.lines,
        };
    }

    /// The access running in cycle `c`. In a cycle the core did not report
    /// the CPU reads the last address again.
    fn at(&self, c: u64) -> Option<BusCycle> {
        let i = self.bus.partition_point(|b| b.at <= c);
        let mut b = *self.bus.get(i.checked_sub(1)?)?;
        b.write &= b.at == c;
        Some(b)
    }
}

/// The chip select behind an access to the I/O area.
pub(super) fn io_select(addr: u16) -> Sig {
    match addr >> 8 {
        0xD0..=0xD3 => Sig::VicCs,
        0xD4..=0xD7 => Sig::SidCs,
        0xD8..=0xDB => Sig::ColorCs,
        0xDE => Sig::Io1,
        0xDF => Sig::Io2,
        _ => Sig::Io,
    }
}

/// What the VIC-II does on the bus.
#[derive(Debug, Clone, Copy, Default)]
pub struct VicBus<'a> {
    /// Its last frame, one entry per cycle; empty when it never ran.
    log: &'a [BusUse],
    /// Characters come from the character ROM.
    char_rom: bool,
}

impl VicBus<'_> {
    fn at(&self, cycle: u64) -> BusUse {
        self.log
            .get((cycle % CYCLES_PER_FRAME) as usize)
            .copied()
            .unwrap_or_default()
    }

    /// BA in this cycle.
    pub fn ba(&self, cycle: u64) -> bool {
        !self.at(cycle).ba_low
    }

    /// AEC in the second half of this cycle (it is always low in the first).
    pub fn aec(&self, cycle: u64) -> bool {
        !self.at(cycle).takes_bus
    }

    /// The CPU was stopped at least once in the last frame.
    pub fn stops_cpu(&self) -> bool {
        self.log.iter().any(|u| u.ba_low)
    }

    /// The VIC-II's own access in the first half reads the character ROM.
    fn reads_char_rom(&self, cycle: u64) -> bool {
        self.char_rom && self.at(cycle).graphics
    }

    /// ... in at least one cycle of the last frame.
    pub(super) fn shows_char_rom(&self) -> bool {
        self.char_rom && self.log.iter().any(|u| u.graphics)
    }

    /// Signals the VIC-II makes on its own, with or without a CPU, over the
    /// cycles `range`.
    pub fn edges(&self, net: &str, range: std::ops::Range<u64>) -> Option<Edges> {
        let mut out = Edges::new();
        for c in range {
            let t = c as f64;
            // A pulse in each half: low from a to b.
            let mut twice = |a: f64, b: f64| {
                for half in [0.0, 0.5] {
                    push(&mut out, t + half + a, Level::Low);
                    push(&mut out, t + half + b, Level::High);
                }
            };
            match net {
                "RAS" => twice(0.15, 0.45),
                "CAS" => twice(0.25, 0.46),
                "BA" => push(&mut out, t, self.ba(c).into()),
                "AEC" => {
                    push(&mut out, t, Level::Low);
                    push(&mut out, t + 0.5, self.aec(c).into());
                }
                _ => return None,
            }
        }
        Some(out)
    }
}

/// Append a level, only if it is new.
fn push(out: &mut Edges, t: f64, level: Level) {
    if out.last().is_none_or(|(_, l)| *l != level) {
        out.push((t, level));
    }
}

fn bit_after(net: &str, prefix: &str, max: u8) -> Option<u8> {
    net.strip_prefix(prefix)
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| *n <= max)
}

impl C64Bus {
    /// Look at the slow lines after an instruction.
    pub(super) fn sample_lines(&mut self, now: u64) {
        // A freezer moves /GAME and /EXROM on its own.
        let l = self.lines();
        let same = |bit: u8, high: bool| (self.trace.lines >> bit) & 1 == u64::from(high);
        let cart = same(GAME, l.game) && same(EXROM, l.exrom);
        let still = self.drive.is_none() && self.deck.is_none();
        if !self.trace.dirty && cart && still && !self.trace.changes.is_empty() {
            return;
        }
        self.trace.dirty = false;
        let port = self.port_data | !self.port_ddr;
        let mut w = u64::from(self.cia_ports(0)) | (u64::from(self.cia_ports(1)) << 16);
        w |= self.trace.lines & ((1 << IRQ) | (1 << NMI));
        for (bit, high) in [
            (ATN, !self.serial_pulls().atn),
            (CPU_PORT, l.loram),
            (CPU_PORT + 1, l.hiram),
            (CPU_PORT + 2, l.charen),
            (CPU_PORT + 3, port & 8 != 0),
            (GAME, l.game),
            (EXROM, l.exrom),
            (RESTORE, !self.restore),
            (CASS_SENSE, !self.tape_sensed()),
            (
                CASS_READ,
                !self.wiring.tape_read || self.deck.as_ref().is_none_or(|d| d.read_line()),
            ),
        ] {
            w |= u64::from(high) << bit;
        }
        if self.trace.changes.is_empty() {
            w |= (1 << IRQ) | (1 << NMI);
        }
        self.trace.set_lines(now, w);
    }

    pub(super) fn trace_irq(&mut self, pulled: bool) {
        if !self.trace.changes.is_empty() {
            self.trace.set_line_bit(self.now, IRQ, !pulled);
        }
    }

    pub(super) fn trace_nmi(&mut self, pulled: bool) {
        if !self.trace.changes.is_empty() {
            self.trace.set_line_bit(self.now, NMI, !pulled);
        }
    }

    pub(super) fn vic_bus(&self) -> VicBus<'_> {
        if !self.wiring.vic {
            return VicBus::default();
        }
        VicBus {
            log: self.vic.bus_log(),
            // Banks 0 and 2 show the character ROM at $1000-$1FFF.
            char_rom: self.vic_bank() & 1 == 0
                && self.vic.reg(0x18) & 0x0C == 0x04
                && self.vic.reg(0x11) & 0x20 == 0
                && !self.lines().ultimax(),
        }
    }

    /// Extra bus signals of one access for the logic probe.
    pub(super) fn record_selects(&mut self, addr: u16, write: bool, active: Option<Sig>) {
        if !self.wiring.pla {
            return;
        }
        let fine = match active {
            Some(Sig::Io) => Some(io_select(addr)),
            s => s,
        };
        for s in [Sig::VicCs, Sig::SidCs, Sig::ColorCs, Sig::Io1, Sig::Io2] {
            self.activity.drive(s as u8, Some(s) != fine);
        }
        let rom = matches!(active, Some(Sig::Basic | Sig::Kernal));
        self.activity.drive(Sig::RomCs as u8, !rom);
        self.activity
            .drive(Sig::RamRw as u8, !(write && active == Some(Sig::Casram)));
        // /PC pulses low after an access to the port B register.
        for (s, cia) in [(Sig::Pc1, Sig::Cia1), (Sig::Pc2, Sig::Cia2)] {
            self.activity
                .drive(s as u8, !(active == Some(cia) && addr & 0x0F == 1));
        }
    }

    /// Edges on a bus net over the recorded cycles.
    fn bus_edges(&self, net: &str) -> Option<Edges> {
        let (first, last) = (self.trace.bus.front()?.at, self.trace.bus.back()?.at);
        let w = &self.wiring;
        let vic = self.vic_bus();
        let mut out = Edges::new();
        let cycles = || (first..=last).filter_map(|c| self.trace.at(c).map(|b| (c, b)));
        let noise =
            |c: u64, bit: u8| noise((c as u32).wrapping_mul(16) + 7) & (1 << (bit & 7)) != 0;

        if let Some(b) = bit_after(net, "A", 15) {
            for (c, bus) in cycles() {
                // CPU off the bus: the VIC-II's address on the lower lines,
                // pull-ups RP4 on the top four.
                let t = c as f64;
                push(&mut out, t + 0.05, (b >= 12 || noise(c, b)).into());
                let second = if vic.aec(c) {
                    bus.addr & (1 << b) != 0
                } else {
                    b >= 12 || noise(c + 1, b)
                };
                push(&mut out, t + 0.55, second.into());
            }
        } else if let Some(b) = bit_after(net, "D", 7) {
            let (bm, bv) = w.bus_data_stuck;
            let (cm, cv) = w.cpu_data_stuck;
            let held = (bm | cm) & (1 << b) != 0;
            let level = ((bv & bm) | (cv & cm)) & (1 << b) != 0;
            for (c, bus) in cycles() {
                let t = c as f64;
                let (video, cpu) = if held {
                    (level.into(), level.into())
                } else {
                    let v = if w.pla {
                        noise(c, b).into()
                    } else {
                        Level::Float
                    };
                    let cpu = if !vic.aec(c) {
                        v
                    } else if bus.driven & (1 << b) == 0 {
                        Level::Float
                    } else {
                        (bus.data & (1 << b) != 0).into()
                    };
                    (v, cpu)
                };
                push(&mut out, t + 0.3, video);
                push(&mut out, t + 0.75, cpu);
            }
        } else if let Some(b) = bit_after(net, "D", 11).map(|b| b - 8) {
            // Colour RAM for the VIC-II; the switch U21 joins these lines to
            // D0-D3 while the CPU has the bus.
            let c4 = w.color_ram;
            for (c, bus) in cycles() {
                let own = if !w.pla || !c4.alive {
                    Level::Float
                } else {
                    (c4.apply_stuck(self.color[(c % 1000) as usize]) & (1 << b) != 0).into()
                };
                let cpu = if !vic.aec(c) || bus.driven & (1 << b) == 0 {
                    own
                } else if c4.stuck_mask & (1 << b) != 0 {
                    (c4.stuck_val & (1 << b) != 0).into()
                } else {
                    (bus.data & (1 << b) != 0).into()
                };
                push(&mut out, c as f64 + 0.3, own);
                push(&mut out, c as f64 + 0.75, cpu);
            }
        } else if let Some(b) = bit_after(net, "MA", 7) {
            for (c, bus) in cycles() {
                // Row, then column, for the VIC-II and for the CPU. MA6 and
                // MA7 come from the PLA alone.
                let t = c as f64;
                push(&mut out, t + 0.05, noise(c, b).into());
                push(&mut out, t + 0.2, noise(c + 1, b + 1).into());
                if !vic.aec(c) {
                    push(&mut out, t + 0.55, noise(c + 2, b).into());
                    push(&mut out, t + 0.7, noise(c + 3, b + 1).into());
                } else if w.pla {
                    push(&mut out, t + 0.55, (bus.addr & (1 << b) != 0).into());
                    push(&mut out, t + 0.7, (bus.addr & (0x100 << b) != 0).into());
                } else {
                    push(&mut out, t + 0.55, Level::Float);
                }
            }
        } else if net == "RW" {
            for (c, bus) in cycles() {
                push(&mut out, c as f64 + 0.05, Level::High);
                push(
                    &mut out,
                    c as f64 + 0.55,
                    (!bus.write || !vic.aec(c)).into(),
                );
            }
        } else {
            let sig = sig_for_net(net)?;
            let is = |s: Sig| s as u8 == sig;
            for (c, bus) in cycles() {
                let t = c as f64;
                let glyphs = vic.reads_char_rom(c);
                if (is(Sig::Charom) && glyphs) || (is(Sig::Casram) && !glyphs) {
                    push(&mut out, t + 0.27, Level::Low);
                    push(&mut out, t + 0.48, Level::High);
                }
                let port_b = |s: Sig| bus.select == Some(s) && bus.addr & 0x0F == 1;
                let low = if !vic.aec(c) {
                    // The VIC-II fetches from the DRAM in this half too.
                    is(Sig::Casram)
                } else if is(Sig::RomCs) {
                    matches!(bus.select, Some(Sig::Basic | Sig::Kernal))
                } else if is(Sig::RamRw) {
                    bus.write && bus.select == Some(Sig::Casram)
                } else if is(Sig::Pc1) {
                    port_b(Sig::Cia1)
                } else if is(Sig::Pc2) {
                    port_b(Sig::Cia2)
                } else {
                    bus.select.is_some_and(is)
                };
                push(
                    &mut out,
                    t + if is(Sig::Casram) { 0.77 } else { 0.55 },
                    (!low).into(),
                );
                push(&mut out, t + 0.98, Level::High);
            }
        }
        Some(out)
    }
}

impl Machine {
    /// What the last frames did on a slow line, for the logic probe.
    pub(super) fn probe_line(&self, net: &str) -> Option<LogicLevel> {
        let bus = &self.cpu.memory;
        let bit = 1u64 << self.live_line(net)?;
        let seen = bus.trace.frames.iter().fold(bus.trace.now, |a, b| Seen {
            low: a.low | b.low,
            high: a.high | b.high,
        });
        Some(match (seen.low & bit != 0, seen.high & bit != 0) {
            (true, true) => LogicLevel::Pulsing,
            (true, false) => LogicLevel::Low,
            _ => LogicLevel::High,
        })
    }

    /// Line number of a net the machine can speak for: a dead CIA drives no
    /// port.
    fn live_line(&self, net: &str) -> Option<u8> {
        let bus = &self.cpu.memory;
        let line = line_for_net(net)?;
        let alive = match line {
            0..=15 => bus.wiring.cia1,
            // CLK and DATA belong to the serial bus as well.
            22 | 23 => true,
            16..=31 => bus.wiring.cia2,
            _ => true,
        };
        (alive && !bus.trace.changes.is_empty()).then_some(line)
    }

    /// The net is a slow line, remembered by its changes.
    pub fn is_line(&self, net: &str) -> bool {
        self.live_line(net).is_some()
    }

    /// The recorded history of a digital net, `None` when the machine does
    /// not know it.
    pub fn edges(&self, net: &str) -> Option<Edges> {
        let bus = &self.cpu.memory;
        if let Some(line) = self.live_line(net) {
            let mut out = Edges::new();
            for (at, word) in &bus.trace.changes {
                push(&mut out, *at as f64, (word & (1 << line) != 0).into());
            }
            return Some(out);
        }
        let (first, last) = (bus.trace.bus.front()?.at, bus.trace.bus.back()?.at);
        bus.vic_bus()
            .edges(net, first..last + 1)
            .or_else(|| bus.bus_edges(net))
    }

    /// What the VIC-II did on the bus in its last frame.
    pub fn vic_bus(&self) -> VicBus<'_> {
        self.cpu.memory.vic_bus()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_accesses_fit_between_the_vic_cycles() {
        let mut m = Machine::new(Wiring::healthy(), None);
        m.run_frames(150);
        let (bus, vic) = (&m.cpu.memory, m.vic_bus());
        // 25 bad lines of 43 cycles, the last 40 of them without the CPU.
        let count = |f: &dyn Fn(u64) -> bool| (0..CYCLES_PER_FRAME).filter(|c| f(*c)).count();
        assert_eq!(count(&|c| !vic.ba(c)), 25 * 43);
        assert_eq!(count(&|c| !vic.aec(c)), 25 * 40);

        let trace = &bus.trace.bus;
        assert_eq!(trace.len(), BUS_CYCLES);
        assert!(trace.back().unwrap().at < m.cycles());
        for b in trace
            .iter()
            .filter(|b| b.at + CYCLES_PER_FRAME > m.cycles())
        {
            assert!(vic.aec(b.at), "the CPU has no bus: {b:?}");
            assert!(b.write || vic.ba(b.at), "the CPU waits: {b:?}");
        }
    }
}
