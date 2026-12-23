//! The VIC-II (8565, PAL), one step per clock cycle.
//!
//! Written from the documented behaviour of the chip: Christian Bauer, "The
//! MOS 6567/6569 video controller (VIC-II) and its application in the
//! Commodore 64" (1996), and the Programmer's Reference Guide. No emulator
//! source was used.
//!
//! Modelled: all eight graphics modes (the three invalid ones are black),
//! idle state, bad lines and the DMA delay tricks that follow from them,
//! fine scrolling, 24/25 rows and 38/40 columns with the border flip-flops
//! (so the border can be opened), eight sprites with expansion, multicolour,
//! priority and collisions, and all interrupts but the light pen. The chip
//! says when it needs the bus ([`Vic::ba_low`]) and the CPU then waits.
//!
//! Not modelled: the light pen, the grey dots of the 8565 on a colour
//! write, and the few pixels by which a mode change inside a line differs
//! between chip revisions.

use crate::cartridge::{CartPort, Cartridge};
use crate::machine::{
    BORDER_Y, CYCLES_PER_FRAME, CYCLES_PER_LINE, ChipLink, FRAME_H, FRAME_W, LINES_PER_FRAME,
    Wiring, noise,
};

/// First raster line of the picture: text row 0 starts on line 51.
const FIRST_LINE: u16 = 51 - BORDER_Y as u16;
/// Cells (8 pixels, numbered by the cycle that fetches them) in the picture.
/// Cell 16 is the first column of the display window, sprite X 24.
const FIRST_CELL: u16 = 12;
const LAST_CELL: u16 = FIRST_CELL + (FRAME_W / 8) as u16 - 1;
/// Pixels in a line; sprite X coordinates wrap here.
const LINE_PIXELS: u16 = CYCLES_PER_LINE as u16 * 8;

/// Interrupt sources in $D019/$D01A.
const IRQ_RASTER: u8 = 1;
const IRQ_SPRITE_DATA: u8 = 2;
const IRQ_SPRITE_SPRITE: u8 = 4;

/// The cycle that fetches the pointer of each sprite.
const POINTER_CYCLE: [u8; 8] = [58, 60, 62, 1, 3, 5, 7, 9];

/// For each cycle, the sprites whose data fetch needs the bus then: from
/// three cycles before the pointer to the cycle after it.
const SPRITE_BUS: [u8; CYCLES_PER_LINE as usize + 1] = {
    let mut t = [0u8; CYCLES_PER_LINE as usize + 1];
    let mut n = 0;
    while n < 8 {
        let mut i = 0;
        while i < 5 {
            // Cycle numbers start at 1.
            let c = (POINTER_CYCLE[n] as usize + 63 - 3 + i - 1) % 63 + 1;
            t[c] |= 1 << n;
            i += 1;
        }
        n += 1;
    }
    t
};

/// What the VIC-II can fetch, as the rest of the board lets it.
pub(crate) struct VicMem<'a> {
    pub wiring: &'a Wiring,
    pub ram: &'a [u8],
    pub color: &'a [u8; 1024],
    pub chargen: &'a [u8],
    /// The cartridge, in Ultimax mode only: its ROM is at $3000-$3FFF then.
    pub ultimax: Option<(&'a CartPort, &'a Cartridge)>,
    /// 16 KB bank (0-3) from CIA 2.
    pub bank: u16,
    /// Last byte on the CPU's side of the data bus.
    pub cpu_data: u8,
}

impl VicMem<'_> {
    /// What the VIC-II reads at a 14-bit address in its current bank.
    pub fn read(&self, va: u16) -> u8 {
        let (m, v) = self.wiring.bus_data_stuck;
        // A VIC-II data leg off the bus: its open input reads 1.
        ((self.read_chip(va & 0x3FFF) & !m) | (v & m)) | self.wiring.io_data_open[0]
    }

    fn read_chip(&self, va: u16) -> u8 {
        let full = (self.bank << 14) | va;
        if !self.wiring.pla {
            return noise(u32::from(full));
        }
        if let Some((port, cart)) = self.ultimax {
            if va & 0x3000 == 0x3000 {
                return port.romh(cart, 0x1000 | (va & 0x0FFF)).unwrap_or(0xFF);
            }
        } else if self.bank & 1 == 0 && va & 0x3000 == 0x1000 {
            let c = self.wiring.char_rom;
            return if c.alive {
                c.apply_stuck(self.chargen[c.rom_offset(usize::from(va)) & 0x0FFF])
            } else {
                noise(u32::from(full) | 0x10000)
            };
        }
        let from = |chip: &ChipLink| {
            let bits = if chip.alive {
                chip.apply_stuck(self.ram[chip.cell(full)])
            } else {
                noise(u32::from(full))
            };
            bits & chip.mask
        };
        self.wiring.dram.iter().fold(0, |v, chip| v | from(chip))
    }

    pub fn color(&self, i: u16) -> u8 {
        let c = self.wiring.color_ram;
        if c.alive {
            c.apply_stuck(self.color[usize::from(i & 0x3FF)]) & 0x0F
        } else {
            noise(u32::from(i) | 0x20000) & 0x0F
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Sprite {
    /// Data counter and its base (which of the 63 bytes comes next).
    mc: u8,
    mc_base: u8,
    /// Y expansion flip-flop: off = this row is shown once more.
    exp_y: bool,
    /// The sprite fetches data / starts at its X position.
    dma: bool,
    display: bool,
    pointer: u8,
    /// The 24 pixels of this row still to be shown, next one in bit 23.
    shift: u32,
    /// Pixels are being shifted out since the X position matched.
    running: bool,
    /// Pixel count since then, for expansion and multicolour pairs.
    phase: u8,
    pair: u8,
}

/// A graphics byte with the character and colour that belong to it.
#[derive(Debug, Clone, Copy, Default)]
struct Column {
    bits: u8,
    code: u8,
    color: u8,
}

/// What the chip did with the bus in one cycle.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct BusUse {
    /// BA low: the CPU has to stop at its next read.
    pub ba_low: bool,
    /// AEC low in the second half as well: the CPU is off the bus.
    pub takes_bus: bool,
    /// The first half fetched a byte of the display window.
    pub graphics: bool,
}

pub(crate) struct Vic {
    regs: [u8; 64],
    /// Interrupt flags ($D019) and the cycle /IRQ went low.
    flags: u8,
    irq_since: u64,
    /// The next cycle to do, counted from power-up.
    next: u64,
    line: u16,
    /// 1-63, as in the literature.
    cycle: u8,
    raster_match: bool,

    /// DEN was set during line $30: this frame has bad lines.
    den_seen: bool,
    bad_line: bool,
    /// Display state, as opposed to idle state.
    display: bool,
    vc: u16,
    vc_base: u16,
    rc: u8,
    column: usize,
    matrix: [(u8, u8); 40],
    /// How many cycles in a row BA has been low.
    ba_count: u8,
    /// The last frame of cycles, entry = cycle since power-up modulo frame.
    bus_log: Vec<BusUse>,

    /// The byte fetched in the last cycle and the one being shifted out.
    fetched: Option<Column>,
    shown: Column,
    pair_phase: bool,
    pair: u8,

    main_border: bool,
    vertical_border: bool,

    sprites: [Sprite; 8],
    /// Sprites that have been in contact ($D01E) or on graphics ($D01F).
    sprite_sprite: u8,
    sprite_data: u8,

    /// Colour numbers: the picture being drawn and the last complete one.
    drawing: Vec<u8>,
    picture: Vec<u8>,
}

impl Vic {
    pub fn new() -> Self {
        Vic {
            regs: [0; 64],
            flags: 0,
            irq_since: 0,
            next: 0,
            line: 0,
            cycle: 1,
            raster_match: false,
            den_seen: false,
            bad_line: false,
            display: false,
            vc: 0,
            vc_base: 0,
            rc: 0,
            column: 0,
            matrix: [(0, 0); 40],
            ba_count: 0,
            bus_log: vec![BusUse::default(); CYCLES_PER_FRAME as usize],
            fetched: None,
            shown: Column::default(),
            pair_phase: false,
            pair: 0,
            main_border: true,
            vertical_border: true,
            sprites: [Sprite {
                exp_y: true,
                ..Sprite::default()
            }; 8],
            sprite_sprite: 0,
            sprite_data: 0,
            drawing: vec![0; FRAME_W * FRAME_H],
            picture: vec![0; FRAME_W * FRAME_H],
        }
    }

    /// A register as written, without the read-only parts.
    pub fn reg(&self, r: u8) -> u8 {
        self.regs[usize::from(r & 0x3F)]
    }

    /// The last complete picture, one colour number per pixel.
    pub fn picture(&self) -> &[u8] {
        &self.picture
    }

    /// What each cycle of the last frame did on the bus.
    pub fn bus_log(&self) -> &[BusUse] {
        &self.bus_log
    }

    /// The CPU has to stop at its next read.
    pub fn ba_low(&self) -> bool {
        self.ba_count > 0
    }

    pub fn irq(&self) -> bool {
        self.flags & self.regs[0x1A] & 0x0F != 0
    }

    /// /IRQ has been low since cycle `at` or longer.
    pub fn irq_by(&self, at: u64) -> bool {
        self.irq() && self.irq_since <= at
    }

    pub fn read(&mut self, r: u8) -> u8 {
        let v = self.reg(r);
        match r & 0x3F {
            0x11 => (v & 0x7F) | (((self.line >> 8) as u8) << 7),
            0x12 => self.line as u8,
            0x16 => v | 0xC0,
            0x18 => v | 0x01,
            0x19 => self.flags | 0x70 | (u8::from(self.irq()) << 7),
            0x1A => v | 0xF0,
            0x1E => std::mem::take(&mut self.sprite_sprite),
            0x1F => std::mem::take(&mut self.sprite_data),
            0x20..=0x2E => v | 0xF0,
            0x2F..=0x3F => 0xFF,
            _ => v,
        }
    }

    pub fn write(&mut self, r: u8, v: u8) {
        let was = self.irq();
        match r & 0x3F {
            0x19 => self.flags &= !v, // writing 1 clears
            0x1E | 0x1F => {}
            0x17 => {
                // Written in cycle 15: `cycle` is the next one.
                let crunch = self.cycle == 16;
                for (n, s) in self.sprites.iter_mut().enumerate() {
                    if v & (1 << n) == 0 && !s.exp_y {
                        if crunch {
                            // The counters are being updated right now and
                            // get mixed up ("sprite crunch").
                            s.mc = (0x2A & (s.mc_base & s.mc)) | (0x15 & (s.mc_base | s.mc));
                        }
                        s.exp_y = true;
                    }
                }
                self.regs[0x17] = v;
            }
            r => self.regs[usize::from(r)] = v,
        }
        self.note_irq(was);
        if matches!(r & 0x3F, 0x11 | 0x12) {
            self.compare_raster();
        }
    }

    fn note_irq(&mut self, was: bool) {
        if self.irq() && !was {
            self.irq_since = self.next.saturating_sub(1);
        }
    }

    fn raise(&mut self, source: u8) {
        let was = self.irq();
        self.flags |= source;
        self.note_irq(was);
    }

    fn compare_raster(&mut self) {
        let at = u16::from(self.regs[0x12]) | (u16::from(self.regs[0x11] & 0x80) << 1);
        let now = self.line == at;
        if now && !self.raster_match {
            self.raise(IRQ_RASTER);
        }
        self.raster_match = now;
    }

    /// Do every cycle up to and including `to`.
    pub fn run(&mut self, to: u64, mem: &VicMem) {
        while self.next <= to {
            let at = (self.next % CYCLES_PER_FRAME) as usize;
            self.next += 1;
            self.step(mem);
            self.bus_log[at] = BusUse {
                ba_low: self.ba_count > 0,
                takes_bus: self.ba_count > 3,
                graphics: self.display && (16..=55).contains(&self.cycle),
            };
            self.cycle += 1;
            if u64::from(self.cycle) > CYCLES_PER_LINE {
                self.cycle = 1;
                self.line = (self.line + 1) % LINES_PER_FRAME as u16;
                self.raster_match = false;
            }
        }
    }

    fn step(&mut self, mem: &VicMem) {
        let (line, cycle) = (self.line, self.cycle);
        self.draw_cell(if cycle == 1 { 63 } else { u16::from(cycle) - 1 });

        if cycle == 1 {
            if line == 0 {
                self.vc_base = 0;
                self.den_seen = false;
            } else if line == FIRST_LINE + FRAME_H as u16 {
                std::mem::swap(&mut self.drawing, &mut self.picture);
            }
        }
        // Line 0 reaches the comparator one cycle late.
        if line != 0 || cycle > 1 {
            self.compare_raster();
        }

        let ctrl = self.regs[0x11];
        if line == 0x30 && ctrl & 0x10 != 0 {
            self.den_seen = true;
        }
        self.bad_line =
            self.den_seen && (0x30..=0xF7).contains(&line) && line as u8 & 7 == ctrl & 7;
        if self.bad_line {
            self.display = true;
        }

        self.step_sprites(mem);

        let busy = (self.bad_line && (12..=54).contains(&cycle))
            || self.sprites_on_bus(SPRITE_BUS[usize::from(cycle)]);
        self.ba_count = if busy {
            self.ba_count.saturating_add(1)
        } else {
            0
        };

        if cycle == 14 {
            self.vc = self.vc_base;
            self.column = 0;
            if self.bad_line {
                self.rc = 0;
            }
        }
        if (16..=55).contains(&cycle) {
            self.fetch_graphics(mem);
        }
        if self.bad_line && (15..=54).contains(&cycle) {
            // The CPU gives up the bus only after three cycles of BA; until
            // then the chip reads its own idle bus.
            self.matrix[self.column] = if self.ba_count > 3 {
                (mem.read(self.screen() | self.vc), mem.color(self.vc))
            } else {
                (0xFF, mem.cpu_data & 0x0F)
            };
        }
        if cycle == 58 {
            if self.rc == 7 {
                self.vc_base = self.vc;
                self.display = self.bad_line;
            }
            if self.display {
                self.rc = (self.rc + 1) & 7;
            }
        }
        if cycle == 63 {
            self.check_vertical_border();
        }
    }

    /// Address of the video matrix in the bank.
    fn screen(&self) -> u16 {
        u16::from(self.regs[0x18] >> 4) << 10
    }

    fn fetch_graphics(&mut self, mem: &VicMem) {
        let ctrl = self.regs[0x11];
        let ecm = if ctrl & 0x40 != 0 { 0x39FF } else { 0x3FFF };
        self.fetched = Some(if self.display {
            let (code, color) = self.matrix[self.column];
            let base = u16::from(self.regs[0x18] & 0x0E) << 10;
            let addr = if ctrl & 0x20 != 0 {
                (base & 0x2000) | (self.vc << 3)
            } else {
                base | (u16::from(code) << 3)
            };
            self.vc = (self.vc + 1) & 0x3FF;
            // The last column leaves the counter at 40 for one cycle only.
            self.column = (self.column + 1).min(39);
            Column {
                bits: mem.read((addr | u16::from(self.rc)) & ecm),
                code,
                color,
            }
        } else {
            Column {
                bits: mem.read(ecm),
                ..Column::default()
            }
        });
    }

    fn sprites_on_bus(&self, mask: u8) -> bool {
        mask != 0 && (0..8).any(|n| mask & (1 << n) != 0 && self.sprites[n].dma)
    }

    fn step_sprites(&mut self, mem: &VicMem) {
        let cycle = self.cycle;
        let line = self.line as u8;
        match cycle {
            16 => {
                for s in &mut self.sprites {
                    if s.exp_y {
                        s.mc_base = s.mc;
                        if s.mc_base == 63 {
                            s.dma = false;
                        }
                    }
                }
            }
            55 | 56 => {
                for (n, s) in self.sprites.iter_mut().enumerate() {
                    let on = |r: usize| self.regs[r] & (1 << n) != 0;
                    if cycle == 55 && on(0x17) {
                        s.exp_y = !s.exp_y;
                    }
                    if on(0x15) && self.regs[2 * n + 1] == line && !s.dma {
                        s.dma = true;
                        s.mc_base = 0;
                        if on(0x17) {
                            s.exp_y = false;
                        }
                    }
                }
            }
            58 => {
                for (n, s) in self.sprites.iter_mut().enumerate() {
                    s.mc = s.mc_base;
                    if !s.dma {
                        s.display = false;
                    } else if self.regs[2 * n + 1] == line {
                        s.display = true;
                    }
                }
            }
            _ => {}
        }
        if (11..58).contains(&cycle) {
            return; // no sprite fetches
        }
        if let Some(n) = POINTER_CYCLE.iter().position(|&c| c == cycle) {
            self.sprites[n].pointer = mem.read(self.screen() | 0x3F8 | n as u16);
        }
        // The three data bytes: one in the pointer's cycle, two in the next.
        if let Some(n) = POINTER_CYCLE.iter().position(|&c| c + 1 == cycle) {
            let s = &mut self.sprites[n];
            if s.dma {
                s.shift = 0;
                for _ in 0..3 {
                    let at = (u16::from(s.pointer) << 6) | u16::from(s.mc);
                    s.shift = (s.shift << 8) | u32::from(mem.read(at));
                    s.mc = (s.mc + 1) & 63;
                }
                s.running = false;
            }
        }
    }

    /// Top and bottom edge, checked at the end of a line and again where
    /// the left border ends.
    fn check_vertical_border(&mut self) {
        let ctrl = self.regs[0x11];
        let (top, bottom) = if ctrl & 0x08 != 0 {
            (51, 251)
        } else {
            (55, 247)
        };
        if self.line == bottom {
            self.vertical_border = true;
        } else if self.line == top && ctrl & 0x10 != 0 {
            self.vertical_border = false;
        }
    }

    /// Draw the 8 pixels of `cell`, one cycle after their fetch, so that a
    /// register written in between already counts.
    fn draw_cell(&mut self, cell: u16) {
        let x = (LINE_PIXELS + 24 + cell * 8 - 16 * 8) % LINE_PIXELS;
        if !(FIRST_CELL..=LAST_CELL).contains(&cell) {
            // Not in the picture, but a sprite may start here and reach it.
            self.draw_sprites(x, 0, &mut [0; 8]);
            return;
        }
        let wide = self.regs[0x16] & 0x08 != 0;
        // First pixel of this cell where the border opens or closes.
        let opens = match (cell, wide) {
            (16, true) => Some(0),
            (16, false) => Some(7),
            _ => None,
        };
        let closes = match (cell, wide) {
            (56, true) => Some(0),
            (54, false) => Some(7),
            _ => None,
        };

        if opens.is_some() {
            self.check_vertical_border();
        }
        let (graphics, solid) = self.draw_graphics();

        let mut border = [self.main_border; 8];
        if let Some(i) = opens
            && !self.vertical_border
        {
            border[i..].fill(false);
            self.main_border = false;
        }
        if let Some(i) = closes {
            border[i..].fill(true);
            self.main_border = true;
        }

        let mut pixels = graphics;
        self.draw_sprites(x, solid, &mut pixels);

        let y = self.line.wrapping_sub(FIRST_LINE);
        if usize::from(y) < FRAME_H {
            let edge = self.regs[0x20] & 0x0F;
            let at = usize::from(y) * FRAME_W + usize::from(cell - FIRST_CELL) * 8;
            for (i, out) in self.drawing[at..at + 8].iter_mut().enumerate() {
                *out = if border[i] { edge } else { pixels[i] };
            }
        }
    }

    /// Colours of 8 graphics pixels, and which of them are foreground (bit 7
    /// is the first pixel).
    fn draw_graphics(&mut self) -> ([u8; 8], u8) {
        let fetched = self.fetched.take();
        let colors: [u8; 4] = std::array::from_fn(|n| self.regs[0x21 + n] & 0x0F);
        let background = |n: usize| colors[n];
        let scroll = usize::from(self.regs[0x16] & 7);
        let mode = (self.regs[0x11] & 0x60) | (self.regs[0x16] & 0x10);
        let (bitmap, multi) = (mode & 0x20 != 0, mode & 0x10 != 0);
        let mut out = [background(0); 8];
        let mut solid = 0u8;
        if self.vertical_border {
            // The sequencer is off: background only, nothing to hit.
            self.shown = Column::default();
            return (out, 0);
        }
        for (i, px) in out.iter_mut().enumerate() {
            if i == scroll
                && let Some(f) = fetched
            {
                self.shown = f;
                self.pair_phase = false;
            }
            let Column { bits, code, color } = self.shown;
            let pairs = multi && (bitmap || color & 8 != 0);
            if !self.pair_phase {
                self.pair = bits >> 6;
            }
            self.pair_phase = !self.pair_phase;
            self.shown.bits <<= 1;
            // 0-3, a single bit counts as 0 or 3.
            let v = if pairs { self.pair } else { (bits >> 7) * 3 };
            if v & 2 != 0 {
                solid |= 0x80 >> i;
            }
            *px = match (mode, v) {
                (0x50 | 0x60 | 0x70, _) => 0,
                (0x20, 0) => code & 0x0F,
                (0x20, _) => code >> 4,
                (0x30, 1) => code >> 4,
                (0x30, 2) => code & 0x0F,
                (0x40, 0) => background(usize::from(code >> 6)),
                (_, 0) => background(0),
                (0x10, 1) => background(1),
                (0x10, 2) => background(2),
                (0x10, _) => color & 7,
                _ => color,
            };
        }
        (out, solid)
    }

    fn draw_sprites(&mut self, x: u16, solid: u8, pixels: &mut [u8; 8]) {
        let mut hit_sprite = 0u8;
        let mut hit_data = 0u8;
        // For each pixel the sprites that cover it; the lowest number is in
        // front, so its colour is kept.
        let mut cover = [0u8; 8];
        let mut color = [0u8; 8];
        for (n, s) in self.sprites.iter_mut().enumerate() {
            if s.shift == 0 || !(s.display || s.running) {
                continue;
            }
            let on = |r: usize| self.regs[r] & (1 << n) != 0;
            let at = u16::from(self.regs[2 * n]) | (u16::from(on(0x10)) << 8);
            if !s.running && !(x..x + 8).contains(&at) {
                continue;
            }
            let (multi, stretch) = (on(0x1C), 1 + u8::from(on(0x1D)));
            for i in 0..8usize {
                if !s.running {
                    if x + i as u16 != at {
                        continue;
                    }
                    s.running = true;
                    s.phase = 0;
                }
                let step = if multi { 2 } else { 1 };
                if s.phase == 0 {
                    s.pair = if multi {
                        (s.shift >> 22) as u8
                    } else {
                        (s.shift >> 23) as u8 * 2
                    };
                }
                s.phase += 1;
                if s.phase >= step * stretch {
                    s.phase = 0;
                    s.shift = (s.shift << step) & 0xFF_FFFF;
                }
                if s.pair != 0 {
                    if cover[i] == 0 {
                        color[i] = self.regs[match s.pair {
                            1 => 0x25,
                            2 => 0x27 + n,
                            _ => 0x26,
                        }] & 0x0F;
                    }
                    cover[i] |= 1 << n;
                }
            }
        }
        for i in 0..8 {
            let c = cover[i];
            if c == 0 {
                continue;
            }
            let on_data = solid & (0x80 >> i) != 0;
            if c & (c - 1) != 0 {
                hit_sprite |= c;
            }
            if on_data {
                hit_data |= c;
            }
            let front = c & c.wrapping_neg();
            if !(on_data && self.regs[0x1B] & front != 0) {
                pixels[i] = color[i];
            }
        }
        // Only the first contact since the register was read interrupts.
        if hit_sprite != 0 {
            if self.sprite_sprite == 0 {
                self.raise(IRQ_SPRITE_SPRITE);
            }
            self.sprite_sprite |= hit_sprite;
        }
        if hit_data != 0 {
            if self.sprite_data == 0 {
                self.raise(IRQ_SPRITE_DATA);
            }
            self.sprite_data |= hit_data;
        }
    }
}

#[cfg(test)]
mod tests;
