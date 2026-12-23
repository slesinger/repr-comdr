//! Pictures and timing checked against the chip's documentation. Positions
//! are sprite coordinates and raster lines: the display window with 25 rows
//! and 40 columns starts at X 24, line 51.

use super::*;
use crate::machine::{CYCLES_PER_FRAME, Machine};

/// The chip on 64 KB of healthy RAM.
struct Rig {
    vic: Vic,
    ram: Vec<u8>,
    color: [u8; 1024],
    wiring: Wiring,
    at: u64,
}

const SCREEN: usize = 0x0400;
const BITMAP: usize = 0x2000;
const SPRITE_PAGE: u8 = 0x0C; // $0300

impl Rig {
    /// Display on, 25 rows, 40 columns, screen $0400, characters and bitmap
    /// at $2000, border 14, background 6.
    fn new() -> Rig {
        let mut rig = Rig {
            vic: Vic::new(),
            ram: vec![0; 0x10000],
            color: [0; 1024],
            wiring: Wiring::healthy(),
            at: 0,
        };
        for (r, v) in [
            (0x11, 0x1B),
            (0x16, 0x08),
            (0x18, 0x18),
            (0x20, 14),
            (0x21, 6),
            (0x22, 2),
            (0x23, 3),
            (0x24, 4),
        ] {
            rig.vic.write(r, v);
        }
        rig
    }

    fn run(&mut self, cycles: u64) {
        if cycles == 0 {
            return;
        }
        self.at += cycles;
        let mem = VicMem {
            wiring: &self.wiring,
            ram: &self.ram,
            color: &self.color,
            chargen: &[0; 4096],
            ultimax: None,
            bank: 0,
            cpu_data: 0,
        };
        self.vic.run(self.at - 1, &mem);
    }

    /// Run until `cycle` of `line` is done.
    fn run_to(&mut self, line: u64, cycle: u64) {
        let want = (line * CYCLES_PER_LINE + cycle) % CYCLES_PER_FRAME;
        let now = self.at % CYCLES_PER_FRAME;
        self.run((want + CYCLES_PER_FRAME - now) % CYCLES_PER_FRAME);
    }

    /// Draw a whole frame with the registers as they are.
    fn draw(&mut self) {
        self.run_to(0, 0);
        self.run(CYCLES_PER_FRAME);
    }

    fn px(&self, x: usize, line: usize) -> u8 {
        self.vic.picture()[(line - usize::from(FIRST_LINE)) * FRAME_W + x + 8]
    }

    fn row(&self, x: usize, line: usize, n: usize) -> Vec<u8> {
        (x..x + n).map(|x| self.px(x, line)).collect()
    }

    /// Sprite `n` at (x, y) with the same three bytes in every row.
    fn sprite(&mut self, n: u8, x: u16, y: u8, row: [u8; 3]) {
        self.ram[SCREEN + 0x3F8 + usize::from(n)] = SPRITE_PAGE + n;
        let data = usize::from(SPRITE_PAGE + n) * 64;
        for r in 0..21 {
            self.ram[data + r * 3..data + r * 3 + 3].copy_from_slice(&row);
        }
        self.vic.write(2 * n, x as u8);
        self.vic.write(2 * n + 1, y);
        let set = |v: u8, on: bool| (v & !(1 << n)) | (u8::from(on) << n);
        self.vic.write(0x10, set(self.vic.reg(0x10), x > 255));
        self.vic.write(0x15, set(self.vic.reg(0x15), true));
        self.vic.write(0x27 + n, 8 + n);
    }

    /// How many cycles from now the chip keeps the CPU off the bus.
    fn stolen(&mut self, cycles: u64) -> usize {
        (0..cycles)
            .filter(|_| {
                self.run(1);
                self.vic.ba_low()
            })
            .count()
    }
}

#[test]
fn text_and_bitmap_modes_pick_their_colours() {
    let mut r = Rig::new();
    // The first cell: %00011011 has every bit pair once.
    r.ram[SCREEN] = 0x41;
    r.color[0] = 0x0D;
    for code in [0x41, 0x01] {
        r.ram[BITMAP + code * 8] = 0x1B;
    }
    r.ram[BITMAP] = 0x1B;
    let cell = |r: &mut Rig, d011: u8, d016: u8| {
        r.vic.write(0x11, 0x1B | d011);
        r.vic.write(0x16, 0x08 | d016);
        r.draw();
        r.row(24, 51, 8)
    };
    assert_eq!(cell(&mut r, 0, 0), [6, 6, 6, 13, 13, 6, 13, 13], "text");
    assert_eq!(
        cell(&mut r, 0, 0x10),
        [6, 6, 2, 2, 3, 3, 5, 5],
        "multicolour text"
    );
    assert_eq!(
        cell(&mut r, 0x40, 0),
        [2, 2, 2, 13, 13, 2, 13, 13],
        "extended background: code bits 6-7 pick $D022"
    );
    assert_eq!(cell(&mut r, 0x20, 0), [1, 1, 1, 4, 4, 1, 4, 4], "bitmap");
    assert_eq!(
        cell(&mut r, 0x20, 0x10),
        [6, 6, 4, 4, 1, 1, 13, 13],
        "multicolour bitmap"
    );
    assert_eq!(cell(&mut r, 0x60, 0), [0; 8], "invalid mode is black");
    // Colour RAM below 8 keeps a cell hires in multicolour text.
    r.color[0] = 5;
    assert_eq!(cell(&mut r, 0, 0x10), [6, 6, 6, 5, 5, 6, 5, 5]);
}

#[test]
fn every_cell_shows_its_own_byte() {
    let mut r = Rig::new();
    r.vic.write(0x11, 0x3B);
    for cell in 0..1000 {
        r.ram[SCREEN + cell] = 0x10;
        for line in 0..8 {
            r.ram[BITMAP + cell * 8 + line] = (cell * 7 + line * 31) as u8;
        }
    }
    r.draw();
    for y in 0..200 {
        for x in 0..320 {
            let cell = y / 8 * 40 + x / 8;
            let byte = (cell * 7 + y % 8 * 31) as u8;
            let want = byte >> (7 - x % 8) & 1;
            assert_eq!(r.px(24 + x, 51 + y), want, "pixel {x},{y}");
        }
    }
}

#[test]
fn borders_and_scrolling() {
    let mut r = Rig::new();
    r.ram[SCREEN..SCREEN + 1000].fill(1);
    r.color = [1; 1024];
    r.ram[BITMAP + 8..BITMAP + 16].copy_from_slice(&[0x80, 0, 0, 0, 0, 0, 0, 0]);
    r.draw();
    assert_eq!(r.row(22, 51, 4), [14, 14, 1, 6]);
    assert_eq!((r.px(343, 100), r.px(344, 100)), (6, 14));
    assert_eq!((r.px(30, 50), r.px(30, 250), r.px(30, 251)), (14, 6, 14));
    // Three pixels right, one line down.
    r.vic.write(0x16, 0x0B);
    r.vic.write(0x11, 0x1C);
    r.draw();
    assert_eq!(r.row(24, 52, 5), [6, 6, 6, 1, 6]);
    assert_eq!(r.px(27, 60), 1);
    // 38 columns, 24 rows.
    r.vic.write(0x16, 0x00);
    r.vic.write(0x11, 0x13);
    r.draw();
    assert_eq!((r.px(30, 100), r.px(31, 100)), (14, 6));
    assert_eq!((r.px(334, 100), r.px(335, 100)), (6, 14));
    assert_eq!((r.px(40, 54), r.px(40, 55)), (14, 6));
    assert_eq!((r.px(40, 246), r.px(40, 247)), (6, 14));
    // Display off.
    r.vic.write(0x11, 0x0B);
    r.draw();
    assert!(r.vic.picture().iter().all(|&c| c == 14));
}

#[test]
fn borders_can_be_opened() {
    let mut r = Rig::new();
    r.ram[0x3FFF] = 0xFF; // what the idle chip shows, in black
    // 24 rows after line 247 has passed, 25 again after 251: no bottom edge.
    r.run_to(248, 10);
    r.vic.write(0x11, 0x13);
    r.run_to(252, 10);
    r.vic.write(0x11, 0x1B);
    r.run_to(290, 1);
    assert_eq!((r.px(100, 260), r.px(10, 260)), (0, 14), "bottom is open");
    r.run_to(290, 0);
    assert_eq!(r.px(100, 20), 0, "and so is the top of the next frame");
    assert_eq!(r.px(100, 260), 14, "one frame only");
    r.draw();
    assert_eq!(r.px(100, 20), 14);
    // 38 columns just between the two right edges: open to the side.
    r.run_to(100, 56);
    r.vic.write(0x16, 0x00);
    r.run_to(290, 1);
    assert_eq!((r.px(343, 100), r.px(350, 100)), (6, 6));
    assert_eq!(r.px(350, 99), 14);
}

#[test]
fn sprites_sit_where_their_registers_say() {
    let mut r = Rig::new();
    r.sprite(0, 100, 80, [0x80, 0x00, 0x01]);
    r.sprite(3, 300, 80, [0xFF, 0xFF, 0xFF]);
    r.draw();
    assert_eq!(r.row(99, 81, 3), [6, 8, 6]);
    assert_eq!(r.row(122, 81, 3), [6, 8, 6]);
    assert_eq!((r.px(100, 80), r.px(100, 101), r.px(100, 102)), (6, 8, 6));
    assert_eq!((r.px(299, 90), r.px(300, 90), r.px(323, 90)), (6, 11, 11));
    assert_eq!(r.px(324, 90), 6);
    // Twice as wide and high.
    r.vic.write(0x1D, 1);
    r.vic.write(0x17, 1);
    r.draw();
    assert_eq!(r.row(99, 81, 4), [6, 8, 8, 6]);
    assert_eq!(r.row(145, 81, 4), [6, 8, 8, 6]);
    assert_eq!((r.px(100, 122), r.px(100, 123)), (8, 6));
    // Under the border, and gone when switched off.
    r.vic.write(0, 10);
    r.draw();
    assert_eq!(r.px(10, 90), 14);
    r.vic.write(0x15, 0);
    r.draw();
    assert_eq!(r.px(300, 90), 6);
}

#[test]
fn every_sprite_shows_all_its_rows() {
    let mut r = Rig::new();
    for n in 0..8u8 {
        r.sprite(n, 40 + 30 * u16::from(n), 60, [0, 0, 0]);
        let data = usize::from(SPRITE_PAGE + n) * 64;
        for i in 0..63 {
            r.ram[data + i] = (i as u8).wrapping_mul(37) ^ n;
        }
    }
    r.draw();
    for n in 0..8usize {
        for row in 0..21 {
            for x in 0..24 {
                let byte = ((row * 3 + x / 8) as u8).wrapping_mul(37) ^ n as u8;
                let on = byte & (0x80 >> (x % 8)) != 0;
                let want = if on { 8 + n as u8 } else { 6 };
                assert_eq!(
                    r.px(40 + 30 * n + x, 61 + row),
                    want,
                    "sprite {n} pixel {x},{row}"
                );
            }
        }
    }
}

#[test]
fn a_sprite_can_be_used_again_further_down() {
    let mut r = Rig::new();
    r.sprite(0, 100, 80, [0xFF, 0, 0]);
    r.run_to(110, 1);
    r.vic.write(1, 120);
    r.vic.write(0, 200);
    r.run_to(290, 1);
    assert_eq!((r.px(100, 90), r.px(200, 90)), (8, 6));
    assert_eq!((r.px(100, 130), r.px(200, 130)), (6, 8));
}

#[test]
fn multicolour_sprites_and_priority() {
    let mut r = Rig::new();
    r.vic.write(0x25, 5);
    r.vic.write(0x26, 7);
    r.sprite(1, 100, 80, [0x1B, 0, 0]);
    r.vic.write(0x1C, 2);
    r.draw();
    assert_eq!(r.row(100, 85, 8), [6, 6, 5, 5, 9, 9, 7, 7]);
    // Sprite 0 is in front of sprite 1.
    r.vic.write(0x1C, 0);
    r.sprite(1, 100, 80, [0xFF, 0, 0]);
    r.sprite(0, 104, 80, [0xFF, 0, 0]);
    r.draw();
    assert_eq!(r.row(102, 85, 4), [9, 9, 8, 8]);
    // Behind the foreground (all pixels set), but not behind background.
    r.color = [1; 1024];
    r.ram[BITMAP..BITMAP + 8].fill(0xF0);
    r.vic.write(0x1B, 3);
    r.vic.write(0x15, 1);
    r.draw();
    assert_eq!(r.row(104, 85, 8), [1, 1, 1, 1, 8, 8, 8, 8]);
}

#[test]
fn collisions_latch_until_read_and_interrupt_once() {
    let mut r = Rig::new();
    r.sprite(2, 100, 80, [0xFF, 0, 0]);
    r.sprite(5, 107, 80, [0x7F, 0, 0]);
    r.draw();
    assert_eq!((r.vic.read(0x1E), r.vic.read(0x1F)), (0, 0), "only near");
    r.vic.write(10, 106);
    r.vic.write(0x1A, 0x04);
    r.run_to(200, 1);
    assert_eq!(r.vic.read(0x19) & 0x86, 0x84);
    r.vic.write(0x19, 0xFF);
    r.draw();
    assert!(!r.vic.irq(), "$D01E was not read yet");
    assert_eq!(r.vic.read(0x1E), 0x24);
    assert_eq!(r.vic.read(0x1E), 0, "reading clears it");
    // Against the graphics.
    r.ram[BITMAP..BITMAP + 8].fill(0xFF);
    r.draw();
    assert_eq!(r.vic.read(0x1F), 0x24);
    assert_eq!(r.vic.read(0x19) & 2, 2);
}

#[test]
fn the_chip_takes_the_bus_for_text_rows_and_sprites() {
    let mut r = Rig::new();
    r.run_to(51, 0);
    assert_eq!(r.stolen(CYCLES_PER_LINE), 43, "bad line");
    assert_eq!(r.stolen(7 * CYCLES_PER_LINE), 0, "the seven after it");
    r.sprite(0, 100, 80, [0xFF, 0, 0]);
    r.run_to(84, 0);
    assert_eq!(r.stolen(CYCLES_PER_LINE), 5, "one sprite");
    for n in 1..8 {
        r.sprite(n, 100, 80, [0xFF, 0, 0]);
    }
    r.draw();
    r.run_to(84, 20);
    assert_eq!(r.stolen(CYCLES_PER_LINE), 19, "all eight");
}

/// Run a program (at $1000) on a whole healthy machine.
fn machine(source: &str) -> Machine {
    let image = crate::asm::assemble("test", source, &|_| None).unwrap();
    let mut m = Machine::new(Wiring::healthy(), None);
    m.run_frames(100);
    let mut prg = vec![0x00, 0x10];
    prg.extend(image.window(0x1000, 0x400));
    m.start_program(&prg, 0x1000);
    m
}

#[test]
fn raster_interrupts_split_the_screen() {
    // INC $D019 acknowledges with its first write, as games do it.
    let mut m = machine(
        "
        * = $1000
        sei
        lda #$7F
        sta $DC0D
        lda $DC0D
        lda #<irq
        sta $FFFE
        lda #>irq
        sta $FFFF
        lda #$35
        sta $01
        lda #150
        sta $D012
        lda #$1B
        sta $D011
        lda #1
        sta $D01A
        lda #$FF
        sta $D019
        cli
wait:   jmp wait
irq:    inc $D019
        inc $02
        lda $D012
        cmp #200
        bcs @low
        lda #2
        sta $D020
        lda #200
        sta $D012
        rti
@low:   lda #5
        sta $D020
        lda #150
        sta $D012
        rti
        ",
    );
    m.run_frames(4);
    let before = m.ram(2);
    m.run_frames(10);
    assert_eq!(m.ram(2).wrapping_sub(before), 20, "two interrupts a frame");
    let f = m.frame();
    let border = |line: usize| {
        let at = (line - usize::from(FIRST_LINE)) * FRAME_W * 4;
        let rgb = &f.rgba[at..at + 3];
        crate::machine::PALETTE.iter().position(|p| p == rgb)
    };
    assert_eq!(
        [100, 149, 152, 199, 202, 280].map(border),
        [5, 5, 2, 2, 5, 5].map(Some)
    );
}

#[test]
fn the_cpu_is_slower_while_the_screen_is_on() {
    // Counts rounds of 8 cycles during one frame.
    let count = |d011: u8| {
        let mut m = machine(&format!(
            "
        * = $1000
        sei
        lda #{d011}
        sta $D011
        lda #0
        sta $02
        sta $03
loop:   inc $02         ; 5
        bne loop        ; 3
        inc $03
        jmp loop
        "
        ));
        m.run_frames(2);
        let read = |m: &Machine| u32::from(m.ram(3)) * 256 + u32::from(m.ram(2));
        let start = read(&m);
        m.run_frames(10);
        (read(&m) - start) / 10
    };
    let (off, on) = (count(0x0B), count(0x1B));
    // 25 bad lines take 40-43 of the 19656 cycles each.
    let stolen = (off - on) * 8;
    assert!((25 * 40..=25 * 43 + 16).contains(&stolen), "{stolen}");
}
