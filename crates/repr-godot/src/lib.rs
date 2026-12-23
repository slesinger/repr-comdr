//! GDExtension entry point. Keeps Godot types at the edge: all logic lives in
//! `c64-hw`, this crate only converts to/from Variants.

use c64_hw::alternatives;
use c64_hw::case::{self, Case};
use c64_hw::d64::Disk;
use c64_hw::disk_tools;
use c64_hw::docs::{DocIndex, DocLink};
use c64_hw::effort::{self, Ledger};
use c64_hw::firmware::Firmware;
use c64_hw::hints::{self, Advice};
use c64_hw::machine::{CYCLES_PER_FRAME, Cartridge};
use c64_hw::save;
use c64_hw::tape::Tape;
use c64_hw::{Audio, CaseOutcome, Install, LogicLevel, Screen, Simulation, TapeMotor, builtin};
use godot::prelude::*;

struct ReprComdr;

#[gdextension]
unsafe impl ExtensionLibrary for ReprComdr {}

/// One repair job on the bench.
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct RepairBench {
    case: Option<Case>,
    sim: Option<Simulation>,
    effort: Option<Ledger>,
    /// Hints Petr has already given in this case (indices).
    hints_given: Vec<usize>,
    /// ROM contents for the board, kept from job to job.
    #[init(val = Firmware::open())]
    firmware: std::sync::Arc<Firmware>,
    /// The disk for the 1541-II: our tools or the player's own image. While
    /// the drive is plugged in, the disk is in there.
    #[init(val = disk_tools::disk())]
    disk: Disk,
    /// The cassette for the datasette, in the same way.
    #[init(val = disk_tools::tape())]
    tape: Tape,
    #[init(val = DocIndex::builtin())]
    docs: DocIndex,
    base: Base<RefCounted>,
}

fn disk_name(ok: bool) -> &'static str {
    if ok { "ok" } else { "no_answer" }
}

fn tape_name(m: TapeMotor) -> &'static str {
    match m {
        TapeMotor::Ok => "ok",
        TapeMotor::Dead => "dead",
        TapeMotor::AlwaysOn => "always_on",
    }
}

fn outcome_name(o: Option<CaseOutcome>) -> &'static str {
    match o {
        Some(CaseOutcome::Fixed) => "fixed",
        Some(CaseOutcome::PartiallyFixed) => "partially_fixed",
        _ => "not_fixed",
    }
}

fn link_dicts(links: &[DocLink]) -> Array<VarDictionary> {
    let mut out = Array::new();
    for l in links {
        let mut d = VarDictionary::new();
        d.set("title", l.title.as_str());
        d.set("kind", l.kind.as_str());
        d.set("url", l.url.as_str());
        out.push(&d);
    }
    out
}

fn screen_name(s: Screen) -> &'static str {
    match s {
        Screen::NoSignal => "no_signal",
        Screen::Black => "black",
        Screen::Garbage => "garbage",
        Screen::Ready => "ready",
        Screen::Emulated => "emulated",
    }
}

fn audio_name(a: Audio) -> &'static str {
    match a {
        Audio::Silent => "silent",
        Audio::Ok => "ok",
        Audio::FilterFault => "filter",
        Audio::Garbled => "garbled",
    }
}

fn level_name(l: LogicLevel) -> &'static str {
    match l {
        LogicLevel::Low => "low",
        LogicLevel::High => "high",
        LogicLevel::Pulsing => "pulsing",
        LogicLevel::Floating => "floating",
    }
}

#[godot_api]
impl RepairBench {
    /// IDs of all built-in cases.
    #[func]
    fn case_ids() -> PackedStringArray {
        builtin::cases()
            .iter()
            .map(|c| GString::from(c.id.as_str()))
            .collect()
    }

    /// Names of the difficulty levels; index 0 = level 1.
    #[func]
    fn difficulty_names() -> PackedStringArray {
        c64_hw::case::DIFFICULTY_NAMES
            .iter()
            .map(|n| GString::from(*n))
            .collect()
    }

    /// Case ids a random job at `level` (1-based) draws from: that level,
    /// else the nearest level below, else above, that has cases.
    #[func]
    fn case_ids_for_difficulty(level: i64) -> PackedStringArray {
        let level = u8::try_from(level.clamp(0, 255)).unwrap_or(0);
        c64_hw::case::ids_for_difficulty(&builtin::cases(), level)
            .iter()
            .map(|id| GString::from(id.as_str()))
            .collect()
    }

    /// Load a case onto the bench (machine powered off). Returns false if unknown.
    #[func]
    fn load_case(&mut self, id: GString) -> bool {
        let Some(case) = builtin::case(&id.to_string()) else {
            return false;
        };
        let Some(mut sim) = case.start() else {
            return false;
        };
        sim.set_firmware(self.firmware.clone());
        self.take_disk();
        self.sim = Some(sim);
        self.effort = Some(Ledger::for_case(&case));
        self.hints_given.clear();
        self.case = Some(case);
        true
    }

    /// The job as text for the save file (#135), "" = no job.
    #[func]
    fn save_job(&self) -> GString {
        let (Some(case), Some(sim), Some(effort)) = (&self.case, &self.sim, &self.effort) else {
            return GString::new();
        };
        GString::from(save::write(case, sim, effort, &self.hints_given).as_str())
    }

    /// Carry on with a job from `save_job`; the machine comes switched off.
    /// False if the text cannot be used, then nothing changes.
    #[func]
    fn restore_job(&mut self, text: GString) -> bool {
        let Some(mut job) = save::read(&text.to_string()) else {
            return false;
        };
        job.sim.set_firmware(self.firmware.clone());
        self.take_disk();
        self.sim = Some(job.sim);
        self.effort = Some(job.effort);
        self.hints_given = job.hints_given;
        self.case = Some(job.case);
        true
    }

    #[func]
    fn case_info(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let Some(c) = &self.case {
            d.set("id", c.id.as_str());
            d.set("title", c.title.as_str());
            d.set("customer", c.customer.as_str());
            d.set("difficulty", i64::from(c.difficulty));
        }
        d
    }

    /// The case scraped or corroded this part's marking off (#21).
    fn unreadable(&self, designator: &str) -> bool {
        self.case
            .as_ref()
            .is_some_and(|c| c.unreadable.iter().any(|u| u == designator))
    }

    /// Components of the loaded board, for building the 3D scene. A part
    /// with an unreadable marking comes with an empty "part".
    #[func]
    fn components(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        let Some(sim) = &self.sim else { return out };
        for c in &sim.board().components {
            let mut d = VarDictionary::new();
            d.set("designator", c.designator.as_str());
            let unreadable = self.unreadable(&c.designator);
            d.set("part", if unreadable { "" } else { c.part.as_str() });
            d.set("unreadable", unreadable);
            d.set("off_board", c.off_board);
            d.set("plugged", effort::is_plugged(c));
            d.set("inside", c.inside.as_deref().unwrap_or(""));
            d.set("connector", c.kind == c64_hw::ComponentKind::Connector);
            d.set("pos_mm", Vector2::new(c.pos_mm[0], c.pos_mm[1]));
            d.set("size_mm", Vector2::new(c.size_mm[0], c.size_mm[1]));
            d.set("verified", c.verified);
            d.set("leads", effort::lead_count(c).map_or(0, i64::from));
            d.set("takes_socket", effort::takes_socket(c));
            let sources: PackedStringArray = c
                .sources
                .iter()
                .map(|k| {
                    GString::from(
                        sim.board()
                            .sources
                            .get(k)
                            .map_or(k.as_str(), |v| v.as_str()),
                    )
                })
                .collect();
            d.set("sources", &sources);
            let mut pins = Array::<VarDictionary>::new();
            for p in &c.pins {
                let mut pd = VarDictionary::new();
                pd.set("number", p.number as i64);
                pd.set("name", p.name.as_str());
                pd.set("pad", p.pad.as_deref().unwrap_or(""));
                pd.set("sourced", p.src.is_some());
                pins.push(&pd);
            }
            d.set("pins", &pins);
            out.push(&d);
        }
        out
    }

    #[func]
    fn board_size_mm(&self) -> Vector2 {
        self.sim
            .as_ref()
            .map(|s| Vector2::new(s.board().size_mm[0], s.board().size_mm[1]))
            .unwrap_or(Vector2::ZERO)
    }

    #[func]
    fn set_power(&mut self, on: bool) {
        let Some(s) = &mut self.sim else { return };
        if s.is_powered() == on {
            return;
        }
        s.set_power(on);
        if on {
            self.charge("Power on", effort::COST_POWER_ON);
        } else {
            self.charge("Power off", effort::COST_POWER_OFF);
        }
    }

    #[func]
    fn is_powered(&self) -> bool {
        self.sim.as_ref().is_some_and(|s| s.is_powered())
    }

    #[func]
    fn power_led(&self) -> bool {
        self.sim.as_ref().is_some_and(|s| s.power_led())
    }

    /// "off" | "no_signal" | "black" | "garbage" | "ready" | "emulated"
    /// ("emulated": a cartridge program runs, see `frame_rgba`).
    #[func]
    fn screen(&self) -> GString {
        GString::from(match &self.sim {
            Some(s) if s.is_powered() => screen_name(s.screen()),
            _ => "off",
        })
    }

    /// Text lines on the screen while a program runs (for tests and hints).
    #[func]
    fn screen_text(&self) -> PackedStringArray {
        self.sim
            .as_ref()
            .and_then(|s| s.machine())
            .map(|m| {
                m.screen_text()
                    .iter()
                    .map(|l| GString::from(l.as_str()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The TV's picture has its colours. True while there is no picture.
    #[func]
    fn colour(&self) -> bool {
        self.sim.as_ref().is_none_or(|s| s.symptoms().colour)
    }

    /// The lid of the RF modulator is off.
    #[func]
    fn lid_off(&self) -> bool {
        self.sim.as_ref().is_some_and(Simulation::lid_off)
    }

    /// Take the lid off the RF modulator, or put it back. "" or the reason.
    #[func]
    fn set_lid(&mut self, off: bool) -> GString {
        match self.sim.as_mut().map(|s| s.set_lid(off)) {
            None => GString::from("no case loaded"),
            Some(Ok(())) => {
                if off {
                    self.charge("Open the modulator", effort::COST_LID);
                }
                GString::new()
            }
            Some(Err(e)) => GString::from(e.as_str()),
        }
    }

    /// "off" | "dead_keys" | "ok": typing at READY works for every key.
    /// "off" also while the machine does not reach READY.
    #[func]
    fn keyboard(&self) -> GString {
        GString::from(match self.sim.as_ref() {
            Some(s) if s.is_powered() && s.screen() == Screen::Ready => {
                if s.keyboard_ok() {
                    "ok"
                } else {
                    "dead_keys"
                }
            }
            _ => "off",
        })
    }

    /// "off" | "no_answer" | "ok": a disk drive on the serial port answers.
    /// "off" also while the machine does not reach READY.
    #[func]
    fn disk(&self) -> GString {
        GString::from(match self.at_ready() {
            Some(s) => disk_name(s.disk_ok()),
            None => "off",
        })
    }

    /// "off" | "dead" | "always_on" | "ok": the motor of a datasette on the
    /// cassette port. "off" also while the machine does not reach READY.
    #[func]
    fn tape(&self) -> GString {
        GString::from(match self.at_ready() {
            Some(s) => tape_name(s.tape_motor()),
            None => "off",
        })
    }

    /// Plug our test harness (loopback plugs) in or out, machine off.
    /// Press (`down`) or release a key of the C64 keyboard matrix.
    #[func]
    fn key(&mut self, column: i64, row: i64, down: bool) {
        if let Some(s) = self.sim.as_mut() {
            s.set_key(column.clamp(0, 7) as usize, row.clamp(0, 7) as usize, down);
        }
    }

    /// "" or the reason.
    #[func]
    fn set_harness(&mut self, on: bool) -> GString {
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        match s.set_harness(on) {
            Ok(()) => {
                if on {
                    self.charge("Plug test harness", effort::COST_CARTRIDGE);
                }
                GString::new()
            }
            Err(e) => GString::from(e.as_str()),
        }
    }

    #[func]
    fn has_harness(&self) -> bool {
        self.sim.as_ref().is_some_and(|s| s.has_harness())
    }

    /// "off" | "silent" | "ok" | "filter" (plays, but the SID filter is off)
    /// | "garbled" (plays, but wrong notes)
    #[func]
    fn audio(&self) -> GString {
        GString::from(match &self.sim {
            Some(s) if s.is_powered() => audio_name(s.audio()),
            _ => "off",
        })
    }

    /// DC volts at a pin, or NAN if the pin is not modelled.
    #[func]
    fn measure_dc(&mut self, designator: GString, pin: i64) -> f64 {
        let r = self.with_pin(&designator, pin, |s, d, p| {
            s.measure_dc(d, p).map(f64::from)
        });
        if r.is_some() {
            self.charge(format!("DC V {designator} pin {pin}"), effort::COST_MEASURE);
        }
        r.unwrap_or(f64::NAN)
    }

    /// AC volts at a pin, or NAN if the pin is not modelled.
    #[func]
    fn measure_ac(&mut self, designator: GString, pin: i64) -> f64 {
        let r = self.with_pin(&designator, pin, |s, d, p| {
            s.measure_ac(d, p).map(f64::from)
        });
        if r.is_some() {
            self.charge(format!("AC V {designator} pin {pin}"), effort::COST_MEASURE);
        }
        r.unwrap_or(f64::NAN)
    }

    /// DC amps through a supply lead (ammeter in series at the power
    /// socket), or NAN where the meter cannot go in series.
    #[func]
    fn measure_current(&mut self, designator: GString, pin: i64) -> f64 {
        let r = self.with_pin(&designator, pin, |s, d, p| {
            s.measure_current(d, p).map(f64::from)
        });
        if r.is_some() {
            self.charge(
                format!("Current {designator} pin {pin}"),
                effort::COST_MEASURE,
            );
        }
        r.unwrap_or(f64::NAN)
    }

    /// Touch a part with a finger: its body temperature in °C (the UI turns
    /// it into cold / warm / hot), NAN for an unknown part.
    #[func]
    fn touch(&mut self, designator: GString) -> f64 {
        let Some(s) = self.sim.as_ref() else {
            return f64::NAN;
        };
        let d = designator.to_string();
        if s.board().component(&d).is_none() {
            return f64::NAN;
        }
        let t = f64::from(s.part_temperature_now_c(&d));
        self.charge(format!("Touch {designator}"), effort::COST_MEASURE);
        t
    }

    /// Ohms from a pin to GND with the power off: INF for an open circuit
    /// ("OL"), NAN if the pin is not modelled or the board is powered.
    #[func]
    fn measure_ohms(&mut self, designator: GString, pin: i64) -> f64 {
        let r = self.with_pin(&designator, pin, |s, d, p| s.measure_ohms_to_gnd(d, p));
        if r.is_some() {
            self.charge(format!("Ohms {designator} pin {pin}"), effort::COST_MEASURE);
        }
        match r {
            Some(Some(ohms)) => f64::from(ohms),
            Some(None) => f64::INFINITY,
            None => f64::NAN,
        }
    }

    /// Diode test between a pin and GND with the power off, both ways:
    /// [red on the pin, red on GND] in volts. INF is "OL"; NAN if the pin
    /// is not modelled or the board is powered.
    #[func]
    fn measure_diode(&mut self, designator: GString, pin: i64) -> PackedFloat64Array {
        let r = self.with_pin(&designator, pin, |s, d, p| s.measure_diode_to_gnd(d, p));
        if r.is_some() {
            self.charge(
                format!("Diode {designator} pin {pin}"),
                effort::COST_MEASURE,
            );
        }
        let volts = |v: Option<f32>| v.map_or(f64::INFINITY, f64::from);
        let (a, b) = match r {
            Some((fwd, rev)) => (volts(fwd), volts(rev)),
            None => (f64::NAN, f64::NAN),
        };
        PackedFloat64Array::from(&[a, b][..])
    }

    /// Ohms between two pins (red, black) with the power off: INF for "OL",
    /// NAN if a pin is not modelled or the board is powered.
    #[func]
    fn measure_ohms_between(
        &mut self,
        red: GString,
        red_pin: i64,
        black: GString,
        black_pin: i64,
    ) -> f64 {
        let r = self.with_pins(&red, red_pin, &black, black_pin, |s, a, b| {
            s.measure_ohms(a, b)
        });
        if r.is_some() {
            self.charge(
                format!("Ohms {red} pin {red_pin} to {black} pin {black_pin}"),
                effort::COST_MEASURE,
            );
        }
        match r {
            Some(Some(ohms)) => f64::from(ohms),
            Some(None) => f64::INFINITY,
            None => f64::NAN,
        }
    }

    /// Diode test between two pins with the power off, both ways:
    /// [red on the first pin, red on the second] in volts. INF is "OL";
    /// NAN if a pin is not modelled or the board is powered.
    #[func]
    fn measure_diode_between(
        &mut self,
        red: GString,
        red_pin: i64,
        black: GString,
        black_pin: i64,
    ) -> PackedFloat64Array {
        let r = self.with_pins(&red, red_pin, &black, black_pin, |s, a, b| {
            Ok::<_, c64_hw::sim::MeasureError>((s.measure_diode(a, b)?, s.measure_diode(b, a)?))
        });
        if r.is_some() {
            self.charge(
                format!("Diode {red} pin {red_pin} to {black} pin {black_pin}"),
                effort::COST_MEASURE,
            );
        }
        let volts = |v: Option<f32>| v.map_or(f64::INFINITY, f64::from);
        let (a, b) = match r {
            Some((fwd, rev)) => (volts(fwd), volts(rev)),
            None => (f64::NAN, f64::NAN),
        };
        PackedFloat64Array::from(&[a, b][..])
    }

    /// What the multimeter shows with its probes left where they are, free:
    /// moving a probe or the switch is charged by the `measure_*` calls.
    /// Modes "dc", "ac", "ohm", "diode" (red to black) and "amp"; `black`
    /// "" is GND. INF is "OL", NAN is no reading (e.g. ohms with power on).
    #[func]
    fn meter(
        &self,
        mode: GString,
        red: GString,
        red_pin: i64,
        black: GString,
        black_pin: i64,
    ) -> f64 {
        let to_gnd = black.is_empty();
        let volts = |f: fn(&Simulation, &str, u8) -> Result<f32, c64_hw::sim::MeasureError>| {
            let r = self.with_pin(&red, red_pin, f)?;
            if to_gnd {
                return Some(f64::from(r));
            }
            Some(f64::from(r - self.with_pin(&black, black_pin, f)?))
        };
        let or_ol = |v: Option<f32>| v.map_or(f64::INFINITY, f64::from);
        match mode.to_string().as_str() {
            "dc" => volts(Simulation::measure_dc),
            "ac" => volts(Simulation::measure_ac).map(f64::abs),
            "ohm" if to_gnd => self
                .with_pin(&red, red_pin, Simulation::measure_ohms_to_gnd)
                .map(or_ol),
            "ohm" => self
                .with_pins(&red, red_pin, &black, black_pin, |s, a, b| {
                    s.measure_ohms(a, b)
                })
                .map(or_ol),
            "diode" if to_gnd => self
                .with_pin(&red, red_pin, Simulation::measure_diode_to_gnd)
                .map(|(fwd, _)| or_ol(fwd)),
            "diode" => self
                .with_pins(&red, red_pin, &black, black_pin, |s, a, b| {
                    s.measure_diode(a, b)
                })
                .map(or_ol),
            "amp" => self
                .with_pin(&red, red_pin, Simulation::measure_current)
                .map(f64::from),
            _ => None,
        }
        .unwrap_or(f64::NAN)
    }

    /// The light of a logic probe left on a pin, free (see `probe_logic`).
    #[func]
    fn logic_level(&self, designator: GString, pin: i64) -> GString {
        self.with_pin(&designator, pin, |s, d, p| {
            s.probe_logic(d, p).map(level_name)
        })
        .map(GString::from)
        .unwrap_or_default()
    }

    /// "low" | "high" | "pulsing" | "floating", or "" if not modelled.
    #[func]
    fn probe_logic(&mut self, designator: GString, pin: i64) -> GString {
        let r = self.with_pin(&designator, pin, |s, d, p| {
            s.probe_logic(d, p).map(level_name)
        });
        if r.is_some() {
            self.charge(
                format!("Logic probe {designator} pin {pin}"),
                effort::COST_PROBE,
            );
        }
        r.map(GString::from).unwrap_or_default()
    }

    /// Plug the diagnostic cartridge in (machine off). "" or the reason.
    #[func]
    fn insert_diag_cart(&mut self) -> GString {
        self.insert_cart(GString::from("diag"))
    }

    /// Plug one of our cartridges in (machine off): "diag" (diagnostic) or
    /// "sid" (SID test). One port: it replaces any cartridge in it.
    /// "" or the reason.
    #[func]
    fn insert_cart(&mut self, kind: GString) -> GString {
        let cart = match kind.to_string().as_str() {
            "diag" => Cartridge::diagnostic(),
            "sid" => Cartridge::sid_test(),
            k => return GString::from(format!("unknown cartridge {k}").as_str()),
        };
        self.plug_cart(cart)
    }

    /// Plug in a cartridge from an image file (machine off): .crt, or a raw
    /// 8 or 16 KB dump. "" or the reason.
    #[func]
    fn insert_cart_file(&mut self, name: GString, data: PackedByteArray) -> GString {
        match Cartridge::from_file(&name.to_string(), data.as_slice()) {
            Ok(c) => self.plug_cart(c),
            Err(e) => GString::from(e.as_str()),
        }
    }

    /// Name of the cartridge in the port, "" = none.
    #[func]
    fn cart_name(&self) -> GString {
        let cart = self.sim.as_ref().and_then(|s| s.cartridge());
        GString::from(cart.map_or("", |c| c.name.as_str()))
    }

    /// The cartridge in the port has a Freeze and a Reset button.
    #[func]
    fn cart_is_freezer(&self) -> bool {
        let cart = self.sim.as_ref().and_then(|s| s.cartridge());
        cart.is_some_and(Cartridge::is_freezer)
    }

    /// Hold or let go of the cartridge's Freeze button.
    #[func]
    fn freeze_button(&mut self, down: bool) {
        if let Some(s) = self.sim.as_mut() {
            s.set_freeze(down);
        }
    }

    /// Press the cartridge's Reset button.
    #[func]
    fn reset_button(&mut self) {
        if let Some(s) = self.sim.as_mut() {
            s.press_reset();
        }
    }

    /// The player's ROM images, used from the next power-on; empty = our open
    /// firmware (which has no BASIC). "" or what is wrong with them, then
    /// nothing changes.
    #[func]
    fn set_roms(
        &mut self,
        basic: PackedByteArray,
        kernal: PackedByteArray,
        chargen: PackedByteArray,
    ) -> GString {
        match Firmware::from_images(basic.as_slice(), kernal.as_slice(), chargen.as_slice()) {
            Ok(fw) => {
                self.firmware = std::sync::Arc::new(fw);
                if let Some(s) = self.sim.as_mut() {
                    s.set_firmware(self.firmware.clone());
                }
                GString::new()
            }
            Err(e) => GString::from(e.as_str()),
        }
    }

    /// The ROMs hold a real KERNAL and BASIC.
    #[func]
    fn has_basic(&self) -> bool {
        self.firmware.has_basic()
    }

    /// Plug the 1541-II into the serial port, which switches it on, or pull
    /// it out. The disk keeps what was saved on it. "" or the reason.
    #[func]
    fn connect_drive(&mut self, on: bool) -> GString {
        self.take_disk();
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        if on {
            s.connect_drive(Some(self.disk.clone()));
            self.charge("Plug in the disk drive", effort::COST_CARTRIDGE);
        } else {
            s.disconnect_drive();
        }
        GString::new()
    }

    /// The drive: connected, light, motor (turning), status (what channel 15
    /// says), disk (its name), files.
    #[func]
    fn drive_state(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        let drive = self.sim.as_ref().and_then(Simulation::drive);
        d.set("connected", drive.is_some());
        d.set("light", drive.is_some_and(|x| x.light()));
        d.set("motor", drive.is_some_and(|x| x.motor()));
        let status = drive.map(|x| x.status_text()).unwrap_or_default();
        d.set("status", &GString::from(status.as_str()));
        let disk = drive.and_then(|x| x.disk()).unwrap_or(&self.disk);
        let name = String::from_utf8_lossy(disk.name()).trim_end().to_string();
        d.set("disk", &GString::from(name.as_str()));
        d.set("files", disk.entries().len() as i64);
        d
    }

    /// The player's own .d64 for the drive; no data brings our tools disk
    /// back. "" or the reason, then the disk stays.
    #[func]
    fn set_own_disk(&mut self, data: PackedByteArray) -> GString {
        let disk = if data.is_empty() {
            disk_tools::disk()
        } else {
            match Disk::from_file(data.as_slice()) {
                Ok(d) => d,
                Err(e) => return GString::from(e.as_str()),
            }
        };
        self.disk = disk.clone();
        if let Some(s) = self.sim.as_mut() {
            s.insert_disk(Some(disk));
        }
        GString::new()
    }

    /// Plug the datasette into the cassette port or pull it out. "" or the
    /// reason.
    #[func]
    fn connect_deck(&mut self, on: bool) -> GString {
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        if on {
            s.connect_deck(self.tape.clone());
            self.charge("Plug in the datasette", effort::COST_CARTRIDGE);
        } else {
            s.disconnect_deck();
        }
        GString::new()
    }

    /// Press a key of the datasette: "play", "stop" or "rewind".
    #[func]
    fn deck_key(&mut self, key: GString) {
        let Some(d) = self.sim.as_mut().and_then(Simulation::deck_mut) else {
            return;
        };
        match key.to_string().as_str() {
            "play" => d.set_play(true),
            "rewind" => d.rewind(),
            _ => d.set_play(false),
        }
    }

    /// The datasette: connected, play (the key is down), turning, position
    /// (0 to 1), tape (its name), seconds (playing time).
    #[func]
    fn deck_state(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        let deck = self.sim.as_ref().and_then(Simulation::deck);
        d.set("connected", deck.is_some());
        d.set("play", deck.is_some_and(|x| x.play()));
        d.set("turning", deck.is_some_and(|x| x.turning()));
        d.set("position", deck.map_or(0.0, |x| x.position()));
        d.set("tape", &GString::from(self.tape.name.as_str()));
        d.set("seconds", self.tape.seconds());
        d
    }

    /// The player's own .tap image; no data brings our cassette back. "" or
    /// the reason, then the cassette stays.
    #[func]
    fn set_own_tape(&mut self, name: GString, data: PackedByteArray) -> GString {
        self.tape = if data.is_empty() {
            disk_tools::tape()
        } else {
            match Tape::from_file(&name.to_string(), data.as_slice()) {
                Ok(t) => t,
                Err(e) => return GString::from(e.as_str()),
            }
        };
        if let Some(d) = self.sim.as_mut().and_then(Simulation::deck_mut) {
            d.insert(self.tape.clone());
        }
        GString::new()
    }

    /// Open the keyboard and clean its contacts (machine off). "" or the
    /// reason.
    #[func]
    fn clean_keyboard(&mut self) -> GString {
        match self.sim.as_mut().map(Simulation::clean_keyboard) {
            None => GString::from("no case loaded"),
            Some(Ok(_)) => {
                self.charge("Clean KB1 contacts", effort::COST_CLEAN_KEYS);
                GString::new()
            }
            Some(Err(e)) => GString::from(e.as_str()),
        }
    }

    /// Contact cleaner on a connector or a chip's socket (machine off). ""
    /// or the reason. Charged whether the contacts were bad or not.
    #[func]
    fn clean_contacts(&mut self, designator: GString) -> GString {
        let d = designator.to_string();
        match self.sim.as_mut().map(|s| s.clean_contacts(&d)) {
            None => GString::from("no case loaded"),
            Some(Ok(_)) => {
                self.charge(
                    format!("Contact cleaner on {d}"),
                    effort::COST_CLEAN_CONTACTS,
                );
                GString::new()
            }
            Some(Err(e)) => GString::from(e.as_str()),
        }
    }

    /// A joystick in control port 1 or 2: `bits` = up 1, down 2, left 4,
    /// right 8, fire 16; 0 lets go of everything.
    #[func]
    fn joystick(&mut self, port: i64, bits: i64) {
        if let Some(s) = self.sim.as_mut() {
            s.set_joystick(if port == 1 { 1 } else { 2 }, bits as u8 & 0x1F);
        }
    }

    /// Hold or let go of the RESTORE key (not in the keyboard matrix).
    #[func]
    fn restore_key(&mut self, down: bool) {
        if let Some(s) = self.sim.as_mut() {
            s.set_restore(down);
        }
    }

    /// Which cartridge is plugged in: "diag", "sid", "own" or "".
    #[func]
    fn cart_kind(&self) -> GString {
        let Some(name) = self
            .sim
            .as_ref()
            .and_then(|s| s.cartridge())
            .map(|c| c.name.clone())
        else {
            return GString::new();
        };
        GString::from(if name == Cartridge::diagnostic().name {
            "diag"
        } else if name == Cartridge::sid_test().name {
            "sid"
        } else {
            "own"
        })
    }

    /// Pull the cartridge (machine off). "" or the reason.
    #[func]
    fn remove_cart(&mut self) -> GString {
        match self.sim.as_mut().map(Simulation::remove_cartridge) {
            None => GString::from("no case loaded"),
            Some(Ok(())) => GString::new(),
            Some(Err(e)) => GString::from(e.as_str()),
        }
    }

    #[func]
    fn has_cart(&self) -> bool {
        self.sim.as_ref().is_some_and(|s| s.cartridge().is_some())
    }

    /// The 6510 is clocked and runs a program (KERNAL or cartridge).
    #[func]
    fn is_running(&self) -> bool {
        self.sim.as_ref().is_some_and(|s| s.machine().is_some())
    }

    /// Run until the machine has booted (2 s of 6510 time), like a customer
    /// waiting before judging the screen. For tests and quick checks.
    #[func]
    fn boot(&mut self) {
        if let Some(s) = &mut self.sim {
            s.settle();
        }
    }

    /// Let `seconds` pass on the bench (parts warm up or cool down, the
    /// machine runs). Costs 1 effort point per started minute.
    #[func]
    fn wait(&mut self, seconds: f64) {
        let Some(s) = &mut self.sim else { return };
        let frames = (seconds.max(0.0) * 50.0).round() as u64;
        s.run(frames * CYCLES_PER_FRAME);
        let minutes = (seconds / 60.0).ceil().max(1.0) as u32;
        self.charge(format!("Wait {seconds:.0} s"), minutes);
    }

    /// Sniff close to a part (#29): {smell, strong}. smell is "nothing",
    /// "warm_dust", "hot_plastic", "electrolyte" or "burnt"; strong = it
    /// comes from this part, not drifting over from a neighbour.
    #[func]
    fn sniff(&mut self, designator: GString) -> VarDictionary {
        let mut d = VarDictionary::new();
        let Some(s) = self.sim.as_ref() else { return d };
        let (smell, strong) = s.sniff(&designator.to_string());
        d.set("smell", smell.name());
        d.set("strong", strong);
        self.charge(format!("Sniff {designator}"), effort::COST_MEASURE);
        d
    }

    /// Sniff over the whole board (#82): designator -> smell (see `sniff`)
    /// for every part that smells. Costs like one sniff.
    #[func]
    fn sniff_board(&mut self) -> VarDictionary {
        let mut d = VarDictionary::new();
        let Some(s) = self.sim.as_ref() else { return d };
        for (designator, smell) in s.smells() {
            d.set(designator, smell.name());
        }
        self.charge("Sniff over the board", effort::COST_MEASURE);
        d
    }

    /// Look at a part under the magnifier (#39): visible defects, one per
    /// line; empty = looks fine.
    #[func]
    fn inspect(&mut self, designator: GString) -> PackedStringArray {
        let Some(s) = self.sim.as_ref() else {
            return PackedStringArray::new();
        };
        let lines: PackedStringArray = s
            .inspect(&designator.to_string())
            .iter()
            .map(|l| GString::from(l.as_str()))
            .collect();
        self.charge(format!("Magnify {designator}"), effort::COST_MEASURE);
        lines
    }

    /// Oscilloscope trace on a pin: `columns` points (x = min V, y = max V)
    /// over `window_s` seconds; empty if the pin is not modelled. Free: the
    /// probe is charged once with `use_scope`.
    #[func]
    fn scope(
        &self,
        designator: GString,
        pin: i64,
        window_s: f64,
        columns: i64,
    ) -> PackedVector2Array {
        let (Some(s), Ok(pin)) = (self.sim.as_ref(), u8::try_from(pin)) else {
            return PackedVector2Array::new();
        };
        s.scope(
            &designator.to_string(),
            pin,
            window_s,
            columns.clamp(1, 2000) as usize,
        )
        .map(|tr| tr.iter().map(|(lo, hi)| Vector2::new(*lo, *hi)).collect())
        .unwrap_or_default()
    }

    /// Like `scope`, but triggered by another pin, so that two channels show
    /// the same moment.
    #[func]
    fn scope_triggered(
        &self,
        trigger: GString,
        trigger_pin: i64,
        designator: GString,
        pin: i64,
        window_s: f64,
        columns: i64,
    ) -> PackedVector2Array {
        let (Some(s), Ok(trigger_pin), Ok(pin)) = (
            self.sim.as_ref(),
            u8::try_from(trigger_pin),
            u8::try_from(pin),
        ) else {
            return PackedVector2Array::new();
        };
        s.scope_triggered(
            (&trigger.to_string(), trigger_pin),
            &designator.to_string(),
            pin,
            window_s,
            columns.clamp(1, 2000) as usize,
        )
        .map(|tr| tr.iter().map(|(lo, hi)| Vector2::new(*lo, *hi)).collect())
        .unwrap_or_default()
    }

    /// Hooking the scope probe onto a pin costs like one probe reading.
    #[func]
    fn use_scope(&mut self, designator: GString, pin: i64) {
        self.charge(
            format!("Scope on {designator} pin {pin}"),
            effort::COST_PROBE,
        );
    }

    /// Switching the thermal camera on costs like one reading.
    #[func]
    fn use_thermal_camera(&mut self) {
        self.charge("Thermal camera", effort::COST_MEASURE);
    }

    /// Picking up a cleaning tool and using it (#97); `tool` names it in the
    /// work log.
    #[func]
    fn use_cleaning_tool(&mut self, tool: GString) {
        self.charge(format!("Clean: {tool}"), effort::COST_MEASURE);
    }

    /// Body temperature of every part now, °C: designator -> float. For the
    /// thermal camera (#22).
    #[func]
    fn temperatures(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let Some(s) = &self.sim {
            for c in &s.board().components {
                d.set(
                    c.designator.as_str(),
                    f64::from(s.part_temperature_now_c(&c.designator)),
                );
            }
        }
        d
    }

    /// Damage visible without a tool (#81): designator -> "scorch" (soot
    /// after a part got very hot) or "residue" (leaked electrolyte). Free.
    #[func]
    fn glance(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let Some(s) = &self.sim {
            for (part, g) in s.glance() {
                d.set(part.as_str(), g.name());
            }
        }
        d
    }

    /// Run the machine for one PAL frame (1/50 s of 6510 time).
    #[func]
    fn run_frame(&mut self) {
        if let Some(s) = &mut self.sim {
            s.run(CYCLES_PER_FRAME);
        }
    }

    /// Sound from the A/V socket since the last call: mono samples, -1..1,
    /// at `audio_rate` Hz.
    #[func]
    fn take_audio(&mut self) -> PackedFloat32Array {
        self.sim
            .as_mut()
            .map(|s| PackedFloat32Array::from(s.take_audio().as_slice()))
            .unwrap_or_default()
    }

    #[func]
    fn audio_rate() -> i32 {
        c64_hw::machine::AUDIO_RATE as i32
    }

    /// The TV picture as RGBA8 bytes (see `frame_size`), empty when no
    /// program runs.
    #[func]
    fn frame_rgba(&self) -> PackedByteArray {
        self.sim
            .as_ref()
            .and_then(Simulation::tv_frame)
            .map(|f| PackedByteArray::from(f.rgba.as_slice()))
            .unwrap_or_default()
    }

    #[func]
    fn frame_size() -> Vector2i {
        Vector2i::new(
            c64_hw::machine::FRAME_W as i32,
            c64_hw::machine::FRAME_H as i32,
        )
    }

    /// Replace a component. Returns "" on success, otherwise the reason.
    #[func]
    fn replace(&mut self, designator: GString) -> GString {
        let d = designator.to_string();
        let cost = self.replace_cost(designator);
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        match s.replace(&d) {
            Ok(()) => {
                self.charge(format!("Replace {d}"), u32::try_from(cost).unwrap_or(0));
                GString::new()
            }
            Err(e) => GString::from(e.as_str()),
        }
    }

    /// Resolder one joint (machine off). "" or the reason. Charged whether
    /// the joint was bad or not: the work is the same.
    #[func]
    fn reflow(&mut self, designator: GString, pin: i64) -> GString {
        let d = designator.to_string();
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        let Ok(pin) = u8::try_from(pin) else {
            return GString::from("no such pin");
        };
        match s.reflow(&d, pin) {
            Ok(_) => {
                self.charge(format!("Resolder {d} pin {pin}"), effort::COST_REFLOW);
                GString::new()
            }
            Err(e) => GString::from(e.as_str()),
        }
    }

    /// Solder a wire from a pin to its net (machine off): mends a broken
    /// trace or joint there. "" or the reason.
    #[func]
    fn bridge(&mut self, designator: GString, pin: i64) -> GString {
        let d = designator.to_string();
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        let Ok(pin) = u8::try_from(pin) else {
            return GString::from("no such pin");
        };
        match s.bridge(&d, pin) {
            Ok(_) => {
                self.charge(format!("Wire bridge {d} pin {pin}"), effort::COST_BRIDGE);
                GString::new()
            }
            Err(e) => GString::from(e.as_str()),
        }
    }

    /// Effort points it costs to replace this part (0 if unknown): take it
    /// out (unless it is out already) and fit a known good one.
    #[func]
    fn replace_cost(&self, designator: GString) -> i64 {
        let d = designator.to_string();
        let Some(s) = &self.sim else { return 0 };
        let Some(c) = s.board().component(&d) else {
            return 0;
        };
        let sock = s.is_socketed(&d);
        let out = if s.is_removed(&d) {
            0
        } else {
            effort::remove_cost(c, sock)
        };
        i64::from(out + effort::install_cost(c, sock, false))
    }

    /// Take a part out of the board. Returns "" on success, else the reason.
    #[func]
    fn remove(&mut self, designator: GString) -> GString {
        let d = designator.to_string();
        let cost = self.remove_cost(designator);
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        let verb = match s.board().component(&d) {
            Some(c) if c.kind == c64_hw::ComponentKind::PowerSupply => "Unplug",
            _ if s.is_socketed(&d) => "Pull",
            _ => "Desolder",
        };
        match s.remove(&d) {
            Ok(()) => {
                self.charge(format!("{verb} {d}"), u32::try_from(cost).unwrap_or(0));
                GString::new()
            }
            Err(e) => GString::from(e.as_str()),
        }
    }

    /// Put the removed part back (`new_part` false) or a known good one,
    /// optionally soldering a socket in first. "" on success, else the reason.
    #[func]
    fn install(&mut self, designator: GString, new_part: bool, fit_socket: bool) -> GString {
        let d = designator.to_string();
        let cost = self.install_cost(designator, fit_socket);
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        let sock = fit_socket && !s.is_socketed(&d);
        match s.install(
            &d,
            Install {
                new_part,
                fit_socket: sock,
            },
        ) {
            Ok(()) => {
                let what = match (new_part, sock) {
                    (true, true) => format!("Socket + new {d}"),
                    (true, false) => format!("Fit new {d}"),
                    (false, true) => format!("Socket + refit {d}"),
                    (false, false) => format!("Refit {d}"),
                };
                self.charge(what, u32::try_from(cost).unwrap_or(0));
                GString::new()
            }
            Err(e) => GString::from(e.as_str()),
        }
    }

    /// The other parts that go into this place (#134): id, name, about and
    /// cost of each, and "original" once one of them is in.
    #[func]
    fn alternatives(&self, designator: GString) -> Array<VarDictionary> {
        let mut out = Array::new();
        let d = designator.to_string();
        let Some((s, c)) = self
            .sim
            .as_ref()
            .and_then(|s| Some((s, s.board().component(&d)?)))
        else {
            return out;
        };
        let cost = effort::alternative_cost(c, s.is_removed(&d), s.is_socketed(&d));
        let now = s.alternative(&d);
        let mut add = |id: &str, name: &str, about: &str| {
            let mut e = VarDictionary::new();
            e.set("id", id);
            e.set("name", name);
            e.set("about", about);
            e.set("cost", i64::from(cost));
            out.push(&e);
        };
        for a in alternatives::for_part(&d).filter(|a| Some(*a) != now) {
            add(a.id, a.name, a.about);
        }
        if now.is_some() {
            add(alternatives::ORIGINAL, "Original part", c.part.as_str());
        }
        out
    }

    /// Name of the alternative part in this place, "" = the original.
    #[func]
    fn alternative(&self, designator: GString) -> GString {
        let s = self.sim.as_ref();
        let a = s.and_then(|s| s.alternative(&designator.to_string()));
        GString::from(a.map_or("", |a| a.name))
    }

    /// Fit one of `alternatives`. "" or the reason.
    #[func]
    fn fit_alternative(&mut self, designator: GString, id: GString) -> GString {
        let (d, id) = (designator.to_string(), id.to_string());
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        let cost = s.board().component(&d).map_or(0, |c| {
            effort::alternative_cost(c, s.is_removed(&d), s.is_socketed(&d))
        });
        match s.fit_alternative(&d, &id) {
            Ok(()) => {
                let name = alternatives::by_id(&id).map_or("original part", |a| a.name);
                self.charge(format!("Fit {name} as {d}"), cost);
                GString::new()
            }
            Err(e) => GString::from(e.as_str()),
        }
    }

    /// Effort points for `try_chip`: into the other machine's socket and out
    /// again, plus desoldering and refitting when it sits in our board.
    #[func]
    fn try_chip_cost(&self, designator: GString) -> i64 {
        let swaps = 2 * i64::from(effort::COST_SOCKET_SWAP);
        if self.is_removed(designator.clone()) {
            return swaps;
        }
        swaps + self.remove_cost(designator.clone()) + self.install_cost(designator, false)
    }

    /// Try a chip in another, working C64 (#87) and put it back where it was.
    /// {error} or {screen, audio, keyboard, disk, tape, good}: how that machine behaved.
    #[func]
    fn try_chip(&mut self, designator: GString) -> VarDictionary {
        let cost = self.try_chip_cost(designator.clone());
        let d = designator.to_string();
        let mut out = VarDictionary::new();
        let Some(s) = self.sim.as_mut() else {
            return out;
        };
        let was_in = !s.is_removed(&d);
        let tried =
            if was_in { s.remove(&d) } else { Ok(()) }.and_then(|()| s.try_in_good_machine(&d));
        let back = Install {
            new_part: false,
            fit_socket: false,
        };
        if was_in && s.is_removed(&d) {
            let _ = s.install(&d, back); // it came out a moment ago
        }
        match tried {
            Ok(sym) => {
                out.set("screen", screen_name(sym.screen));
                out.set("audio", audio_name(sym.audio));
                let keys = match (sym.screen, sym.keyboard) {
                    (Screen::Ready, true) => "ok",
                    (Screen::Ready, false) => "dead_keys",
                    _ => "off",
                };
                out.set("keyboard", keys);
                let ready = sym.screen == Screen::Ready;
                out.set("disk", if ready { disk_name(sym.disk) } else { "off" });
                out.set("tape", if ready { tape_name(sym.tape) } else { "off" });
                out.set("good", sym == c64_hw::Symptoms::HEALTHY);
                self.charge(
                    format!("Try {d} in another C64"),
                    u32::try_from(cost).unwrap_or(0),
                );
            }
            Err(e) => out.set("error", e.as_str()),
        }
        out
    }

    /// Effort points to take this part out of the board.
    #[func]
    fn remove_cost(&self, designator: GString) -> i64 {
        let d = designator.to_string();
        self.sim
            .as_ref()
            .and_then(|s| {
                s.board()
                    .component(&d)
                    .map(|c| effort::remove_cost(c, s.is_socketed(&d)))
            })
            .map_or(0, i64::from)
    }

    /// Effort points to put a part into the empty place.
    #[func]
    fn install_cost(&self, designator: GString, fit_socket: bool) -> i64 {
        let d = designator.to_string();
        self.sim
            .as_ref()
            .and_then(|s| {
                s.board()
                    .component(&d)
                    .map(|c| effort::install_cost(c, s.is_socketed(&d), fit_socket))
            })
            .map_or(0, i64::from)
    }

    #[func]
    fn is_removed(&self, designator: GString) -> bool {
        self.sim
            .as_ref()
            .is_some_and(|s| s.is_removed(&designator.to_string()))
    }

    /// The wire in this glass fuse is broken. Free: anyone can see it.
    #[func]
    fn is_blown_fuse(&self, designator: GString) -> bool {
        self.sim
            .as_ref()
            .is_some_and(|s| s.is_blown_fuse(&designator.to_string()))
    }

    #[func]
    fn is_socketed(&self, designator: GString) -> bool {
        self.sim
            .as_ref()
            .is_some_and(|s| s.is_socketed(&designator.to_string()))
    }

    /// Cost of each instrument action, for labelling buttons.
    #[func]
    fn action_costs() -> VarDictionary {
        let mut d = VarDictionary::new();
        d.set("power_on", i64::from(effort::COST_POWER_ON));
        d.set("measure", i64::from(effort::COST_MEASURE));
        d.set("probe", i64::from(effort::COST_PROBE));
        d.set("return_unfixed", i64::from(effort::COST_RETURN_UNFIXED));
        d.set("cartridge", i64::from(effort::COST_CARTRIDGE));
        d.set("socket_swap", i64::from(effort::COST_SOCKET_SWAP));
        d.set("reflow", i64::from(effort::COST_REFLOW));
        d.set("bridge", i64::from(effort::COST_BRIDGE));
        d.set("hint", i64::from(effort::COST_HINT));
        d.set("clean_keys", i64::from(effort::COST_CLEAN_KEYS));
        d.set("lid", i64::from(effort::COST_LID));
        d.set("clean_contacts", i64::from(effort::COST_CLEAN_CONTACTS));
        d
    }

    /// Call Petr (#80): his advice for the next step of the repair. New
    /// advice is charged; repeating the last one or saying that everything
    /// is fixed is free.
    #[func]
    fn call_petr(&mut self) -> GString {
        let (Some(case), Some(sim), Some(ledger)) = (&self.case, &self.sim, &self.effort) else {
            return GString::new();
        };
        let advice = hints::advise(case, sim.faults(), ledger.log(), &self.hints_given);
        let say = match advice {
            Advice::New(i) => {
                let say = case.hints[i].say.clone();
                self.hints_given.push(i);
                self.charge("Call Petr", effort::COST_HINT);
                say
            }
            Advice::Again(i) => format!("As I said: {}", case.hints[i].say),
            Advice::Fixed => "I would say it is fixed. Switch it on, have a look and give it \
                back to the customer."
                .into(),
            Advice::NoIdea => "Now you have surprised me, I have no idea either.".into(),
        };
        GString::from(say.as_str())
    }

    /// Give the machine back to the customer: evaluates, books the effort and
    /// closes the case when fixed. Same result strings as `evaluate`.
    #[func]
    fn hand_back(&mut self) -> GString {
        let outcome = self.sim.as_ref().map(case::evaluate);
        if let (Some(o), Some(l)) = (outcome, self.effort.as_mut()) {
            l.hand_back(o);
        }
        GString::from(outcome_name(outcome))
    }

    /// budget, spent, remaining (negative = over budget), stars (0-3), closed.
    #[func]
    fn effort(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let Some(l) = &self.effort {
            d.set("budget", i64::from(l.budget()));
            d.set("spent", i64::from(l.spent()));
            d.set("remaining", l.remaining());
            d.set("stars", i64::from(l.stars()));
            d.set("closed", l.closed().is_some());
        }
        d
    }

    /// Work log: [{action, cost}], oldest first.
    #[func]
    fn effort_log(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        for e in self.effort.as_ref().map(Ledger::log).unwrap_or_default() {
            let mut d = VarDictionary::new();
            d.set("action", e.action.as_str());
            d.set("cost", i64::from(e.cost));
            out.push(&d);
        }
        out
    }

    /// Documentation links for a part: [{title, kind, url}].
    #[func]
    fn docs(&self, designator: GString) -> Array<VarDictionary> {
        let links = self
            .sim
            .as_ref()
            .and_then(|s| s.board().component(&designator.to_string()))
            .filter(|c| !self.unreadable(&c.designator))
            .map(|c| self.docs.for_component(c))
            .unwrap_or_default();
        link_dicts(&links)
    }

    /// Documentation for the whole board (service manual, schematics...).
    #[func]
    fn board_docs(&self) -> Array<VarDictionary> {
        let links = self
            .sim
            .as_ref()
            .map(|s| self.docs.for_board(&s.board().id))
            .unwrap_or_default();
        link_dicts(&links)
    }

    /// "fixed" | "partially_fixed" | "not_fixed"
    #[func]
    fn evaluate(&self) -> GString {
        GString::from(outcome_name(self.sim.as_ref().map(case::evaluate)))
    }

    #[func]
    fn events(&self) -> PackedStringArray {
        self.sim
            .as_ref()
            .map(|s| {
                s.events()
                    .iter()
                    .map(|e| GString::from(e.as_str()))
                    .collect()
            })
            .unwrap_or_default()
    }
}

impl RepairBench {
    /// Bring the disk back from the drive with what was saved on it.
    fn take_disk(&mut self) {
        let disk = self.sim.as_ref().and_then(|s| s.drive()?.disk());
        if let Some(d) = disk {
            self.disk = d.clone();
        }
    }

    fn plug_cart(&mut self, cart: Cartridge) -> GString {
        let Some(s) = self.sim.as_mut() else {
            return GString::from("no case loaded");
        };
        let label = format!("Plug {}", cart.name);
        match s.insert_cartridge(cart) {
            Ok(()) => {
                self.charge(&label, effort::COST_CARTRIDGE);
                GString::new()
            }
            Err(e) => GString::from(e.as_str()),
        }
    }

    /// The machine, while it is on and shows READY.
    fn at_ready(&self) -> Option<&Simulation> {
        self.sim
            .as_ref()
            .filter(|s| s.is_powered() && s.screen() == Screen::Ready)
    }

    fn charge(&mut self, action: impl Into<String>, cost: u32) {
        if let Some(l) = &mut self.effort {
            l.charge(action, cost);
        }
    }

    fn with_pin<T, E>(
        &self,
        designator: &GString,
        pin: i64,
        f: impl FnOnce(&Simulation, &str, u8) -> Result<T, E>,
    ) -> Option<T> {
        let sim = self.sim.as_ref()?;
        let pin = u8::try_from(pin).ok()?;
        f(sim, &designator.to_string(), pin).ok()
    }

    /// Like `with_pin`, for a reading between two pins (red, black).
    fn with_pins<T, E>(
        &self,
        red: &GString,
        red_pin: i64,
        black: &GString,
        black_pin: i64,
        f: impl FnOnce(&Simulation, (&str, u8), (&str, u8)) -> Result<T, E>,
    ) -> Option<T> {
        let sim = self.sim.as_ref()?;
        let rp = u8::try_from(red_pin).ok()?;
        let bp = u8::try_from(black_pin).ok()?;
        f(sim, (&red.to_string(), rp), (&black.to_string(), bp)).ok()
    }
}
