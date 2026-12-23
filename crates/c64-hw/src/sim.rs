//! Evaluation of a board with faults: rails, signals, symptoms, measurements.
//!
//! First iteration: a functional dependency model at component level. Power
//! is data-driven (rails, fuses, rectifiers, zeners and pass transistors come
//! from the board file with their electrical parameters; a
//! chip counts as powered when every supply pin sees its rail), signals are
//! derived from which chips run. Deliberately simple and deterministic.
//!
//! Whenever the CPU is clocked, a real 6510 runs on the board
//! ([`crate::machine`]): at power-up the simulation hands the bus the health
//! of every chip, and the picture and the logic probe on bus lines then come
//! from what the program actually does: our own open KERNAL from U4, or a
//! cartridge. What the TV shows is judged against a healthy board running in
//! lockstep. Rails, clocks and sound still come from the functional model.
//! See docs/architecture.md.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::board::{Board, ComponentDef, ComponentKind, NetKind};
use crate::d64::Disk;
use crate::drive::{Drive, Pulls};
use crate::fault::{Fault, PinLevel};
use crate::firmware::Firmware;
use crate::machine::{Cartridge, ChipLink, Frame, Machine, Wiring};
use crate::network::{self, Element, Junction, Network};
use crate::sid::FilterCap;
use crate::tape::{Datasette, Tape};

mod alternatives;
mod inspect;
mod load;
mod modulator;
mod scope;
mod signals;
mod smell;
pub use load::{AMBIENT_C, PartLoad};
pub use scope::ScopeColumn;
pub use smell::{SMELL_REACH_MM, Smell};

/// What a logic probe shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicLevel {
    Low,
    High,
    Pulsing,
    /// Not driven by anything (TTL inputs float to ~1.4 V).
    Floating,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Reading {
    DcVolts(f32),
    AcVolts(f32),
    Logic(LogicLevel),
}

/// What the customer's TV shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// No video signal at all (TV shows noise / "no signal").
    NoSignal,
    /// Valid sync, but black picture.
    Black,
    /// Picture, but garbled characters.
    Garbage,
    /// Blue screen with the BASIC READY prompt.
    Ready,
    /// The emulated picture: a cartridge program runs, see
    /// [`Simulation::frame`].
    Emulated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Audio {
    Silent,
    Ok,
    /// Sound plays, but the SID filter is off: filtered music sounds thin,
    /// harsh or loses its sweeps (bad filter capacitor C70/C71).
    FilterFault,
    /// Sound plays, but wrong: notes off key, wrong waveforms or volume
    /// (a SID data leg off the bus corrupts every register write).
    Garbled,
}

/// Everything the customer can observe without opening the case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Symptoms {
    pub power_led: bool,
    pub screen: Screen,
    pub audio: Audio,
    /// Every key works (CIA 1 alive, no stuck keyboard port pin). Only
    /// meaningful when the machine reaches READY.
    pub keyboard: bool,
    /// A disk drive on the serial port answers. Only meaningful at READY.
    pub disk: bool,
    /// The motor of a datasette on the cassette port. Only meaningful at
    /// READY.
    pub tape: TapeMotor,
    /// The picture has its colours. Only meaningful with a picture.
    pub colour: bool,
}

/// What the motor of a connected datasette does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapeMotor {
    /// Stands still at READY and runs when the computer wants it to.
    Ok,
    /// Never gets its supply.
    Dead,
    /// Runs all the time while PLAY is down.
    AlwaysOn,
}

impl Symptoms {
    pub const HEALTHY: Symptoms = Symptoms {
        power_led: true,
        screen: Screen::Ready,
        audio: Audio::Ok,
        keyboard: true,
        disk: true,
        tape: TapeMotor::Ok,
        colour: true,
    };
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeasureError {
    NoSuchComponent(String),
    NoSuchPin(String, u8),
    /// The part is out of the board: its pins touch nothing.
    Removed(String),
    /// The part is in a closed can.
    Covered(String),
    /// Ohmmeter on a live board: the reading would be meaningless and a
    /// real meter can be damaged.
    Powered,
    /// The ammeter goes in series only with a supply lead (break-out cable
    /// at the power socket), not into a trace on the board.
    NotInSeries(String, u8),
}

impl std::fmt::Display for MeasureError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MeasureError::NoSuchComponent(d) => write!(f, "no component {d}"),
            MeasureError::NoSuchPin(d, p) => write!(f, "{d} has no modelled pin {p}"),
            MeasureError::Removed(d) => write!(f, "{d} is out of the board"),
            MeasureError::Covered(d) => write!(f, "{d} is under the lid of the modulator"),
            MeasureError::Powered => write!(f, "switch the power off before measuring resistance"),
            MeasureError::NotInSeries(d, p) => {
                write!(
                    f,
                    "{d} pin {p}: current is measured in series with the supply lead only"
                )
            }
        }
    }
}

impl std::error::Error for MeasureError {}

/// Frames a customer waits after power-up before judging the screen.
pub const BOOT_FRAMES: u64 = 100;

/// A chip's supply pin counts as powered above this fraction of nominal.
const SUPPLY_TOLERANCE: f32 = 0.9;
/// +5 V above this damages logic on power-up (simplified threshold).
const V5_DAMAGE: f32 = 5.7;
/// Rectified AC ≈ peak voltage; a linear regulator needs ~2 V headroom.
const REGULATOR_DROPOUT: f32 = 2.0;
/// Forward drop of one silicon diode; a bridge conducts through two.
const DIODE_DROP: f32 = 0.7;
/// The datasette's motor (6 V) no longer pulls the tape evenly below this.
const MOTOR_MIN_V: f32 = 5.0;
/// Mains frequency: ripple of the rectified 9 V AC (PAL machines, 50 Hz).
const MAINS_HZ: f32 = 50.0;
/// 74LS14 positive-going threshold (typical, TI SN74LS14 data sheet).
const LS14_VT_PLUS: f32 = 1.7;

/// Electrolytic capacitors sitting on one net, summed.
#[derive(Debug, Clone, Copy, Default)]
struct CapState {
    /// Rated capacitance, microfarads.
    rated_uf: f32,
    /// What is left of it (dried out, open, missing parts count less).
    uf: f32,
    /// One of them is shorted.
    short: bool,
    /// Sum of leakage conductances, siemens.
    leak_s: f32,
}

impl CapState {
    /// How much worse the filtering is than with healthy parts (1 = as
    /// designed); infinite with no capacitance left.
    fn ripple_scale(&self) -> f32 {
        if self.rated_uf <= 0.0 {
            1.0
        } else if self.uf <= 0.0 {
            f32::INFINITY
        } else {
            self.rated_uf / self.uf
        }
    }

    /// Average sag of the net from leakage current at `volts`, with
    /// `charges_per_s` recharges (100 for a full-wave bridge at 50 Hz):
    /// ripple I / (n C), average half of it.
    fn leak_sag(&self, volts: f32, charges_per_s: f32) -> f32 {
        if self.leak_s <= 0.0 || self.uf <= 0.0 {
            return 0.0;
        }
        volts * self.leak_s / (charges_per_s * self.uf * 1e-6) / 2.0
    }
}

pub struct Simulation {
    /// Part body temperatures now, °C (missing = ambient); see `heat_step`.
    temps: HashMap<String, f32>,
    /// Hottest each part has been, °C: a cooked part keeps smelling.
    peak_temps: HashMap<String, f32>,
    /// Cycles run since the last temperature step.
    heat_cycles: u64,
    board: Board,
    faults: Vec<Fault>,
    powered: bool,
    /// Cycles since the power came on.
    on_cycles: u64,
    /// Log of things that happened (damage on power-up etc.), for the UI.
    events: Vec<String>,
    cartridge: Option<Cartridge>,
    /// Our test harness (loopback plugs) on the keyboard and user ports.
    harness: bool,
    /// The running CPU and bus, while powered and clocked.
    machine: Option<Machine>,
    /// Parts taken out of the board (in the technician's hand).
    removed: BTreeSet<String>,
    /// Parts sitting in a socket: from the factory, or fitted at the bench.
    socketed: BTreeSet<String>,
    /// The same board without faults, running in lockstep: what the screen
    /// should look like right now.
    reference: Option<Machine>,
    /// Keys were typed since power-on: the reference (which gets no keys)
    /// is then compared only above the typing area.
    typed: bool,
    /// What sits in the ROM chips: our open firmware or the player's own.
    firmware: Arc<Firmware>,
    /// With a real BASIC the player's program may do anything to the screen:
    /// the verdict from before the first key stays until power off.
    verdict: Option<Screen>,
    /// The disk drive, if plugged into the serial port. It is in here only
    /// while the machine is off; the running machine has it on its bus.
    drive: Option<Drive>,
    /// The datasette, in the same way.
    deck: Option<Datasette>,
    /// The lid of the RF modulator is off.
    lid_off: bool,
    /// Places with another part than the original: designator to the id in
    /// [`crate::alternatives`].
    alternatives: BTreeMap<String, String>,
}

/// The lasting part of a [`Simulation`]: what a night on the bench keeps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BenchState {
    pub faults: Vec<Fault>,
    pub removed: BTreeSet<String>,
    pub socketed: BTreeSet<String>,
    pub peak_temps: BTreeMap<String, f32>,
    pub harness: bool,
    pub lid_off: bool,
    /// Alternative parts, by designator.
    #[serde(default)]
    pub alternatives: BTreeMap<String, String>,
}

/// How a part goes back into the board.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Install {
    /// A known good part instead of the one that came out.
    pub new_part: bool,
    /// Solder a socket into the empty holes first (DIP chips only).
    pub fit_socket: bool,
}

impl Simulation {
    pub fn new(board: Board, faults: Vec<Fault>) -> Self {
        let socketed = board
            .components
            .iter()
            .filter(|c| c.socketed)
            .map(|c| c.designator.clone())
            .collect();
        Simulation {
            temps: HashMap::new(),
            peak_temps: HashMap::new(),
            heat_cycles: 0,
            board,
            faults,
            powered: false,
            on_cycles: 0,
            events: Vec::new(),
            cartridge: None,
            harness: false,
            machine: None,
            removed: BTreeSet::new(),
            socketed,
            reference: None,
            typed: false,
            firmware: Firmware::open(),
            verdict: None,
            drive: None,
            deck: None,
            lid_off: false,
            alternatives: BTreeMap::new(),
        }
    }

    /// These chips sit in sockets (somebody's earlier work, or the factory's).
    pub fn with_sockets(mut self, designators: &[String]) -> Self {
        self.socketed.extend(designators.iter().cloned());
        self
    }

    /// What the technician has done to the machine so far, for a save file.
    pub fn bench_state(&self) -> BenchState {
        BenchState {
            faults: self.faults.clone(),
            removed: self.removed.clone(),
            socketed: self.socketed.clone(),
            peak_temps: self.peak_temps.clone().into_iter().collect(),
            harness: self.harness,
            lid_off: self.lid_off,
            alternatives: self.alternatives.clone(),
        }
    }

    /// The machine as `bench_state` found it: switched off and cooled down,
    /// with empty ports. None if it does not fit this board.
    pub fn with_bench_state(mut self, state: BenchState) -> Option<Self> {
        let known = |d: &String| self.board.component(d).is_some();
        let fits = state.removed.iter().all(known)
            && state.socketed.iter().all(known)
            && state
                .alternatives
                .iter()
                .all(|(d, id)| crate::alternatives::for_part(d).any(|a| a.id == id))
            && state.faults.iter().all(|f| {
                self.board.component(f.component()).is_some()
                    && !matches!(f, Fault::DeadKey { column, row, .. } if *column > 7 || *row > 7)
            });
        if !fits {
            return None;
        }
        self.faults = state.faults;
        self.removed = state.removed;
        self.socketed = state.socketed;
        self.peak_temps = state.peak_temps.into_iter().collect();
        self.harness = state.harness;
        self.lid_off = state.lid_off;
        self.alternatives = state.alternatives;
        Some(self)
    }

    pub fn board(&self) -> &Board {
        &self.board
    }

    pub fn faults(&self) -> &[Fault] {
        &self.faults
    }

    pub fn is_powered(&self) -> bool {
        self.powered
    }

    pub fn events(&self) -> &[String] {
        &self.events
    }

    pub fn set_power(&mut self, on: bool) {
        if on && !self.powered {
            self.powered = true;
            self.typed = false;
            self.verdict = None;
            self.apply_power_on_damage();
            self.on_cycles = 0;
            self.start_cpu();
        } else if !on {
            self.powered = false;
            if let Some(mut m) = self.machine.take() {
                self.drive = m.drive_mut().take();
                self.deck = m.deck_mut().take();
                if let Some(d) = &mut self.deck {
                    d.step(0, false);
                }
            }
            self.reference = None;
        }
    }

    /// The CPU starts once the power-on reset lets it go.
    fn start_cpu(&mut self) {
        if self.machine.is_some() || !self.cpu_running() {
            return;
        }
        let firmware = self.fitted_firmware();
        let boot = |w| Machine::with_firmware(w, self.cartridge.clone(), firmware.clone());
        let (machine, reference) = (boot(self.wiring()), boot(self.healthy_wiring()));
        let machine = self.machine.insert(machine);
        self.reference = Some(reference);
        // The C64's reset line resets the drive too.
        if let Some(mut d) = self.drive.take() {
            d.reset();
            *machine.drive_mut() = Some(d);
        }
        *machine.deck_mut() = self.deck.take();
    }

    /// Run long enough for the machine to boot (2 s), as a customer would
    /// wait before judging the screen.
    pub fn settle(&mut self) {
        // The original KERNAL's RAM test takes longer than ours.
        let slow = if self.firmware.has_basic() { 2 } else { 1 };
        let held = self
            .reset_cycles()
            .unwrap_or(0)
            .saturating_sub(self.on_cycles);
        self.run(held + slow * BOOT_FRAMES * crate::machine::CYCLES_PER_FRAME);
    }

    /// Put other contents into the ROM chips, from the next power-on.
    pub fn set_firmware(&mut self, firmware: Arc<Firmware>) {
        self.firmware = firmware;
    }

    fn healthy_wiring(&self) -> Wiring {
        let mut h = Simulation::new(self.board.clone(), Vec::new());
        h.powered = true;
        h.wiring()
    }

    /// Plug a cartridge into the expansion port (machine off).
    pub fn insert_cartridge(&mut self, cart: Cartridge) -> Result<(), String> {
        if self.powered {
            return Err("switch the machine off before plugging a cartridge".into());
        }
        self.events.push(format!("{} plugged in", cart.name));
        self.cartridge = Some(cart);
        Ok(())
    }

    /// Press or release a key on the keyboard (matrix `column`, `row`).
    /// Only the real machine sees it; does nothing while it is off.
    /// A key without contact, on a broken line, or of a keyboard that is not
    /// plugged in does nothing.
    pub fn set_key(&mut self, column: usize, row: usize, down: bool) {
        if down && !self.key_works(column, row) {
            return;
        }
        self.before_typing();
        if let Some(m) = &mut self.machine {
            m.set_key(column, row, down);
        }
    }

    /// The keyboard connects this key: it is plugged in, both lines reach
    /// the plug and the key's own contact is good. (What CIA 1 makes of it
    /// is another matter, see `keyboard_ok`.)
    pub fn key_works(&self, column: usize, row: usize) -> bool {
        let Some(kb) = self.board.components_of(ComponentKind::Keyboard).next() else {
            return true;
        };
        let d = &kb.designator;
        // The test harness sits on the same connector.
        if self.harness || self.is_removed(d) {
            return false;
        }
        let cut = |name: String| {
            // At the keyboard's own plug, or in the socket on the board.
            kb.pin_named(&name)
                .is_some_and(|p| self.has_cold_joint(d, p.number))
                || self
                    .board
                    .components_of(ComponentKind::Connector)
                    .any(|cn| {
                        cn.pin_named(&name)
                            .is_some_and(|p| self.has_cold_joint(&cn.designator, p.number))
                    })
        };
        !cut(format!("COL{column}"))
            && !cut(format!("ROW{row}"))
            && !self.has_fault(d, |f| {
                matches!(f, Fault::DeadKey { column: c, row: r, .. }
                    if (usize::from(*c), usize::from(*r)) == (column, row))
            })
    }

    /// Open the keyboard and clean its contacts (machine off): brings keys
    /// with a bad contact back. Says how many.
    pub fn clean_keyboard(&mut self) -> Result<usize, String> {
        if self.powered {
            return Err("switch the machine off before opening the keyboard".into());
        }
        let before = self.faults.len();
        self.faults.retain(|f| !matches!(f, Fault::DeadKey { .. }));
        self.events.push("keyboard contacts cleaned".into());
        Ok(before - self.faults.len())
    }

    /// Spray contact cleaner on the contacts of a connector or into a chip's
    /// socket and work it in (machine off). Says how many contacts were bad.
    pub fn clean_contacts(&mut self, designator: &str) -> Result<usize, String> {
        let Some(c) = self.board.component(designator) else {
            return Err(format!("no component {designator}"));
        };
        if c.kind == ComponentKind::Keyboard {
            return Err("open the keyboard to clean the contacts under its keys".into());
        }
        let contacts = matches!(c.kind, ComponentKind::Connector | ComponentKind::Switch)
            || self.is_socketed(designator);
        if !contacts {
            return Err(format!(
                "{designator} is soldered in: no contacts to clean there"
            ));
        }
        if self.powered {
            return Err("switch the machine off before spraying contact cleaner".into());
        }
        let before = self.faults.len();
        self.faults
            .retain(|f| f.component() != designator || !matches!(f, Fault::DirtyContact { .. }));
        self.events
            .push(format!("contacts of {designator} cleaned"));
        Ok(before - self.faults.len())
    }

    /// How many of the connector contacts on `net` do not reach the board,
    /// and how many there are.
    fn lost_contacts(&self, net: &str) -> (usize, usize) {
        let mut out = (0, 0);
        for c in self.board.components_of(ComponentKind::Connector) {
            for p in c.pins.iter().filter(|p| p.net == net) {
                out.1 += 1;
                out.0 += usize::from(self.has_cold_joint(&c.designator, p.number));
            }
        }
        out
    }

    /// A joystick in control port 1 or 2 closes these switches to ground:
    /// up, down, left, right, fire from bit 0.
    pub fn set_joystick(&mut self, port: u8, bits: u8) {
        let prefix = if port == 1 { "CIA1_PB" } else { "CIA1_PA" };
        let mut works = 0;
        for c in self.board.components_of(ComponentKind::Connector) {
            let good = |p: &crate::board::PinDef| !self.has_cold_joint(&c.designator, p.number);
            let is_port = c
                .pin_named("BUTTON")
                .is_some_and(|p| p.net.starts_with(prefix));
            if is_port && c.pin_named("GND").is_some_and(good) {
                for (i, name) in ["JOY0", "JOY1", "JOY2", "JOY3", "BUTTON"]
                    .iter()
                    .enumerate()
                {
                    if c.pin_named(name).is_some_and(good) {
                        works |= 1 << i;
                    }
                }
            }
        }
        if bits != 0 {
            self.before_typing(); // port 1 types like the keyboard
        }
        if let Some(m) = &mut self.machine {
            m.set_joystick(port, bits & works);
        }
    }

    /// Hold or let go of the RESTORE key.
    pub fn set_restore(&mut self, down: bool) {
        self.before_typing();
        if let Some(m) = &mut self.machine {
            m.set_restore(down);
        }
    }

    /// Hold or let go of the Freeze button of a freezer cartridge.
    pub fn set_freeze(&mut self, down: bool) {
        if let Some(m) = &mut self.machine {
            m.set_freeze(down);
        }
    }

    /// Press the Reset button of a freezer cartridge.
    pub fn press_reset(&mut self) {
        if !self.cartridge.as_ref().is_some_and(Cartridge::is_freezer) {
            return;
        }
        if let Some(m) = &mut self.machine {
            m.reset();
        }
    }

    fn before_typing(&mut self) {
        if self.machine.is_some() && !self.typed {
            if self.firmware.has_basic() {
                self.verdict = Some(self.screen());
            }
            self.typed = true;
        }
    }

    /// Plug our test harness (loopback plugs) in or out (machine off).
    pub fn set_harness(&mut self, on: bool) -> Result<(), String> {
        if self.powered {
            return Err("switch the machine off before plugging the harness".into());
        }
        self.harness = on;
        self.events.push(format!(
            "test harness {}",
            if on { "plugged in" } else { "removed" }
        ));
        Ok(())
    }

    pub fn has_harness(&self) -> bool {
        self.harness
    }

    pub fn remove_cartridge(&mut self) -> Result<(), String> {
        if self.powered {
            return Err("switch the machine off before pulling the cartridge".into());
        }
        self.cartridge = None;
        Ok(())
    }

    pub fn cartridge(&self) -> Option<&Cartridge> {
        self.cartridge.as_ref()
    }

    /// Plug the drive's cable into the serial port; that also switches the
    /// drive on. Works with the C64 on or off.
    pub fn connect_drive(&mut self, disk: Option<Disk>) {
        *self.drive_slot() = Some(Drive::new(disk));
        self.events.push("disk drive plugged in".into());
    }

    /// Pull the cable; the disk stays with the caller.
    pub fn disconnect_drive(&mut self) -> Option<Disk> {
        let drive = self.drive_slot().take()?;
        self.events.push("disk drive unplugged".into());
        drive.disk().cloned()
    }

    fn drive_slot(&mut self) -> &mut Option<Drive> {
        match &mut self.machine {
            Some(m) => m.drive_mut(),
            None => &mut self.drive,
        }
    }

    pub fn drive(&self) -> Option<&Drive> {
        match &self.machine {
            Some(m) => m.drive(),
            None => self.drive.as_ref(),
        }
    }

    /// Change the disk in a connected drive.
    pub fn insert_disk(&mut self, disk: Option<Disk>) {
        if let Some(d) = self.drive_slot() {
            d.insert(disk);
        }
    }

    /// Plug a datasette into the cassette port, with a cassette in it.
    pub fn connect_deck(&mut self, tape: Tape) {
        *self.deck_slot() = Some(Datasette::new(tape));
        self.events.push("datasette plugged in".into());
    }

    pub fn disconnect_deck(&mut self) {
        if self.deck_slot().take().is_some() {
            self.events.push("datasette unplugged".into());
        }
    }

    fn deck_slot(&mut self) -> &mut Option<Datasette> {
        match &mut self.machine {
            Some(m) => m.deck_mut(),
            None => &mut self.deck,
        }
    }

    pub fn deck(&self) -> Option<&Datasette> {
        match &self.machine {
            Some(m) => m.deck(),
            None => self.deck.as_ref(),
        }
    }

    /// The datasette for its keys and its cassette.
    pub fn deck_mut(&mut self) -> Option<&mut Datasette> {
        self.deck_slot().as_mut()
    }

    /// No contact of the cassette port on `net` reaches the board.
    fn tape_lost(&self, net: &str) -> bool {
        let (lost, all) = self.lost_contacts(net);
        all > 0 && lost == all
    }

    /// The program running now holds the motor bit P5 low.
    fn calls_tape_motor(&self) -> bool {
        self.machine.as_ref().is_some_and(Machine::calls_tape_motor)
    }

    /// The running machine, if the CPU runs a cartridge program.
    pub fn machine(&self) -> Option<&Machine> {
        self.machine.as_ref()
    }

    /// Advance the running machine by `cycles` CPU cycles (about 1 MHz).
    /// Time passes for the parts' temperatures too, with the power on or off.
    pub fn run(&mut self, cycles: u64) {
        if self.powered && self.machine.is_none() {
            // Up to the moment /RES is released, then on with the CPU.
            let held = self
                .reset_cycles()
                .map_or(0, |at| at.saturating_sub(self.on_cycles));
            if held > 0 && held <= cycles {
                self.pass(held);
                self.start_cpu();
                return self.pass(cycles - held);
            }
        }
        self.pass(cycles);
    }

    fn pass(&mut self, cycles: u64) {
        if self.powered {
            self.on_cycles += cycles;
        }
        for m in [&mut self.machine, &mut self.reference]
            .into_iter()
            .flatten()
        {
            m.run(cycles);
        }
        if let Some(d) = &mut self.drive {
            d.step(cycles, Pulls::default());
        }
        // Without a running CPU nothing holds the motor back.
        if self.powered && self.deck.is_some() {
            let motor = self.tape_motor() == TapeMotor::AlwaysOn;
            if let Some(d) = &mut self.deck {
                d.step(cycles, motor);
            }
        }
        self.heat_cycles += cycles;
        while self.heat_cycles >= HEAT_STEP_CYCLES {
            self.heat_cycles -= HEAT_STEP_CYCLES;
            self.heat_step(HEAT_STEP_CYCLES as f32 / crate::sid::PAL_CLOCK_HZ as f32);
        }
    }

    /// Sound at the A/V socket since the last call (see
    /// [`Machine::take_audio`]): the SID's output when the audio path works
    /// (not [`Audio::Silent`]), silence otherwise.
    pub fn take_audio(&mut self) -> Vec<f32> {
        let ok = self.audio() != Audio::Silent;
        let Some(m) = &mut self.machine else {
            return Vec::new();
        };
        let mut a = m.take_audio();
        if !ok {
            a.fill(0.0);
        }
        a
    }

    /// The picture on the TV while a program runs.
    pub fn frame(&self) -> Option<Frame> {
        self.machine.as_ref().map(Machine::frame)
    }

    /// Health of every chip on the bus, for the running machine.
    pub fn wiring(&self) -> Wiring {
        let v = self.voltages();
        let alive = |c: &ComponentDef| !self.is_dead(&c.designator) && self.chip_powered(c, &v);
        let all_alive = |k: ComponentKind| self.board.components_of(k).all(alive);
        let data_bits = |n: &str| data_bit(n).filter(|b| *b < 8);
        let rom = |k: ComponentKind| {
            self.board.components_of(k).next().map(|c| {
                let (sm, sv) = self.stuck_bits(c, data_bits);
                let (lm, lv) = self.stuck_bits(c, address_bit);
                ChipLink {
                    alive: alive(c),
                    mask: 0xFF,
                    stuck_mask: sm as u8,
                    stuck_val: sv as u8,
                    line_mask: lm as u16,
                    line_val: lv as u16,
                    ..ChipLink::good(0xFF)
                }
            })
        };
        let mut w = Wiring::healthy();
        w.pla = all_alive(ComponentKind::Pla);
        w.vic = all_alive(ComponentKind::Vic);
        w.sid = all_alive(ComponentKind::Sid);
        // CIAs by the chip select they are wired to, else in board order.
        let cias: Vec<&ComponentDef> = self.board.components_of(ComponentKind::Cia).collect();
        let cia = |sel: &str, idx: usize| {
            cias.iter()
                .find(|c| c.pins.iter().any(|p| p.net == sel))
                .or(cias.get(idx))
                .is_none_or(|c| alive(c))
        };
        w.cia1 = cia("CIA1_CS", 0);
        w.cia2 = cia("CIA2_CS", 1);
        // Open data legs of the I/O chips, CIAs by chip select as above.
        let open_data = |c: Option<&ComponentDef>| {
            c.map_or(0, |c| {
                self.open_legs(c, |n| data_bit(n).filter(|b| *b < 8)) as u8
            })
        };
        let cia_def = |sel: &str, idx: usize| {
            cias.iter()
                .find(|c| c.pins.iter().any(|p| p.net == sel))
                .or(cias.get(idx))
                .copied()
        };
        w.io_data_open = [
            open_data(self.board.components_of(ComponentKind::Vic).next()),
            open_data(self.board.components_of(ComponentKind::Sid).next()),
            open_data(cia_def("CIA1_CS", 0)),
            open_data(cia_def("CIA2_CS", 1)),
        ];

        // DRAM: each chip drives the data bits its pins are wired to.
        let drams: Vec<ChipLink> = self
            .board
            .components_of(ComponentKind::Dram)
            .map(|c| {
                let bits = |p: &crate::board::PinDef| data_bit(&p.net).filter(|b| *b < 8);
                let mask = c
                    .pins
                    .iter()
                    .filter_map(bits)
                    .fold(0u8, |m, b| m | (1 << b));
                let (sm, sv) = self.stuck_bits(c, |n| data_bit(n).filter(|b| *b < 8));
                let (am, av) = self.stuck_bits(c, |n| {
                    n.strip_prefix("MA")
                        .and_then(|b| b.parse::<u8>().ok())
                        .filter(|b| *b < 8)
                });
                ChipLink {
                    alive: alive(c),
                    mask,
                    stuck_mask: sm as u8,
                    stuck_val: sv as u8,
                    addr_mask: am as u8,
                    addr_val: av as u8,
                    ..ChipLink::good(mask)
                }
            })
            .filter(|l| l.mask != 0)
            .collect();
        if !drams.is_empty() {
            w.dram = drams;
        }
        // Colour RAM: the part wired to the VIC-II colour nibble D8-D11.
        let colour = |n: &str| data_bit(n).filter(|b| (8..12).contains(b)).map(|b| b - 8);
        if let Some(c) = self.board.components.iter().find(|c| {
            !matches!(c.kind, ComponentKind::Vic | ComponentKind::Logic)
                && c.pins.iter().any(|p| colour(&p.net).is_some())
        }) {
            let (sm, sv) = self.stuck_bits(c, colour);
            w.color_ram = ChipLink {
                alive: alive(c),
                mask: 0x0F,
                stuck_mask: sm as u8,
                stuck_val: sv as u8,
                ..ChipLink::good(0x0F)
            };
        }
        if let Some(r) = rom(ComponentKind::RomKernal) {
            w.rom = r;
            // The ROM is selected through a gate of U3.
            let gate = self.board.components_of(ComponentKind::Logic).find(|c| {
                c.pins
                    .iter()
                    .any(|p| p.name.ends_with('Y') && p.net == "ROM_CS")
            });
            w.rom.alive &= gate.is_none_or(alive);
        }
        if let Some(r) = rom(ComponentKind::RomChar) {
            w.char_rom = r;
        }
        if let Some(cpu) = self.board.components_of(ComponentKind::Cpu).next() {
            let (am, av) = self.stuck_bits(cpu, address_bit);
            w.cpu_addr_stuck = (am as u16, av as u16);
            let (dm, dv) = self.stuck_bits(cpu, |n| data_bit(n).filter(|b| *b < 8));
            w.cpu_data_stuck = (dm as u8, dv as u8);
        }
        let (bm, bv) = self.io_data_stuck();
        w.bus_data_stuck = (bm as u8, bv as u8);
        for c in self.board.components_of(ComponentKind::Cia) {
            for (n, prefix) in ["CIA1_P", "CIA2_P"].iter().enumerate() {
                let (m, v) = self.stuck_bits(c, |net| cia_port_bit(net, prefix));
                let (om, ov) = w.cia_port_stuck[n];
                w.cia_port_stuck[n] = ((om as u32 | m) as u16, (ov as u32 | v) as u16);
            }
        }
        // The serial bus drivers share a chip with the reset output.
        w.serial = self
            .board
            .components_of(ComponentKind::Logic)
            .find(|c| {
                c.pins
                    .iter()
                    .any(|p| p.name.ends_with('Y') && p.net == "EXTRES")
            })
            .is_none_or(alive)
            && !self.serial_socket_cut();
        w.tape_motor = self.tape_motor();
        w.tape_sense = !self.tape_lost("CASS_SENSE");
        w.tape_read = !self.tape_lost("CASS_READ");
        w.harness = self.harness;
        w.sid_filter = self.sid_filter_caps();
        w.sid_model = self.sid_model();
        w
    }

    /// A signal contact of the serial socket (CN4) is off the board: nothing
    /// plugged in there can talk.
    fn serial_socket_cut(&self) -> bool {
        self.board
            .components_of(ComponentKind::Connector)
            .filter(|c| ["CLK", "DATA"].iter().all(|n| c.pin_named(n).is_some()))
            .any(|c| {
                c.pins
                    .iter()
                    .any(|p| p.name != "GND" && self.has_cold_joint(&c.designator, p.number))
            })
    }

    /// The SID's two filter capacitors as the chip sees them: the capacitor
    /// across its CAP1A/CAP1B and CAP2A/CAP2B pins (C70/C71 on 250469).
    /// Boards without them modelled get the nominal value.
    pub fn sid_filter_caps(&self) -> [FilterCap; 2] {
        let mut out = [FilterCap::NOMINAL; 2];
        if self.sid_filters_itself() {
            return out;
        }
        let Some(sid) = self.board.components_of(ComponentKind::Sid).next() else {
            return out;
        };
        for (i, (a, b)) in [("CAP1A", "CAP1B"), ("CAP2A", "CAP2B")]
            .into_iter()
            .enumerate()
        {
            let (Some(pa), Some(pb)) = (sid.pin_named(a), sid.pin_named(b)) else {
                continue;
            };
            let Some(cap) = self.sid_filter_cap(pa, pb) else {
                continue;
            };
            let cut = self.has_cold_joint(&sid.designator, pa.number)
                || self.has_cold_joint(&sid.designator, pb.number)
                || cap
                    .pins
                    .iter()
                    .any(|p| self.has_cold_joint(&cap.designator, p.number));
            out[i] = if cut || self.is_open(&cap.designator) {
                FilterCap::STRAY
            } else if self.is_short(&cap.designator) {
                FilterCap::Shorted
            } else {
                let mut pf = cap.param("uf", 0.0) * 1e6;
                let mut leak_ohms = None;
                for f in self
                    .faults
                    .iter()
                    .filter(|f| f.component() == cap.designator)
                {
                    match f {
                        Fault::Dried { remaining, .. } => pf *= remaining.clamp(0.0, 1.0),
                        Fault::Leaky { ohms, .. } => leak_ohms = Some(ohms.max(1.0) as u32),
                        _ => {}
                    }
                }
                FilterCap::Present {
                    pf: pf.round().max(1.0) as u32,
                    leak_ohms,
                }
            };
        }
        out
    }

    fn sid_filter_cap(
        &self,
        a: &crate::board::PinDef,
        b: &crate::board::PinDef,
    ) -> Option<&ComponentDef> {
        self.board
            .components_of(ComponentKind::Capacitor)
            .find(|c| {
                let has = |n: &str| c.pins.iter().any(|p| p.net == n);
                has(&a.net) && has(&b.net)
            })
    }

    /// The SID filter works as designed: both capacitors within 30 % of
    /// their rated value and no leakage below 1 MOhm (which at 22 nF would
    /// already bend the lowest cutoffs).
    fn sid_filter_ok(&self) -> bool {
        if self.sid_filters_itself() {
            return true;
        }
        let Some(sid) = self.board.components_of(ComponentKind::Sid).next() else {
            return true;
        };
        let caps = self.sid_filter_caps();
        [("CAP1A", "CAP1B"), ("CAP2A", "CAP2B")]
            .into_iter()
            .zip(caps)
            .all(|((a, b), state)| {
                let rated = match (sid.pin_named(a), sid.pin_named(b)) {
                    (Some(pa), Some(pb)) => self
                        .sid_filter_cap(pa, pb)
                        .map(|c| c.param("uf", 0.0) * 1e6),
                    _ => None,
                };
                let Some(rated) = rated else {
                    return true;
                };
                match state {
                    FilterCap::Shorted => false,
                    FilterCap::Present { pf, leak_ohms } => {
                        (pf as f32 - rated).abs() <= rated * 0.3
                            && leak_ohms.is_none_or(|r| r >= 1_000_000)
                    }
                }
            })
    }

    /// Bits whose leg on `c` is cut off its net (cold joint, broken trace).
    fn open_legs(&self, c: &ComponentDef, bit: impl Fn(&str) -> Option<u8>) -> u32 {
        if self.is_removed(&c.designator) {
            return 0;
        }
        self.faults
            .iter()
            .filter_map(|f| match f {
                Fault::ColdJoint { component, pin }
                | Fault::DirtyContact { component, pin }
                | Fault::OpenTrace { component, pin }
                    if *component == c.designator =>
                {
                    c.pin(*pin).and_then(|p| bit(&p.net))
                }
                _ => None,
            })
            .fold(0, |m, b| m | (1 << b))
    }

    /// Mask and value of the bits stuck by StuckPin faults on `c`, where
    /// `bit` maps the pin's net to a bit number.
    fn stuck_bits(&self, c: &ComponentDef, bit: impl Fn(&str) -> Option<u8>) -> (u32, u32) {
        let mut mask = 0u32;
        let mut val = 0u32;
        if self.is_removed(&c.designator) {
            return (0, 0);
        }
        for f in &self.faults {
            let (component, pin, level) = match f {
                Fault::StuckPin {
                    component,
                    pin,
                    level,
                } => (component, pin, level),
                // A data leg off its pad: the bit is never driven or seen;
                // NMOS inputs and the bus read it as 1.
                Fault::ColdJoint { component, pin }
                | Fault::DirtyContact { component, pin }
                | Fault::OpenTrace { component, pin } => (component, pin, &PinLevel::High),
                _ => continue,
            };
            if *component != c.designator {
                continue;
            }
            if let Some(b) = c.pin(*pin).and_then(|p| bit(&p.net)) {
                mask |= 1 << b;
                if *level == PinLevel::High {
                    val |= 1 << b;
                }
            }
        }
        (mask, val)
    }

    /// Replace a component with a known good part. Removes its faults.
    /// Refused while powered (that is how you kill the new part too).
    pub fn replace(&mut self, designator: &str) -> Result<(), String> {
        self.check_replaceable(designator)?;
        if self.powered {
            return Err("switch the machine off before desoldering".into());
        }
        self.faults
            .retain(|f| f.component() != designator || f.in_board());
        self.removed.remove(designator);
        self.alternatives.remove(designator);
        self.events
            .push(format!("{designator} replaced with a known good part"));
        Ok(())
    }

    /// Connectors stay on the board; unknown parts cannot come out either.
    fn check_replaceable(&self, designator: &str) -> Result<(), String> {
        match self.board.component(designator) {
            None => Err(format!("no component {designator}")),
            Some(c) if c.kind == ComponentKind::Connector => Err(format!(
                "{designator} is a connector: it stays on the board"
            )),
            Some(_) if self.covered(designator) => {
                Err(MeasureError::Covered(designator.to_string()).to_string())
            }
            Some(_) => Ok(()),
        }
    }

    /// Take a part out of the board: pull it from its socket, unplug it, or
    /// desolder it. The part keeps its faults; the board runs without it.
    pub fn remove(&mut self, designator: &str) -> Result<(), String> {
        self.check_replaceable(designator)?;
        if self.powered {
            return Err("switch the machine off before removing parts".into());
        }
        if !self.removed.insert(designator.to_string()) {
            return Err(format!("{designator} is already out of the board"));
        }
        let how = if self.is_socketed(designator) {
            "pulled from its socket"
        } else {
            "desoldered"
        };
        self.events.push(format!("{designator} {how}"));
        Ok(())
    }

    /// Put a removed part back, or a known good one in its place.
    pub fn install(&mut self, designator: &str, how: Install) -> Result<(), String> {
        let Some(c) = self.board.component(designator) else {
            return Err(format!("no component {designator}"));
        };
        if self.powered {
            return Err("switch the machine off before soldering".into());
        }
        if !self.removed.contains(designator) {
            return Err(format!("{designator} is still in the board"));
        }
        let was_socketed = self.is_socketed(designator);
        let plugged = crate::effort::is_plugged(c);
        if how.fit_socket && !was_socketed {
            if !crate::effort::takes_socket(c) {
                return Err(format!("{designator} does not go in a socket"));
            }
            self.socketed.insert(designator.to_string());
            self.events.push(format!("socket fitted for {designator}"));
        }
        self.removed.remove(designator);
        if !plugged {
            // Every leg gets fresh solder, or plugging in wipes the contacts.
            self.faults.retain(|f| {
                f.component() != designator
                    || !(matches!(f, Fault::DirtyContact { .. })
                        || !was_socketed && matches!(f, Fault::ColdJoint { .. }))
            });
        }
        if how.new_part {
            self.alternatives.remove(designator);
            self.faults
                .retain(|f| f.component() != designator || f.in_board());
            self.events
                .push(format!("known good part fitted as {designator}"));
        } else {
            self.events.push(format!("{designator} put back"));
        }
        Ok(())
    }

    /// Try a chip that is out of the board in another, working C64 of the
    /// same kind (#87): what does that machine do with it? Only the chip's own
    /// faults go along, not those of our board or of its joints.
    pub fn try_in_good_machine(&self, designator: &str) -> Result<Symptoms, String> {
        let Some(c) = self.board.component(designator) else {
            return Err(format!("no component {designator}"));
        };
        if !crate::effort::takes_socket(c) {
            return Err(format!("{designator} does not go in a socket"));
        }
        if !self.removed.contains(designator) {
            return Err(format!("{designator} is still in the board"));
        }
        let own = self.faults.iter().filter(|f| {
            f.component() == designator
                && !f.in_board()
                && !matches!(f, Fault::ColdJoint { .. } | Fault::DirtyContact { .. })
        });
        let mut other = Simulation::new(self.board.clone(), own.cloned().collect());
        other.set_power(true);
        other.settle();
        Ok(other.symptoms())
    }

    /// The part is out of the board.
    pub fn is_removed(&self, designator: &str) -> bool {
        self.removed.contains(designator)
    }

    /// The part sits (or will sit) in a socket.
    pub fn is_socketed(&self, designator: &str) -> bool {
        self.socketed.contains(designator)
    }

    fn has_fault(&self, designator: &str, pred: impl Fn(&Fault) -> bool) -> bool {
        self.faults
            .iter()
            .any(|f| f.component() == designator && pred(f))
    }

    /// No function at all: a dead chip, or no chip in the board.
    pub fn is_dead(&self, designator: &str) -> bool {
        self.is_removed(designator)
            || self.has_fault(designator, |f| matches!(f, Fault::Dead { .. }))
    }

    /// Data bus lines (D0-D7) held by a stuck output pin of an I/O chip
    /// (VIC-II, SID, CIA). Unlike a memory chip, which only corrupts its
    /// own reads, a shorted output stage holds the shared line all the time.
    /// Mask and level. (Open data legs: `Wiring::io_data_open`.)
    fn io_data_stuck(&self) -> (u32, u32) {
        let mut mask = 0u32;
        let mut val = 0u32;
        for k in [ComponentKind::Vic, ComponentKind::Sid, ComponentKind::Cia] {
            for c in self.board.components_of(k) {
                if self.is_removed(&c.designator) {
                    continue;
                }
                for f in &self.faults {
                    let Fault::StuckPin {
                        component,
                        pin,
                        level,
                    } = f
                    else {
                        continue;
                    };
                    if *component != c.designator {
                        continue;
                    }
                    if let Some(b) = c
                        .pin(*pin)
                        .and_then(|p| data_bit(&p.net))
                        .filter(|b| *b < 8)
                    {
                        if mask & (1 << b) == 0 && *level == PinLevel::High {
                            val |= 1 << b;
                        }
                        mask |= 1 << b;
                    }
                }
            }
        }
        (mask, val)
    }

    fn has_stuck_pin(&self, kind: ComponentKind) -> bool {
        self.board.components_of(kind).any(|c| {
            self.has_fault(&c.designator, |f| {
                matches!(
                    f,
                    Fault::StuckPin { .. }
                        | Fault::ColdJoint { .. }
                        | Fault::DirtyContact { .. }
                        | Fault::OpenTrace { .. }
                )
            })
        })
    }

    /// A fuse with a broken wire: seen through the glass, in or out of the
    /// board.
    pub fn is_blown_fuse(&self, designator: &str) -> bool {
        self.board
            .component(designator)
            .is_some_and(|c| c.kind == ComponentKind::Fuse)
            && self.has_fault(designator, |f| {
                matches!(f, Fault::Open { .. } | Fault::Dead { .. })
            })
    }

    fn is_open(&self, designator: &str) -> bool {
        self.is_removed(designator)
            || self.has_fault(designator, |f| {
                matches!(f, Fault::Open { .. } | Fault::Dead { .. })
            })
    }

    fn is_short(&self, designator: &str) -> bool {
        !self.is_removed(designator)
            && self.has_fault(designator, |f| matches!(f, Fault::Short { .. }))
    }

    /// Electrolytic capacitors with a pin on `net`.
    fn caps_on(&self, net: &str) -> CapState {
        let mut st = CapState::default();
        for c in self.board.components_of(ComponentKind::Capacitor) {
            if !c.pins.iter().any(|p| p.net == net) {
                continue;
            }
            let rated = c.param("uf", 0.0);
            st.rated_uf += rated;
            if self.is_open(&c.designator) {
                continue;
            }
            st.short |= self.is_short(&c.designator);
            let mut left = rated;
            for f in self.faults.iter().filter(|f| f.component() == c.designator) {
                match f {
                    Fault::Dried { remaining, .. } => left = rated * remaining.clamp(0.0, 1.0),
                    Fault::Leaky { ohms, .. } if *ohms > 0.0 => st.leak_s += 1.0 / ohms,
                    _ => {}
                }
            }
            st.uf += left;
        }
        st
    }

    /// An RC timing net: a capacitor with a `pullup_ohms` param charged from
    /// +5 V (250469: C43 via RP3, power-on reset). Gives the voltage it ends
    /// at and the time constant in seconds. A leaky capacitor forms a divider
    /// with the pull-up, a dried one charges faster, a shorted one holds 0 V.
    fn rc_curve(&self, net: &str) -> Option<(f32, f32)> {
        let c = self
            .board
            .components_of(ComponentKind::Capacitor)
            .find(|c| {
                // Only the + side: the - side is GND.
                c.params.contains_key("pullup_ohms")
                    && c.pin_named("+").is_some_and(|p| p.net == net)
            })?;
        let v5 = if self.powered { self.rail("+5V") } else { 0.0 };
        let caps = self.caps_on(net);
        if caps.short {
            return Some((0.0, 0.0));
        }
        let pullup = c.param("pullup_ohms", 0.0);
        // Leakage in parallel with the pull-up, as the capacitor sees it.
        let r = pullup / (1.0 + pullup * caps.leak_s);
        Some((v5 * r / pullup.max(f32::EPSILON), r * caps.uf * 1e-6))
    }

    /// Voltage of an RC timing net `s` seconds after the power came on. It
    /// starts at 0 V: with the power off it empties back through the pull-up.
    fn rc_volts_at(&self, net: &str, s: f32) -> Option<f32> {
        let (end, tau) = self.rc_curve(net)?;
        Some(if tau > 0.0 {
            end * (1.0 - (-s.max(0.0) / tau).exp())
        } else {
            end
        })
    }

    fn rc_volts(&self, net: &str) -> Option<f32> {
        self.rc_volts_at(net, self.on_cycles as f32 / crate::sid::PAL_CLOCK_HZ as f32)
    }

    /// Cycles from power-on until C43 is charged to the threshold of the
    /// Schmitt trigger, which releases /RES: about 0.3 s with good parts.
    /// `None`: it never gets there. Boards without the RC net: 0.
    fn reset_cycles(&self) -> Option<u64> {
        let Some((end, tau)) = self.rc_curve("RESET_RC") else {
            return Some(0);
        };
        if end < LS14_VT_PLUS {
            return None;
        }
        let s = -tau * (1.0 - LS14_VT_PLUS / end).ln();
        // One cycle more, so that rounding cannot leave it just below.
        Some((f64::from(s) * crate::sid::PAL_CLOCK_HZ).ceil() as u64 + 32)
    }

    fn apply_power_on_damage(&mut self) {
        // A shorted bridge rectifier, or a shorted filter capacitor behind
        // it, blows the fuse in front of it.
        let mut blown = Vec::new();
        for b in self.board.components_of(ComponentKind::BridgeRectifier) {
            let shorted_cap = b.pin_named("+").and_then(|p| {
                self.board
                    .components_of(ComponentKind::Capacitor)
                    .find(|c| c.pins.iter().any(|q| q.net == p.net) && self.is_short(&c.designator))
            });
            let culprit = match shorted_cap {
                _ if self.is_short(&b.designator) => b,
                Some(c) => c,
                None => continue,
            };
            let Some(ac) = b.pin_named("AC") else {
                continue;
            };
            for f in self.board.components_of(ComponentKind::Fuse) {
                if f.pin_named("OUT").is_some_and(|o| o.net == ac.net)
                    && !self.is_open(&f.designator)
                {
                    blown.push((f.designator.clone(), culprit.designator.clone()));
                }
            }
        }
        for (fuse, culprit) in blown {
            self.faults.push(Fault::Open {
                component: fuse.clone(),
            });
            self.events
                .push(format!("{fuse} blew: short circuit through {culprit}"));
        }

        let v5 = self.voltages().get("+5V").copied().unwrap_or(0.0);
        if v5 > V5_DAMAGE {
            // Simplified: the PLA is the first victim of an overvolting supply.
            let victims: Vec<String> = self
                .board
                .components_of(ComponentKind::Pla)
                .map(|c| c.designator.clone())
                .collect();
            for d in victims {
                if !self.is_dead(&d) {
                    self.faults.push(Fault::Dead {
                        component: d.clone(),
                    });
                    self.events
                        .push(format!("{d} damaged by {v5:.2} V on the +5 V rail"));
                }
            }
        }
    }

    /// Voltage on every power net (DC volts for DC rails, RMS for AC nets).
    pub fn voltages(&self) -> HashMap<String, f32> {
        let mut v: HashMap<String, f32> = HashMap::new();
        for n in &self.board.nets {
            v.insert(n.name.clone(), 0.0);
        }
        if !self.powered {
            return v;
        }
        // Supplies drive their output nets.
        for psu in self.board.components_of(ComponentKind::PowerSupply) {
            let dead = self.is_dead(&psu.designator);
            let over = self.faults.iter().find_map(|f| match f {
                Fault::Overvoltage { component, volts } if *component == psu.designator => {
                    Some(*volts)
                }
                _ => None,
            });
            for p in &psu.pins {
                let Some(net) = self.board.net(&p.net) else {
                    continue;
                };
                let volts = match (dead, net.kind, over) {
                    (true, _, _) | (_, NetKind::Gnd | NetKind::Logic, _) => 0.0,
                    (false, NetKind::Dc, Some(o)) => self.loaded_supply_volts(psu, &net.name, o),
                    (false, NetKind::Dc, None) => {
                        self.loaded_supply_volts(psu, &net.name, net.typical())
                    }
                    (false, _, _) => net.typical(),
                };
                v.insert(net.name.clone(), volts);
            }
        }
        // Through the power connector: both ends of the 9 V winding are
        // needed, of the two +5 V contacts one is enough.
        for psu in self.board.components_of(ComponentKind::PowerSupply) {
            for p in &psu.pins {
                let (lost, all) = self.lost_contacts(&p.net);
                let cut = match self.board.net(&p.net).map(|n| n.kind) {
                    Some(NetKind::Ac) => lost > 0,
                    Some(NetKind::Dc) => all > 0 && lost == all,
                    _ => false,
                };
                if cut {
                    v.insert(p.net.clone(), 0.0);
                }
            }
        }
        // Power chain parts, in dependency order: iterate to a fixpoint
        // (boards have only a few levels of power chain).
        for _ in 0..6 {
            for c in &self.board.components {
                self.eval_power_part(c, &mut v);
            }
        }
        v
    }

    /// Drive the output net(s) of one power-chain part from its input nets.
    fn eval_power_part(&self, c: &ComponentDef, v: &mut HashMap<String, f32>) {
        let get = |v: &HashMap<String, f32>, name: &str| {
            c.pin_named(name)
                .map(|p| (p.net.clone(), v.get(&p.net).copied().unwrap_or(0.0)))
        };
        let open = self.is_open(&c.designator);
        let short = self.is_short(&c.designator);
        match c.kind {
            ComponentKind::Fuse => {
                let (Some((_, vin)), Some((out, _))) = (get(v, "IN"), get(v, "OUT")) else {
                    return;
                };
                v.insert(out, if open { 0.0 } else { vin });
            }
            ComponentKind::Switch => {
                for pole in 1..=4 {
                    let (Some((_, vin)), Some((out, _))) =
                        (get(v, &format!("IN{pole}")), get(v, &format!("OUT{pole}")))
                    else {
                        continue;
                    };
                    v.insert(out, if open { 0.0 } else { vin });
                }
            }
            ComponentKind::Regulator => {
                let (Some((inp, vin)), Some((out, _))) = (get(v, "IN"), get(v, "OUT")) else {
                    return;
                };
                let Some(out_net) = self.board.net(&out) else {
                    return;
                };
                let vin_dc = match self.board.net(&inp).map(|n| n.kind) {
                    Some(NetKind::Ac) => vin * std::f32::consts::SQRT_2,
                    _ => vin,
                };
                let ok = !open && vin_dc >= out_net.nominal + REGULATOR_DROPOUT;
                v.insert(out, if ok { out_net.typical() } else { 0.0 });
            }
            ComponentKind::BridgeRectifier => {
                let (Some((ac, vac)), Some((out, _))) = (get(v, "AC"), get(v, "+")) else {
                    return;
                };
                if short {
                    // Shorted diodes load the AC line down to nothing.
                    v.insert(ac, 0.0);
                    v.insert(out, 0.0);
                    return;
                }
                let caps = self.caps_on(&out);
                let peak = vac * std::f32::consts::SQRT_2 - 2.0 * DIODE_DROP;
                let vdc = if open || vac <= 0.0 || caps.short {
                    0.0
                } else {
                    // Without any filter left: average of full-wave
                    // rectified sine, 2/pi of the peak.
                    let floor = peak * 2.0 / std::f32::consts::PI;
                    let sag = c.param("ripple_v", 0.0) * caps.ripple_scale()
                        + caps.leak_sag(peak, 2.0 * MAINS_HZ);
                    (peak - sag).max(floor).max(0.0)
                };
                v.insert(out, vdc);
            }
            ComponentKind::ChargePump => {
                let (Some((_, vac)), Some((_, vbase)), Some((out, _))) =
                    (get(v, "AC"), get(v, "BASE"), get(v, "OUT"))
                else {
                    return;
                };
                // Pump capacitor on the diode junction, reservoir on OUT.
                let pump = c
                    .pin_named("PUMP")
                    .map(|p| self.caps_on(&p.net))
                    .unwrap_or_default();
                let res = self.caps_on(&out);
                // No pumping: at most the base voltage leaks through.
                let unpumped = (vbase - DIODE_DROP).max(0.0);
                let vout = if open || res.short {
                    0.0
                } else if short || vac <= 0.0 || pump.short || pump.ripple_scale().is_infinite() {
                    unpumped
                } else {
                    let peak = vac * std::f32::consts::SQRT_2 - 2.0 * DIODE_DROP;
                    let ideal = vbase + peak;
                    // Half the designed ripple is put down to each capacitor;
                    // the pump recharges once per mains cycle.
                    let sag =
                        c.param("ripple_v", 0.0) * 0.5 * (pump.ripple_scale() + res.ripple_scale())
                            + res.leak_sag(ideal, MAINS_HZ);
                    (ideal - sag).max(unpumped)
                };
                v.insert(out, vout);
            }
            ComponentKind::Zener => {
                let Some((k, _)) = get(v, "K") else {
                    return;
                };
                let vz = self.zener_volts(c, v, self.base_pulled_low(&k, v));
                v.insert(k, vz);
            }
            ComponentKind::Npn => {
                let (Some((_, vb)), Some((_, vc)), Some((e, _))) =
                    (get(v, "B"), get(v, "C"), get(v, "E"))
                else {
                    return;
                };
                // Only transistors that drive a DC rail belong to the power
                // chain; signal stages (audio buffer) are handled in net_level.
                if self.board.net(&e).map(|n| n.kind) != Some(NetKind::Dc) {
                    return;
                }
                let ve = if short {
                    vc
                } else if open {
                    0.0
                } else {
                    (vb - c.param("vbe", 0.65))
                        .min(vc - c.param("vce_sat", 0.2))
                        .max(0.0)
                };
                v.insert(e, ve);
            }
            _ => {}
        }
    }

    /// Voltage across a zener reference; `pulled_low`: a transistor switch
    /// on the same net conducts.
    fn zener_volts(&self, c: &ComponentDef, v: &HashMap<String, f32>, pulled_low: bool) -> f32 {
        let Some(k) = c.pin_named("K").map(|p| p.net.as_str()) else {
            return 0.0;
        };
        // A shorted transistor across the reference holds it down for good.
        let shorted_switch = self.board.components_of(ComponentKind::Npn).any(|q| {
            self.is_short(&q.designator)
                && q.pin_named("C").is_some_and(|p| p.net == k)
                && q.pin_named("E")
                    .and_then(|p| self.board.net(&p.net))
                    .is_some_and(|n| n.kind == NetKind::Gnd)
        });
        if self.is_short(&c.designator) || self.caps_on(k).short || pulled_low || shorted_switch {
            return 0.0;
        }
        // Fed through a bias resistor (R100, R1): nothing without it.
        let feed = c
            .fed_from
            .as_ref()
            .filter(|n| !self.resistor_open(n, k))
            .and_then(|n| v.get(n).copied())
            .unwrap_or(0.0);
        if self.is_open(&c.designator) {
            feed
        } else {
            feed.min(c.param("vz", f32::MAX))
        }
    }

    /// The resistor between these two nets is open (or out of the board).
    fn resistor_open(&self, a: &str, b: &str) -> bool {
        self.board.components_of(ComponentKind::Resistor).any(|r| {
            let on = |n: &str| r.pins.iter().any(|p| p.net == n);
            on(a) && on(b) && self.is_open(&r.designator)
        })
    }

    /// A grounded-emitter NPN switch (Q2 on 250469) with its collector on
    /// `net` shorts the zener reference there to ground while it conducts.
    /// Its base follows a CPU port bit; the bit reads high (switch
    /// on) while the CPU is alive and powered, until a program calls the
    /// datasette's motor.
    fn base_pulled_low(&self, net: &str, v: &HashMap<String, f32>) -> bool {
        self.board.components_of(ComponentKind::Npn).any(|q| {
            let on_net = q.pin_named("C").is_some_and(|p| p.net == net)
                && q.pin_named("E")
                    .and_then(|p| self.board.net(&p.net))
                    .is_some_and(|n| n.kind == NetKind::Gnd);
            if !on_net || self.is_open(&q.designator) {
                return false;
            }
            let base = q.pin_named("B").map_or("", |p| p.net.as_str());
            self.is_short(&q.designator)
                || (self.cpu_port_high(v)
                    && !self.calls_tape_motor()
                    && !self.resistor_open("CASS_MOTOR_CTL", base))
        })
    }

    /// The transistor on `net` (Q2 on 250469) lets the CPU switch the motor
    /// off again.
    fn motor_switch_works(&self, net: &str, v: &HashMap<String, f32>) -> bool {
        self.cpu_port_high(v)
            && self.board.components_of(ComponentKind::Npn).any(|q| {
                q.pin_named("C").is_some_and(|p| p.net == net)
                    && !self.is_open(&q.designator)
                    && !self.resistor_open(
                        "CASS_MOTOR_CTL",
                        q.pin_named("B").map_or("", |p| p.net.as_str()),
                    )
            })
    }

    fn cpu_port_high(&self, v: &HashMap<String, f32>) -> bool {
        v.get("+5V").copied().unwrap_or(0.0) >= 5.0 * SUPPLY_TOLERANCE
            && self
                .board
                .components_of(ComponentKind::Cpu)
                .all(|c| !self.is_dead(&c.designator))
    }

    fn rail(&self, net: &str) -> f32 {
        self.voltages().get(net).copied().unwrap_or(0.0)
    }

    /// Every supply pin of the chip sees its rail and its control pins work.
    fn chip_powered(&self, c: &ComponentDef, v: &HashMap<String, f32>) -> bool {
        c.pins.iter().all(|p| match self.board.net(&p.net) {
            Some(n) if n.kind == NetKind::Dc => {
                !self.has_cold_joint(&c.designator, p.number)
                    && v.get(&n.name).copied().unwrap_or(0.0) >= n.nominal * SUPPLY_TOLERANCE
            }
            _ => true,
        }) && v.get("+5V").copied().unwrap_or(0.0) >= 5.0 * SUPPLY_TOLERANCE
            && !self.control_pin_fault(c)
    }

    /// All chips of `kind` are alive and powered.
    fn works(&self, kind: ComponentKind) -> bool {
        let v = self.voltages();
        self.board
            .components_of(kind)
            .all(|c| !self.is_dead(&c.designator) && self.chip_powered(c, &v))
    }

    fn clock_running(&self) -> bool {
        self.powered && self.works(ComponentKind::Oscillator)
    }

    fn vic_running(&self) -> bool {
        self.clock_running() && self.works(ComponentKind::Vic)
    }

    fn cpu_running(&self) -> bool {
        self.vic_running() && self.works(ComponentKind::Cpu) && self.reset_released()
    }

    /// Level a glue-logic output pin on `net` drives, if any: a stuck pin
    /// wins, an unpowered or dead chip drives nothing.
    fn logic_driver(&self, net: &str, live: impl Fn() -> LogicLevel) -> Option<LogicLevel> {
        let v = self.voltages();
        let c = self
            .board
            .components_of(ComponentKind::Logic)
            .find(|c| c.pins.iter().any(|p| p.net == net && p.name.ends_with('Y')))?;
        let pin = c
            .pins
            .iter()
            .find(|p| p.net == net && p.name.ends_with('Y'))?;
        for f in self.faults.iter().filter(|f| f.component() == c.designator) {
            if let Fault::StuckPin { pin: n, level, .. } = f {
                if *n == pin.number {
                    return Some(match level {
                        PinLevel::Low => LogicLevel::Low,
                        PinLevel::High => LogicLevel::High,
                    });
                }
            }
            if let Fault::ColdJoint { pin: n, .. }
            | Fault::DirtyContact { pin: n, .. }
            | Fault::OpenTrace { pin: n, .. } = f
            {
                if *n == pin.number {
                    return Some(LogicLevel::Floating);
                }
            }
        }
        if self.is_dead(&c.designator) || !self.chip_powered(c, &v) {
            return Some(LogicLevel::Floating);
        }
        Some(live())
    }

    /// Power-on reset (250469: C43 -> U23 Schmitt inverter -> U22 open
    /// collector inverter -> /RES). With power on and C43 charged, U23's
    /// output is low and U22 releases /RES to its pull-up. A dead U23 leaves
    /// U22's TTL inputs floating, which reads as high, so U22 holds /RES low
    /// and the CPU never starts. A dead U22 lets the pull-up win. Boards
    /// without these nets have no modelled reset and are always released.
    fn reset_level(&self) -> LogicLevel {
        self.reset_level_if(self.reset_rc_level() == LogicLevel::High)
    }

    /// /RES with C43 charged above the Schmitt threshold, or not yet.
    fn reset_level_if(&self, charged: bool) -> LogicLevel {
        let held = match self.schmitt_if(charged) {
            LogicLevel::Low => LogicLevel::High,
            _ => LogicLevel::Low,
        };
        match self.logic_driver("RESET", || held) {
            // Open collector: an undriven output is pulled up (RP6).
            None | Some(LogicLevel::Floating) | Some(LogicLevel::High) => LogicLevel::High,
            Some(l) => l,
        }
    }

    /// U23 pin 5: C43 charged above the Schmitt threshold reads high. A
    /// board without the RC net reads high (reset released).
    fn reset_rc_level(&self) -> LogicLevel {
        match self.rc_volts("RESET_RC") {
            Some(v) if v < LS14_VT_PLUS => LogicLevel::Low,
            _ => LogicLevel::High,
        }
    }

    /// U23 pin 6, the inverted RC level. Low on a board without the chip.
    fn schmitt_if(&self, charged: bool) -> LogicLevel {
        let out = if charged {
            LogicLevel::Low
        } else {
            LogicLevel::High
        };
        self.logic_driver("RESET_N", || out)
            .unwrap_or(LogicLevel::Low)
    }

    fn reset_released(&self) -> bool {
        self.reset_level() == LogicLevel::High
    }

    fn pla_ok(&self) -> bool {
        self.powered && self.works(ComponentKind::Pla)
    }

    fn boots(&self) -> bool {
        // A stuck data or address line on the boot path crashes the KERNAL.
        let stuck = [
            ComponentKind::Cpu,
            ComponentKind::Pla,
            ComponentKind::RomKernal,
            ComponentKind::Dram,
        ]
        .into_iter()
        .any(|k| self.has_stuck_pin(k))
            || self.io_data_stuck().0 != 0;
        self.cpu_running()
            && self.pla_ok()
            && !stuck
            && self.works(ComponentKind::RomKernal)
            && self.works(ComponentKind::Dram)
            && self.works(ComponentKind::Cia)
    }

    pub fn power_led(&self) -> bool {
        self.rail("+5V") > 3.0
    }

    pub fn screen(&self) -> Screen {
        if self.powered && self.vic_running() && !self.tv_gets().0 {
            return Screen::NoSignal; // lost in the modulator
        }
        if let Some(m) = &self.machine {
            if self.cartridge.is_some() {
                return Screen::Emulated;
            }
            if let Some(v) = self.verdict {
                return v;
            }
            let f = m.frame();
            let first = &f.rgba[..4];
            if f.rgba.chunks_exact(4).all(|p| p == first) {
                return Screen::Black;
            }
            let same = match &self.reference {
                // Typing area starts at text row 6 (below READY.).
                Some(r) if self.typed || self.firmware.has_basic() => {
                    let n = crate::machine::TYPING_TOP * crate::machine::FRAME_W * 4;
                    r.frame().rgba[..n] == f.rgba[..n]
                }
                Some(r) => r.frame() == f,
                None => false,
            };
            return if same { Screen::Ready } else { Screen::Garbage };
        }
        if !self.vic_running() {
            Screen::NoSignal
        } else if !self.boots() {
            Screen::Black
        } else if !self.works(ComponentKind::RomChar) || !self.works(ComponentKind::RomBasic) {
            Screen::Garbage
        } else {
            Screen::Ready
        }
    }

    /// The SID itself produces sound on its AUDIO OUT pin.
    fn sid_sound(&self) -> bool {
        self.boots() && self.works(ComponentKind::Sid)
    }

    /// Level on the A/V connector's audio line, after the transistor buffer
    /// whose emitter drives `AUD_OUT` (Q3 on 250469).
    fn audio_out_level(&self) -> LogicLevel {
        let Some(buf) = self
            .board
            .components_of(ComponentKind::Npn)
            .find(|c| c.pin_named("E").is_some_and(|p| p.net == "AUD_OUT"))
        else {
            return if self.sid_sound() {
                LogicLevel::Pulsing
            } else {
                LogicLevel::Floating
            };
        };
        let collector_ok = buf
            .pin_named("C")
            .and_then(|p| self.board.net(&p.net))
            .is_some_and(|n| self.rail(&n.name) >= n.nominal * SUPPLY_TOLERANCE);
        if self.is_short(&buf.designator) {
            // Collector shorted to emitter: DC on the output, no signal.
            LogicLevel::High
        } else if self.is_open(&buf.designator) || !collector_ok {
            // Emitter resistor pulls the dead stage to ground.
            LogicLevel::Low
        } else if self.sid_sound() && !self.resistor_open("AUDIO", "Q3_BASE") {
            LogicLevel::Pulsing
        } else {
            LogicLevel::Low
        }
    }

    pub fn audio(&self) -> Audio {
        if self.powered && self.audio_out_level() == LogicLevel::Pulsing {
            if self.wiring().io_data_open[1] != 0 {
                Audio::Garbled
            } else if self.sid_filter_ok() {
                Audio::Ok
            } else {
                Audio::FilterFault
            }
        } else {
            Audio::Silent
        }
    }

    pub fn symptoms(&self) -> Symptoms {
        Symptoms {
            power_led: self.power_led(),
            screen: self.screen(),
            audio: self.audio(),
            keyboard: self.keyboard_ok(),
            disk: self.disk_ok(),
            tape: self.tape_motor(),
            colour: !self.powered || self.tv_gets().1,
        }
    }

    /// A disk drive on the serial port answers: the machine is up, CIA 2 and
    /// the bus drivers work and no serial line is stuck or cut.
    pub fn disk_ok(&self) -> bool {
        if !self.powered || self.screen() != Screen::Ready {
            return false;
        }
        let w = self.wiring();
        // CIA 2 port A: PA3-PA5 drive ATN, CLK, DATA; PA6, PA7 read them.
        w.cia2 && w.serial && w.cia_port_stuck[1].0 & 0xF8 == 0
    }

    /// The supply of the datasette's motor: off at READY (CPU port bit P5
    /// high, Q2 on 250469 conducts), about 6 V once the program drops P5.
    /// Boards without the driver modelled have a good one.
    pub fn tape_motor(&self) -> TapeMotor {
        let Some((driver, out)) = self.board.components_of(ComponentKind::Npn).find_map(|q| {
            let e = q.pin_named("E").filter(|p| p.net == "CASS_MOTOR")?;
            Some((q, e.net.as_str()))
        }) else {
            return TapeMotor::Ok;
        };
        let v = self.voltages();
        let volts = |net: &str| v.get(net).copied().unwrap_or(0.0);
        let net = |n: &str| driver.pin_named(n).map_or("", |p| p.net.as_str());
        // The motor may just run because the program wants it to.
        let held = self.is_short(&driver.designator) || !self.motor_switch_works(net("B"), &v);
        if volts(out) > 1.0 && (held || !self.calls_tape_motor()) {
            return TapeMotor::AlwaysOn;
        }
        if self.tape_lost(out) {
            return TapeMotor::Dead;
        }
        let reference = self
            .board
            .components_of(ComponentKind::Zener)
            .find(|z| z.pin_named("K").is_some_and(|p| p.net == net("B")));
        let base = reference.map_or(0.0, |z| self.zener_volts(z, &v, false));
        let running = if self.is_open(&driver.designator) {
            0.0
        } else {
            (base - driver.param("vbe", 0.65)).min(volts(net("C")) - driver.param("vce_sat", 0.2))
        };
        if running >= MOTOR_MIN_V {
            TapeMotor::Ok
        } else {
            TapeMotor::Dead
        }
    }

    /// All keys work: the machine is up, the keyboard is whole, CIA 1 works
    /// and none of its port pins (keyboard matrix) is stuck or off its pad.
    /// The test harness in the keyboard's place does not count as a fault.
    pub fn keyboard_ok(&self) -> bool {
        if !self.powered || self.screen() != Screen::Ready {
            return false;
        }
        let w = self.wiring();
        let keys = self.harness || (0..64).all(|k| self.key_works(k / 8, k % 8));
        keys && w.cia1 && w.cia_port_stuck[0].0 == 0
    }

    /// Logic state of a named signal net.
    pub fn net_level(&self, net: &str) -> LogicLevel {
        if !self.powered || self.rail("+5V") < 4.5 {
            return LogicLevel::Low;
        }
        if is_cold_node(net) {
            return LogicLevel::Floating;
        }
        if let Some(l) = self.held_level(net) {
            return l;
        }
        // U3 stands between the PLA and the ROM: a dead gate wins over what
        // the machine thinks of the select.
        if net != "ROM_CS" {
            if let Some(l) = self.machine.as_ref().and_then(|m| m.probe(net)) {
                return l;
            }
        }
        if let Some(l) = self.control_level(net) {
            return l;
        }
        if let Some(l) = self.stuck_port_level(net) {
            return l;
        }
        let driven_by_pla = |active: bool| {
            if !self.pla_ok() {
                LogicLevel::Floating
            } else if active {
                LogicLevel::Pulsing
            } else {
                LogicLevel::High
            }
        };
        match net {
            "DOTCLK" | "COLORCLK" if self.clock_running() => LogicLevel::Pulsing,
            "DOTCLK" | "COLORCLK" => LogicLevel::Low,
            "PHI0" if self.vic_running() => LogicLevel::Pulsing,
            // VIC-II refreshes and fetches DRAM even when the CPU is dead.
            "RAS" | "CAS" if self.vic_running() => LogicLevel::Pulsing,
            "RAS" | "CAS" => LogicLevel::High,
            // R9 passes the SID output on to Q3's base.
            "AUDIO" | "Q3_BASE" => {
                let cut = net == "Q3_BASE" && self.resistor_open("AUDIO", net);
                if self.sid_sound() && !cut {
                    LogicLevel::Pulsing
                } else {
                    LogicLevel::Floating
                }
            }
            "AUD_OUT" => self.audio_out_level(),
            // The CPU passes its clock on during reset, too.
            "PHI2" if self.vic_running() && self.works(ComponentKind::Cpu) => LogicLevel::Pulsing,
            "PHI0" | "PHI2" => LogicLevel::Low,
            "RESET" | "EXTRES" => self.reset_level(),
            "CASS_MOTOR_CTL" | "Q2_BASE" if self.cpu_port_high(&self.voltages()) => {
                if self.calls_tape_motor() {
                    LogicLevel::Low
                } else {
                    LogicLevel::High
                }
            }
            "CASS_MOTOR_CTL" | "Q2_BASE" => LogicLevel::Floating,
            // Pulled up by RP5 (and set high by the KERNAL); power LED via R5.
            "LORAM" | "HIRAM" | "CHAREN" | "LED_A"
                if self.rail("+5V") >= 5.0 * SUPPLY_TOLERANCE =>
            {
                LogicLevel::High
            }
            "LORAM" | "HIRAM" | "CHAREN" | "LED_A" => LogicLevel::Low,
            // Nothing plugged into the audio input: R14 holds it at GND.
            "AUD_IN" => LogicLevel::Low,
            // 50/60 Hz from the 9 V AC line, clamped by CR6.
            "TOD_IN" if self.rail("TOD_IN") > LS14_VT_PLUS => LogicLevel::Pulsing,
            "TOD_IN" => LogicLevel::Low,
            "TOD" => self
                .logic_driver("TOD", || match self.net_level("TOD_IN") {
                    LogicLevel::Pulsing => LogicLevel::Pulsing,
                    _ => LogicLevel::High,
                })
                .unwrap_or(LogicLevel::Floating),
            "RESET_RC" => self.reset_rc_level(),
            "RESET_N" => self.schmitt_if(self.reset_rc_level() == LogicLevel::High),
            n if is_bus_line(n) => {
                if self.cpu_running() {
                    LogicLevel::Pulsing
                } else {
                    LogicLevel::Floating
                }
            }
            // PLA outputs (active-low chip selects).
            "KERNAL_CS" | "BASIC_CS" | "CASRAM" | "CASRAM_D" | "CIA1_CS" | "CIA2_CS" => {
                driven_by_pla(self.cpu_running())
            }
            "CHAROM_CS" => driven_by_pla(self.vic_running()),
            // Cartridge ROM selects stay inactive without a cartridge.
            "ROML" | "ROMH" => driven_by_pla(false),
            _ => LogicLevel::Floating,
        }
    }

    /// Level a CIA port line is held at by a shorted port pin.
    fn stuck_port_level(&self, net: &str) -> Option<LogicLevel> {
        if !net.starts_with("CIA") {
            return None;
        }
        self.board
            .components_of(ComponentKind::Cia)
            .filter(|c| !self.is_removed(&c.designator))
            .find_map(|c| {
                let pin = c.pins.iter().find(|p| p.net == net)?.number;
                self.faults.iter().find_map(|f| match f {
                    Fault::StuckPin {
                        component,
                        pin: n,
                        level,
                    } if *component == c.designator && *n == pin => Some(match level {
                        PinLevel::Low => LogicLevel::Low,
                        PinLevel::High => LogicLevel::High,
                    }),
                    _ => None,
                })
            })
    }

    /// Where a probe on a pin lands: the pin's net, or for a leg with a cold
    /// joint its own isolated node (see [`cold_node`]).
    fn resolve_pin(&self, designator: &str, pin: u8) -> Result<String, MeasureError> {
        let c = self
            .board
            .component(designator)
            .ok_or_else(|| MeasureError::NoSuchComponent(designator.to_string()))?;
        if self.is_removed(designator) {
            return Err(MeasureError::Removed(designator.to_string()));
        }
        if self.covered(designator) {
            return Err(MeasureError::Covered(designator.to_string()));
        }
        let p = c
            .pin(pin)
            .ok_or_else(|| MeasureError::NoSuchPin(designator.to_string(), pin))?;
        // On a connector the probe touches the board's side of a dirty contact.
        let off_net = self.faults.iter().any(|f| {
            f.cuts(designator, pin)
                && !(c.kind == ComponentKind::Connector && matches!(f, Fault::DirtyContact { .. }))
        });
        if off_net {
            return Ok(cold_node(designator, pin));
        }
        Ok(p.net.clone())
    }

    /// Pin `pin` of `designator` is cut off its net (cold joint or broken
    /// trace).
    pub fn has_cold_joint(&self, designator: &str, pin: u8) -> bool {
        self.faults.iter().any(|f| f.cuts(designator, pin))
    }

    /// Solder a wire from a pin to its net, past any break in the trace or
    /// joint: fixes an open trace or a cold joint there.
    pub fn bridge(&mut self, designator: &str, pin: u8) -> Result<bool, String> {
        let Some(c) = self.board.component(designator) else {
            return Err(format!("no component {designator}"));
        };
        if c.pin(pin).is_none() {
            return Err(format!("{designator} has no pin {pin}"));
        }
        if self.powered {
            return Err("switch the machine off before soldering".into());
        }
        if self.is_removed(designator) {
            return Err(format!("{designator} is out of the board"));
        }
        // Not past a dirty contact: that one lies outside the solder joint.
        let mends = |f: &Fault| f.cuts(designator, pin) && !matches!(f, Fault::DirtyContact { .. });
        let was = self.faults.iter().any(mends);
        self.faults.retain(|f| !mends(f));
        self.events
            .push(format!("wire bridge on {designator} pin {pin}"));
        Ok(was)
    }

    /// Resolder one joint: fixes a cold joint there (and nothing else).
    pub fn reflow(&mut self, designator: &str, pin: u8) -> Result<bool, String> {
        let Some(c) = self.board.component(designator) else {
            return Err(format!("no component {designator}"));
        };
        if c.pin(pin).is_none() {
            return Err(format!("{designator} has no pin {pin}"));
        }
        if self.powered {
            return Err("switch the machine off before soldering".into());
        }
        if self.is_removed(designator) {
            return Err(format!("{designator} is out of the board"));
        }
        let was = self
            .faults
            .iter()
            .any(|f| matches!(f, Fault::ColdJoint { .. }) && f.cuts(designator, pin));
        self.faults
            .retain(|f| !(matches!(f, Fault::ColdJoint { .. }) && f.cuts(designator, pin)));
        self.events
            .push(format!("{designator} pin {pin} resoldered"));
        Ok(was)
    }

    /// Multimeter on DC volts, black probe on GND.
    pub fn measure_dc(&self, designator: &str, pin: u8) -> Result<f32, MeasureError> {
        let net = &self.resolve_pin(designator, pin)?;
        let v5 = self.rail("+5V");
        if let Some(v) = self.rc_volts(net) {
            return Ok(v);
        }
        if let Some(v) = self.analog_volts(net) {
            return Ok(v);
        }
        Ok(match self.board.net(net).map(|n| n.kind) {
            Some(NetKind::Dc) => self.rail(net),
            Some(NetKind::Ac | NetKind::Gnd) => 0.0,
            // Average voltage a DMM shows on a digital line.
            Some(NetKind::Logic) | None => match self.net_level(net) {
                LogicLevel::Low => {
                    if self.powered {
                        0.08
                    } else {
                        0.0
                    }
                }
                LogicLevel::High => (v5 - 0.3).max(0.0),
                LogicLevel::Pulsing => self
                    .high_share(net)
                    .map_or(v5 * 0.45, |h| h * (v5 - 0.3) + (1.0 - h) * 0.08),
                LogicLevel::Floating => 1.42,
            },
        })
    }

    /// Multimeter on AC volts.
    pub fn measure_ac(&self, designator: &str, pin: u8) -> Result<f32, MeasureError> {
        let net = &self.resolve_pin(designator, pin)?;
        Ok(match self.board.net(net).map(|n| n.kind) {
            Some(NetKind::Ac) => self.rail(net),
            _ => 0.0,
        })
    }

    /// Logic probe on a pin.
    pub fn probe_logic(&self, designator: &str, pin: u8) -> Result<LogicLevel, MeasureError> {
        let net = &self.resolve_pin(designator, pin)?;
        Ok(match self.board.net(net).map(|n| n.kind) {
            Some(NetKind::Gnd) => LogicLevel::Low,
            Some(NetKind::Ac) => LogicLevel::Floating,
            Some(NetKind::Dc) => {
                if self.rail(net) > 2.4 {
                    LogicLevel::High
                } else {
                    LogicLevel::Low
                }
            }
            Some(NetKind::Logic) | None => self.net_level(net),
        })
    }
}

impl Simulation {
    /// Resistances the board shows to an ohmmeter with the power brick
    /// unplugged and the power switch on. Chips are high impedance; diode
    /// junctions stay open (the low ohms test voltage does not open them);
    /// only faults that make a part conduct add a path.
    pub fn resistive_elements(&self) -> Vec<Element> {
        let mut out = Vec::new();
        for c in &self.board.components {
            if c.off_board || self.is_removed(&c.designator) {
                continue;
            }
            let open = self.is_open(&c.designator);
            let short = self.is_short(&c.designator);
            let mut add = |a: &str, b: &str, ohms: f32| {
                let (Some(pa), Some(pb)) = (c.pin_named(a), c.pin_named(b)) else {
                    return;
                };
                out.push(Element {
                    a: pa.net.clone(),
                    b: pb.net.clone(),
                    ohms,
                    part: c.designator.clone(),
                });
            };
            match c.kind {
                ComponentKind::Resistor if !open => {
                    add("1", "2", if short { 0.0 } else { c.param("ohms", 0.0) })
                }
                ComponentKind::ResistorNetwork if !open => {
                    let ohms = if short { 0.0 } else { c.param("ohms", 0.0) };
                    for p in c.pins.iter().filter(|p| p.name != "C") {
                        add("C", &p.name, ohms);
                    }
                }
                ComponentKind::Fuse if !open => add("IN", "OUT", c.param("ohms", FUSE_OHMS)),
                ComponentKind::Switch if !open => {
                    for pole in 1..=4 {
                        add(&format!("IN{pole}"), &format!("OUT{pole}"), CONTACT_OHMS);
                    }
                }
                ComponentKind::Capacitor if !open => {
                    let leak = self.faults.iter().find_map(|f| match f {
                        Fault::Leaky { component, ohms } if *component == c.designator => {
                            Some(*ohms)
                        }
                        _ => None,
                    });
                    // Electrolytics have pins `+`/`-`, ceramics `1`/`2`.
                    let (a, b) = if c.pin_named("+").is_some() {
                        ("+", "-")
                    } else {
                        ("1", "2")
                    };
                    match (short, leak) {
                        (true, _) => add(a, b, SHORT_OHMS),
                        (false, Some(r)) => add(a, b, r),
                        _ => {}
                    }
                }
                // A chip failed short: its lowest supply rail to GND.
                k if short && is_chip(k) => {
                    let gnd = c.pins.iter().find(|p| {
                        self.board
                            .net(&p.net)
                            .is_some_and(|n| n.kind == NetKind::Gnd)
                    });
                    let vcc = c
                        .pins
                        .iter()
                        .filter_map(|p| self.board.net(&p.net).map(|n| (p, n)))
                        .filter(|(_, n)| n.kind == NetKind::Dc)
                        .min_by(|a, b| a.1.nominal.total_cmp(&b.1.nominal));
                    if let (Some(g), Some((p, _))) = (gnd, vcc) {
                        add(&p.name, &g.name, CHIP_SHORT_OHMS);
                    }
                }
                ComponentKind::Zener | ComponentKind::Diode if short => add("A", "K", SHORT_OHMS),
                ComponentKind::Npn if short => add("C", "E", SHORT_OHMS),
                ComponentKind::BridgeRectifier if short => {
                    add("AC", "+", SHORT_OHMS);
                    add("AC", "-", SHORT_OHMS);
                }
                _ => {}
            }
        }
        out
    }

    /// Semiconductor junctions the diode range of a multimeter can open.
    /// Every signal pin of a chip has a junction from GND (substrate /
    /// input protection diode): red probe on GND, black on the pin reads
    /// ~0.5 V, the classic "diode mode" check of chip pins. Failed-short
    /// parts are already low resistances, open parts have no junction.
    pub fn junctions(&self) -> Vec<Junction> {
        let mut out = Vec::new();
        let gnd = self
            .board
            .nets
            .iter()
            .find(|n| n.kind == NetKind::Gnd)
            .map(|n| n.name.clone());
        for c in &self.board.components {
            if c.off_board
                || self.is_removed(&c.designator)
                || self.is_open(&c.designator)
                || self.is_short(&c.designator)
            {
                continue;
            }
            let mut add = |a: &str, k: &str, vf: f32| {
                let (Some(pa), Some(pk)) = (c.pin_named(a), c.pin_named(k)) else {
                    return;
                };
                out.push(Junction {
                    anode: pa.net.clone(),
                    cathode: pk.net.clone(),
                    vf,
                    part: c.designator.clone(),
                });
            };
            match c.kind {
                ComponentKind::Zener => {
                    add("A", "K", SIGNAL_DIODE_VF);
                    // Zener voltages within the meter's range read backwards.
                    add("K", "A", c.param("vz", f32::MAX));
                }
                ComponentKind::Diode => add("A", "K", SIGNAL_DIODE_VF),
                ComponentKind::Npn => {
                    add("B", "E", c.param("vbe", 0.65));
                    add("B", "C", c.param("vbe", 0.65) - 0.02);
                }
                ComponentKind::BridgeRectifier => {
                    add("AC", "+", RECTIFIER_VF);
                    add("-", "AC", RECTIFIER_VF);
                }
                // CR4 from the 9 V base into the pump node, CR3 on to C66.
                ComponentKind::ChargePump => {
                    add("BASE", "PUMP", RECTIFIER_VF);
                    add("PUMP", "OUT", RECTIFIER_VF);
                }
                k if is_chip(k) => {
                    let Some(gnd) = &gnd else { continue };
                    for p in &c.pins {
                        let signal = self
                            .board
                            .net(&p.net)
                            .is_none_or(|n| n.kind == NetKind::Logic);
                        if signal {
                            let cathode = if self.has_cold_joint(&c.designator, p.number) {
                                cold_node(&c.designator, p.number)
                            } else {
                                p.net.clone()
                            };
                            out.push(Junction {
                                anode: gnd.clone(),
                                cathode,
                                vf: CHIP_PIN_VF,
                                part: c.designator.clone(),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Diode test between two pins (red, black) with the power off, in
    /// volts. `Ok(None)` is "OL".
    pub fn measure_diode(
        &self,
        red: (&str, u8),
        black: (&str, u8),
    ) -> Result<Option<f32>, MeasureError> {
        let a = self.resolve_pin(red.0, red.1)?;
        let b = self.resolve_pin(black.0, black.1)?;
        self.diode_between(&a, &b)
    }

    /// Diode test between a pin and GND, both ways:
    /// (red on the pin, red on GND).
    pub fn measure_diode_to_gnd(
        &self,
        designator: &str,
        pin: u8,
    ) -> Result<(Option<f32>, Option<f32>), MeasureError> {
        let net = self.resolve_pin(designator, pin)?;
        let Some(gnd) = self.board.nets.iter().find(|n| n.kind == NetKind::Gnd) else {
            return Ok((None, None));
        };
        let gnd = gnd.name.clone();
        Ok((
            self.diode_between(&net, &gnd)?,
            self.diode_between(&gnd, &net)?,
        ))
    }

    fn diode_between(&self, red: &str, black: &str) -> Result<Option<f32>, MeasureError> {
        if self.powered {
            return Err(MeasureError::Powered);
        }
        Ok(network::diode_reading(
            &self.resistive_elements(),
            &self.junctions(),
            red,
            black,
        ))
    }

    /// Ohmmeter between two pins. `Ok(None)` is an open circuit ("OL").
    pub fn measure_ohms(
        &self,
        red: (&str, u8),
        black: (&str, u8),
    ) -> Result<Option<f32>, MeasureError> {
        let a = self.resolve_pin(red.0, red.1)?;
        let b = self.resolve_pin(black.0, black.1)?;
        if self.powered {
            return Err(MeasureError::Powered);
        }
        Ok(Network::new(&self.resistive_elements()).resistance(&a, &b))
    }

    /// Ohmmeter from a pin to ground (black probe on GND).
    pub fn measure_ohms_to_gnd(
        &self,
        designator: &str,
        pin: u8,
    ) -> Result<Option<f32>, MeasureError> {
        let net = self.resolve_pin(designator, pin)?;
        if self.powered {
            return Err(MeasureError::Powered);
        }
        let Some(gnd) = self.board.nets.iter().find(|n| n.kind == NetKind::Gnd) else {
            return Ok(None);
        };
        Ok(Network::new(&self.resistive_elements()).resistance(&net, &gnd.name))
    }
}

/// Resistance of an intact fuse (1.5 A glass fuse, typical).
const FUSE_OHMS: f32 = 0.1;
/// Closed switch contact.
const CONTACT_OHMS: f32 = 0.05;
/// Forward drop of a small-signal silicon junction at the 1 mA diode test.
const SIGNAL_DIODE_VF: f32 = 0.62;
/// Substrate / input protection diode of a chip pin at 1 mA.
const CHIP_PIN_VF: f32 = 0.55;

/// Bit of a CIA port net in `Wiring::cia_port_stuck`: "CIA1_PA3" with
/// prefix "CIA1_P" -> 3, "CIA1_PB3" -> 11.
fn cia_port_bit(net: &str, prefix: &str) -> Option<u8> {
    let rest = net.strip_prefix(prefix)?;
    let (port, bit) = rest.split_at_checked(1)?;
    let bit: u8 = bit.parse().ok().filter(|b| *b < 8)?;
    match port {
        "A" => Some(bit),
        "B" => Some(bit + 8),
        _ => None,
    }
}

/// Temperatures are stepped every quarter second of machine time.
const HEAT_STEP_CYCLES: u64 = 246_312;

/// Node name of a leg that lost its pad: on no board net.
fn cold_node(designator: &str, pin: u8) -> String {
    format!("{designator}~{pin}")
}

fn is_cold_node(net: &str) -> bool {
    net.contains('~')
}

/// Integrated circuits (as opposed to discrete parts).
fn is_chip(kind: ComponentKind) -> bool {
    use ComponentKind::*;
    matches!(
        kind,
        Cpu | Pla | Oscillator | RomBasic | RomKernal | RomChar | Vic | Sid | Cia | Dram | Logic
    )
}

/// Forward drop of a rectifier diode (1N4001, bridge) at 1 mA.
const RECTIFIER_VF: f32 = 0.52;
/// A part that has failed short.
const SHORT_OHMS: f32 = 0.3;
/// A chip failed short inside, supply to GND: lower than the rest of the
/// board together, enough to fold the brick down and cook the chip.
const CHIP_SHORT_OHMS: f32 = 1.5;

/// Bit number of a data net: D0-D7 (CPU bus), D8-D11 (VIC-II colour).
fn data_bit(net: &str) -> Option<u8> {
    net.strip_prefix('D')
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| *n <= 11)
}

fn address_bit(net: &str) -> Option<u8> {
    net.strip_prefix('A')
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|n| *n <= 15)
}

/// CPU address/data bus lines and R/W.
fn is_bus_line(net: &str) -> bool {
    let numbered = |prefix: char, max: u8| {
        net.strip_prefix(prefix)
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| n <= max)
    };
    net == "RW" || numbered('A', 15) || numbered('D', 7)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin;

    fn sim(faults: Vec<Fault>) -> Simulation {
        let mut s = Simulation::new(builtin::board("250469").unwrap(), faults);
        s.set_power(true);
        s.settle();
        s
    }

    fn off(faults: Vec<Fault>) -> Simulation {
        Simulation::new(builtin::board("250469").unwrap(), faults)
    }

    #[test]
    fn ports_can_be_measured_but_not_desoldered() {
        let mut s = sim(vec![]);
        // +5 V at the power input, user port, cassette port, control ports.
        for (d, pin) in [("CN7", 4), ("CN2", 2), ("CN3", 2), ("CN8", 7), ("CN9", 7)] {
            let v = s.measure_dc(d, pin).unwrap();
            assert!((v - 5.0).abs() < 0.15, "{d} pin {pin}: {v}");
        }
        // 9 V AC reaches the user port through F1 only.
        assert!(s.measure_ac("CN2", 11).unwrap() > 8.0);
        let f1 = sim(vec![Fault::Open {
            component: "F1".into(),
        }]);
        assert!(f1.measure_ac("CN2", 11).unwrap() < 0.5);
        assert!(f1.measure_ac("CN7", 7).unwrap() > 8.0);
        // The bus is alive at the cartridge port.
        assert_eq!(s.probe_logic("CN6", 21), Ok(LogicLevel::Pulsing));
        s.set_power(false);
        assert!(s.remove("CN6").is_err() && s.replace("CN6").is_err());
        assert!(!s.is_removed("CN6"));
    }

    #[test]
    fn ohmmeter_finds_shorted_sid_supply_cap() {
        let s = off(vec![]);
        // Healthy: nothing conducts from the pump net or the zener to GND.
        assert_eq!(s.measure_ohms_to_gnd("C66", 1), Ok(None));
        assert_eq!(s.measure_ohms_to_gnd("CR7", 1), Ok(None));
        let r = s.measure_ohms(("R100", 1), ("R100", 2)).unwrap().unwrap();
        assert!((r - 1800.0).abs() < 1.0, "{r}");

        let s = off(vec![Fault::Short {
            component: "C66".into(),
        }]);
        let r = s.measure_ohms_to_gnd("C66", 1).unwrap().unwrap();
        assert!(r < 1.0, "{r}");
        // Through R100 the zener node sees the short as 1.8 k.
        let r = s.measure_ohms_to_gnd("CR7", 1).unwrap().unwrap();
        assert!((r - 1800.0).abs() < 2.0, "{r}");
    }

    #[test]
    fn ohmmeter_sees_the_schematic_resistors() {
        let s = off(vec![]);
        let near = |r: Option<f32>, want: f32| r.is_some_and(|r| (r - want).abs() < want * 1e-3);
        assert!(near(s.measure_ohms_to_gnd("Q3", 1).unwrap(), 1000.0)); // R12
        assert!(near(s.measure_ohms_to_gnd("R14", 1).unwrap(), 100e3));
        assert!(near(s.measure_ohms(("Q1", 2), ("Q1", 3)).unwrap(), 470.0)); // R1
        assert!(near(s.measure_ohms(("U6", 24), ("Q2", 3)).unwrap(), 1000.0)); // R3
        assert!(near(s.measure_ohms(("U9", 27), ("Q3", 3)).unwrap(), 10e3)); // R9
        assert!(near(s.measure_ohms(("CR6", 1), ("F1", 2)).unwrap(), 560.0)); // R16
        // Two RP5 pull-ups in series between LORAM and HIRAM.
        assert!(near(
            s.measure_ohms(("U6", 29), ("U6", 28)).unwrap(),
            6600.0
        ));
        assert!(near(s.measure_ohms(("C43", 1), ("U6", 6)).unwrap(), 3300.0)); // RP3
        assert!(near(s.measure_ohms(("C59", 1), ("U6", 6)).unwrap(), 10e3)); // R17
        assert!(near(
            s.measure_ohms(("U8", 22), ("U10", 16)).unwrap(),
            100.0
        )); // R101
        assert!(near(s.measure_ohms(("U6", 23), ("U6", 6)).unwrap(), 3300.0)); // RP4 A15
        assert!(near(
            s.measure_ohms(("U22", 2), ("U22", 14)).unwrap(),
            1000.0
        )); // RP6
    }

    #[test]
    fn diode_test_reads_junctions() {
        let s = off(vec![]);
        // Q2 base-emitter: red on the base reads one junction, reversed OL.
        let (fwd, rev) = s.measure_diode_to_gnd("Q2", 3).unwrap();
        assert!(fwd.is_some_and(|v| (0.5..0.75).contains(&v)), "{fwd:?}");
        // Reversed: the CPU's P5 protection diode plus R3 1 k (1 V).
        assert!(rev.is_some_and(|v| (1.5..1.6).contains(&v)), "{rev:?}");
        // A chip data pin: ~0.55 V with red on GND, OL the other way.
        let (fwd, rev) = s.measure_diode_to_gnd("U6", 30).unwrap();
        assert_eq!(fwd, None);
        assert!(rev.is_some_and(|v| (0.5..0.6).contains(&v)), "{rev:?}");
        // Bridge CR2: GND -> AC -> + is two rectifier diodes (~1.0 V).
        let (fwd, rev) = s.measure_diode_to_gnd("CR2", 1).unwrap();
        assert_eq!(fwd, None);
        assert!(rev.is_some_and(|v| (0.9..1.2).contains(&v)), "{rev:?}");
        // Base to collector of Q5 (red on base) is a junction too.
        let v = s.measure_diode(("Q5", 3), ("Q5", 2)).unwrap();
        assert!(v.is_some_and(|v| v < 0.75), "{v:?}");
        // A shorted Q2 reads ~0 from collector to GND.
        let s = off(vec![Fault::Short {
            component: "Q2".into(),
        }]);
        let (fwd, _) = s.measure_diode_to_gnd("Q2", 2).unwrap();
        assert!(fwd.is_some_and(|v| v < 0.01), "{fwd:?}");
        // Open Q2: the base junction is gone.
        let s = off(vec![Fault::Open {
            component: "Q2".into(),
        }]);
        assert_eq!(s.measure_diode_to_gnd("Q2", 3).unwrap().0, None);
    }

    #[test]
    fn ohmmeter_sees_fuse_leaky_cap_and_needs_power_off() {
        let s = off(vec![]);
        let fuse = s.measure_ohms(("F1", 1), ("F1", 2)).unwrap().unwrap();
        assert!(fuse < 1.0, "{fuse}");
        let s = off(vec![Fault::Open {
            component: "F1".into(),
        }]);
        assert_eq!(s.measure_ohms(("F1", 1), ("F1", 2)), Ok(None));
        let s = off(vec![Fault::Leaky {
            component: "C58".into(),
            ohms: 220.0,
        }]);
        // In parallel with the 8.9 k of bias resistors in the modulator.
        let r = s.measure_ohms_to_gnd("C58", 1).unwrap().unwrap();
        assert!((r - 214.7).abs() < 1.0, "{r}");
        assert_eq!(
            sim(vec![]).measure_ohms_to_gnd("C58", 1),
            Err(MeasureError::Powered)
        );
    }

    #[test]
    fn healthy_machine_boots() {
        let s = sim(vec![]);
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
        // 5.05 V brick less the drop over its internal resistance at ~0.5 A.
        assert!((s.measure_dc("U6", 6).unwrap() - 5.04).abs() < 0.01);
        assert!((s.measure_dc("U9", 28).unwrap() - 9.0).abs() < 0.05);
        assert_eq!(s.probe_logic("U6", 39).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.probe_logic("U4", 22).unwrap(), LogicLevel::Pulsing);
    }

    #[test]
    fn powered_off_reads_zero() {
        let mut s = sim(vec![]);
        s.set_power(false);
        assert!(!s.power_led());
        assert_eq!(s.measure_dc("U6", 6).unwrap(), 0.0);
        assert_eq!(s.measure_dc("U6", 7).unwrap(), 0.0);
        assert_eq!(s.probe_logic("U6", 39).unwrap(), LogicLevel::Low);
    }

    #[test]
    fn dead_pla_black_screen_floating_selects() {
        let s = sim(vec![Fault::Dead {
            component: "U8".into(),
        }]);
        assert!(s.power_led());
        assert_eq!(s.screen(), Screen::Black);
        assert_eq!(s.audio(), Audio::Silent);
        // CPU is clocked and runs (garbage), so the bus toggles...
        assert_eq!(s.probe_logic("U6", 7).unwrap(), LogicLevel::Pulsing);
        // ...but the chip selects from the PLA are not driven.
        assert_eq!(s.probe_logic("U8", 15).unwrap(), LogicLevel::Floating);
        assert!((s.measure_dc("U8", 15).unwrap() - 1.42).abs() < 1e-3);
        // U3 reads its open inputs as high and keeps the ROM deselected.
        assert_eq!(s.probe_logic("U4", 22).unwrap(), LogicLevel::High);
        // Supply on the board is fine; VIC-II still clocks the DRAM.
        assert!(s.measure_dc("U4", 28).unwrap() > 4.9);
        assert_eq!(s.probe_logic("U10", 5).unwrap(), LogicLevel::Pulsing);
    }

    #[test]
    fn blown_fuse_boots_but_silent() {
        let s = sim(vec![Fault::Open {
            component: "F1".into(),
        }]);
        assert_eq!(s.screen(), Screen::Ready);
        assert_eq!(s.audio(), Audio::Silent);
        assert!((s.measure_ac("F1", 1).unwrap() - 9.6).abs() < 1e-3);
        assert_eq!(s.measure_ac("F1", 2).unwrap(), 0.0);
        assert_eq!(s.measure_dc("CR2", 1).unwrap(), 0.0);
        assert_eq!(s.measure_dc("U9", 28).unwrap(), 0.0);
    }

    #[test]
    fn diagnostic_cart_sound_reaches_the_socket_only_when_the_path_works() {
        let loud = |faults: Vec<Fault>| {
            let mut s = off(faults);
            s.insert_cartridge(Cartridge::diagnostic()).unwrap();
            s.set_power(true);
            s.run(265 * crate::machine::CYCLES_PER_FRAME);
            s.take_audio().iter().filter(|x| x.abs() > 0.05).count()
        };
        assert!(loud(vec![]) > 1000);
        assert_eq!(
            loud(vec![Fault::Open {
                component: "F1".into()
            }]),
            0
        );
    }

    #[test]
    fn cold_joint_on_a_dram_data_leg_is_found_and_resoldered() {
        let cold = || {
            vec![Fault::ColdJoint {
                component: "U11".into(),
                pin: 17,
            }]
        };
        let s = sim(cold());
        assert_ne!(s.screen(), Screen::Ready, "D7 never reaches the DRAM");
        assert_eq!(s.probe_logic("U11", 17).unwrap(), LogicLevel::Floating);
        // Power off: leg 17 to the CPU's D7 is open, a healthy board ~0 ohm.
        let mut s = off(cold());
        assert_eq!(s.measure_ohms(("U11", 17), ("U6", 30)).unwrap(), None);
        assert!(
            off(vec![])
                .measure_ohms(("U11", 17), ("U6", 30))
                .unwrap()
                .unwrap()
                < 1.0
        );
        // The chip's own input junction is still on the leg.
        assert!(s.measure_diode_to_gnd("U11", 17).unwrap().1.is_some());
        assert_eq!(s.reflow("U11", 16), Ok(false), "wrong joint");
        assert_eq!(s.reflow("U11", 17), Ok(true));
        s.set_power(true);
        s.settle();
        assert_eq!(s.screen(), Screen::Ready);
        assert!(s.faults().is_empty());
    }

    #[test]
    fn open_trace_survives_a_new_part_and_needs_a_wire() {
        let mut s = off(vec![Fault::OpenTrace {
            component: "U5".into(),
            pin: 24,
        }]);
        s.set_power(true);
        s.settle();
        assert_eq!(s.screen(), Screen::Garbage);
        assert!(
            (s.measure_dc("U5", 24).unwrap() - 1.42).abs() < 0.1,
            "pin floats"
        );
        s.set_power(false);
        s.replace("U5").unwrap();
        assert_eq!(s.reflow("U5", 24), Ok(false));
        assert_eq!(s.faults().len(), 1, "a new chip does not mend copper");
        assert_eq!(s.bridge("U5", 24), Ok(true));
        s.set_power(true);
        s.settle();
        assert_eq!(s.screen(), Screen::Ready);
    }

    #[test]
    fn cold_joint_on_a_supply_leg_unpowers_the_chip() {
        let s = sim(vec![Fault::ColdJoint {
            component: "U5".into(),
            pin: 24,
        }]);
        assert_eq!(s.screen(), Screen::Garbage);
    }

    fn approx(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.02
    }

    #[test]
    fn healthy_sid_supply_chain() {
        let s = sim(vec![]);
        // Bridge: 9.6 V AC * sqrt(2) - 2 diode drops - ripple.
        assert!(approx(s.measure_dc("CR2", 1).unwrap(), 11.38));
        // Charge pump stacks another AC peak on top.
        assert!(approx(s.measure_dc("Q5", 2).unwrap(), 22.56));
        assert!(approx(s.measure_dc("CR7", 1).unwrap(), 9.6));
        assert!(approx(s.measure_dc("Q5", 1).unwrap(), 9.0));
        assert_eq!(s.probe_logic("Q3", 1).unwrap(), LogicLevel::Pulsing);
    }

    #[test]
    fn open_pass_transistor_silent_with_good_inputs() {
        let s = sim(vec![Fault::Open {
            component: "Q5".into(),
        }]);
        assert_eq!(s.screen(), Screen::Ready);
        assert_eq!(s.audio(), Audio::Silent);
        assert!(s.measure_ac("F1", 2).unwrap() > 9.0);
        assert!(approx(s.measure_dc("Q5", 2).unwrap(), 22.56));
        assert!(approx(s.measure_dc("Q5", 3).unwrap(), 9.6));
        assert_eq!(s.measure_dc("Q5", 1).unwrap(), 0.0);
    }

    #[test]
    fn open_zener_lets_sid_supply_run_away() {
        let s = sim(vec![Fault::Open {
            component: "CR7".into(),
        }]);
        assert!(approx(s.measure_dc("U9", 28).unwrap(), 22.56 - 0.6));
    }

    #[test]
    fn shorted_zener_kills_sid_supply() {
        let s = sim(vec![Fault::Short {
            component: "CR7".into(),
        }]);
        assert_eq!(s.measure_dc("U9", 28).unwrap(), 0.0);
        assert_eq!(s.audio(), Audio::Silent);
    }

    #[test]
    fn shorted_pass_transistor_passes_pump_voltage() {
        let s = sim(vec![Fault::Short {
            component: "Q5".into(),
        }]);
        assert!(approx(s.measure_dc("U9", 28).unwrap(), 22.56));
    }

    #[test]
    fn dead_charge_pump_starves_the_regulator() {
        let s = sim(vec![Fault::Open {
            component: "CR3".into(),
        }]);
        assert!(approx(s.measure_dc("CR2", 1).unwrap(), 11.38));
        assert_eq!(s.measure_dc("Q5", 2).unwrap(), 0.0);
        assert_eq!(s.audio(), Audio::Silent);
    }

    #[test]
    fn open_audio_buffer_sid_plays_but_no_sound_out() {
        let s = sim(vec![Fault::Open {
            component: "Q3".into(),
        }]);
        assert_eq!(s.screen(), Screen::Ready);
        assert_eq!(s.audio(), Audio::Silent);
        // SID itself is fine and powered...
        assert!(approx(s.measure_dc("U9", 28).unwrap(), 9.0));
        assert_eq!(s.probe_logic("U9", 27).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.probe_logic("Q3", 3).unwrap(), LogicLevel::Pulsing);
        // ...the buffer's emitter is dead.
        assert_eq!(s.probe_logic("Q3", 1).unwrap(), LogicLevel::Low);
    }

    #[test]
    fn shorted_bridge_blows_fuse_again_and_again() {
        let mut s = sim(vec![Fault::Short {
            component: "CR2".into(),
        }]);
        assert!(s.faults().contains(&Fault::Open {
            component: "F1".into()
        }));
        assert_eq!(s.audio(), Audio::Silent);
        assert_eq!(s.screen(), Screen::Ready);
        // New fuse alone: blows on the next power-up.
        s.set_power(false);
        s.replace("F1").unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.measure_ac("F1", 2).unwrap(), 0.0);
        // Bridge and fuse: fixed.
        s.set_power(false);
        s.replace("CR2").unwrap();
        s.replace("F1").unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn dead_oscillator_no_signal() {
        let s = sim(vec![Fault::Dead {
            component: "U20".into(),
        }]);
        assert!(s.power_led());
        assert_eq!(s.screen(), Screen::NoSignal);
        assert_eq!(s.probe_logic("U7", 22).unwrap(), LogicLevel::Low);
        assert_eq!(s.probe_logic("U6", 1).unwrap(), LogicLevel::Low);
    }

    #[test]
    fn dead_char_rom_garbage() {
        let s = sim(vec![Fault::Dead {
            component: "U5".into(),
        }]);
        assert_eq!(s.screen(), Screen::Garbage);
    }

    #[test]
    fn replace_requires_power_off_and_fixes() {
        let mut s = sim(vec![Fault::Dead {
            component: "U8".into(),
        }]);
        assert!(s.replace("U8").is_err());
        s.set_power(false);
        s.replace("U8").unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn another_c64_tells_a_bad_chip_from_a_good_one() {
        // Two faults: the PLA is dead, the SID is fine but has no supply.
        let mut s = sim(vec![
            Fault::Dead {
                component: "U8".into(),
            },
            Fault::Open {
                component: "F1".into(),
            },
        ]);
        assert!(s.try_in_good_machine("U8").is_err(), "still soldered in");
        s.set_power(false);
        for d in ["U8", "U9"] {
            s.remove(d).unwrap();
        }
        assert_eq!(s.try_in_good_machine("U8").unwrap().screen, Screen::Black);
        assert_eq!(s.try_in_good_machine("U9"), Ok(Symptoms::HEALTHY));
        s.remove("F1").unwrap();
        assert!(s.try_in_good_machine("F1").is_err(), "chips only");
    }

    #[test]
    fn soldering_a_part_in_again_mends_its_joint_but_not_the_trace() {
        let cold = Fault::ColdJoint {
            component: "U11".into(),
            pin: 17,
        };
        let trace = Fault::OpenTrace {
            component: "U5".into(),
            pin: 24,
        };
        let mut s = sim(vec![cold, trace.clone()]);
        s.set_power(false);
        for d in ["U11", "U5"] {
            s.remove(d).unwrap();
        }
        assert_eq!(s.try_in_good_machine("U11"), Ok(Symptoms::HEALTHY));
        let how = |new_part| Install {
            new_part,
            fit_socket: false,
        };
        s.install("U11", how(false)).unwrap();
        s.install("U5", how(true)).unwrap();
        assert_eq!(s.faults(), [trace]);
    }

    #[test]
    fn removed_part_is_missing_from_the_board() {
        let mut s = sim(vec![]);
        assert!(s.remove("U7").is_err(), "needs power off");
        s.set_power(false);
        s.remove("U7").unwrap();
        assert!(s.remove("U7").is_err(), "already out");
        assert!(s.is_removed("U7") && !s.is_socketed("U7"));
        s.set_power(true);
        assert_eq!(s.screen(), Screen::NoSignal);
        assert_eq!(
            s.measure_dc("U7", 40),
            Err(MeasureError::Removed("U7".into()))
        );
        s.set_power(false);
        let back = Install {
            new_part: false,
            fit_socket: true,
        };
        s.install("U7", back).unwrap();
        assert!(s.is_socketed("U7"));
        s.set_power(true);
        s.settle();
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn putting_a_bad_part_back_keeps_the_fault() {
        let mut s = sim(vec![Fault::Dead {
            component: "U8".into(),
        }]);
        s.set_power(false);
        s.remove("U8").unwrap();
        let same = Install {
            new_part: false,
            fit_socket: false,
        };
        s.install("U8", same).unwrap();
        assert!(s.install("U8", same).is_err(), "already in");
        s.set_power(true);
        assert!(s.is_dead("U8"));
        s.set_power(false);
        s.remove("U8").unwrap();
        s.install(
            "U8",
            Install {
                new_part: true,
                fit_socket: false,
            },
        )
        .unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn missing_psu_gives_no_power_and_takes_no_socket() {
        let mut s = sim(vec![]);
        s.set_power(false);
        s.remove("PSU").unwrap();
        s.set_power(true);
        assert!(!s.power_led());
        s.set_power(false);
        s.install(
            "PSU",
            Install {
                new_part: false,
                fit_socket: true,
            },
        )
        .unwrap_err();
    }

    #[test]
    fn overvoltage_supply_kills_pla() {
        let mut s = sim(vec![Fault::Overvoltage {
            component: "PSU".into(),
            volts: 6.4,
        }]);
        assert!(s.is_dead("U8"));
        assert_eq!(s.events().len(), 1);
        // Replacing the PLA alone and powering up again kills the new one.
        s.set_power(false);
        s.replace("U8").unwrap();
        s.set_power(true);
        s.settle();
        assert!(s.is_dead("U8"));
        // Fix the supply first, then the PLA.
        s.set_power(false);
        s.replace("PSU").unwrap();
        s.replace("U8").unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    fn with_diag(faults: Vec<Fault>, frames: u64) -> Simulation {
        let mut s = Simulation::new(builtin::board("250469").unwrap(), faults);
        s.insert_cartridge(Cartridge::diagnostic()).unwrap();
        s.set_power(true);
        s.run(s.reset_cycles().unwrap_or(0) + frames * crate::machine::CYCLES_PER_FRAME);
        s
    }

    fn diag_row(s: &Simulation, r: usize) -> String {
        let text = s.machine().map(|m| m.screen_text()).unwrap_or_default();
        text.get(r).cloned().unwrap_or_default()
    }

    #[test]
    fn diag_cart_on_healthy_board() {
        let s = with_diag(vec![], 150);
        assert_eq!(s.screen(), Screen::Emulated);
        for r in 3..=9 {
            assert!(diag_row(&s, r).ends_with("OK"), "row {r}");
        }
        // Probe readings come from the running bus now.
        assert_eq!(s.probe_logic("U8", 50).unwrap(), LogicLevel::Pulsing); // /ROMH
        assert_eq!(s.probe_logic("U4", 22).unwrap(), LogicLevel::High); // KERNAL unused
        assert_eq!(s.probe_logic("U6", 7).unwrap(), LogicLevel::Pulsing); // A0
        assert_eq!(s.probe_logic("U6", 38).unwrap(), LogicLevel::Pulsing); // R/W
        assert!(s.frame().is_some());
    }

    #[test]
    fn diag_cart_needs_power_off_to_plug() {
        let mut s = sim(vec![]);
        assert!(s.insert_cartridge(Cartridge::diagnostic()).is_err());
        s.set_power(false);
        s.insert_cartridge(Cartridge::diagnostic()).unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.screen(), Screen::Emulated);
        s.set_power(false);
        s.remove_cartridge().unwrap();
        s.set_power(true);
        s.settle();
        assert!(s.cartridge().is_none());
        assert_eq!(s.screen(), Screen::Ready);
    }

    #[test]
    fn stuck_dram_bit_from_the_board_flashes_bit_7() {
        // U11 pin 17 = DQ4 = D7 on the Rev B schematic.
        let fault = Fault::StuckPin {
            component: "U11".into(),
            pin: 17,
            level: PinLevel::Low,
        };
        assert_eq!(sim(vec![fault.clone()]).screen(), Screen::Black);
        let s = with_diag(vec![fault], 5);
        let w = s.wiring();
        assert_eq!(w.dram.len(), 2);
        assert_eq!((w.dram[1].mask, w.dram[1].stuck_mask), (0xF0, 0x80));
        let m = s.machine().unwrap();
        assert!(m.screen_text().is_empty(), "display off while flashing");
    }

    #[test]
    fn dead_cia2_on_the_board_is_reported() {
        let s = with_diag(
            vec![Fault::Dead {
                component: "U2".into(),
            }],
            150,
        );
        assert!(diag_row(&s, 8).ends_with("OK"));
        assert!(diag_row(&s, 9).ends_with("BAD"));
    }

    #[test]
    fn stuck_colour_ram_pin_in_the_super_pla() {
        // U8 pin 20 = colour RAM data bit 2 (VIC-II D10).
        let s = with_diag(
            vec![Fault::StuckPin {
                component: "U8".into(),
                pin: 20,
                level: PinLevel::High,
            }],
            150,
        );
        assert!(
            diag_row(&s, 7).ends_with("BAD .....2.."),
            "{}",
            diag_row(&s, 7)
        );
        assert!(diag_row(&s, 6).ends_with("OK"));
    }

    #[test]
    fn dead_pla_with_diag_cart_still_floats_selects() {
        let s = with_diag(
            vec![Fault::Dead {
                component: "U8".into(),
            }],
            20,
        );
        assert_eq!(s.screen(), Screen::Emulated);
        assert_eq!(s.probe_logic("U8", 50).unwrap(), LogicLevel::Floating);
        assert_eq!(s.probe_logic("U8", 15).unwrap(), LogicLevel::Floating);
        assert_eq!(s.probe_logic("U6", 7).unwrap(), LogicLevel::Pulsing);
        assert!((0..25).all(|r| !diag_row(&s, r).contains("DIAGNOSTIC")));
    }

    fn tap(s: &mut Simulation, column: usize, row: usize) {
        s.set_key(column, row, true);
        s.run(5 * 19_656);
        s.set_key(column, row, false);
        s.run(5 * 19_656);
    }

    #[test]
    fn typing_echoes_on_the_tv() {
        let mut s = sim(vec![]);
        tap(&mut s, 3, 5); // H
        tap(&mut s, 4, 1); // I
        tap(&mut s, 1, 3); // 4
        assert!(
            kernal_text(&s)[6].starts_with("HI4"),
            "{:?}",
            kernal_text(&s)
        );
        // The typed line differs from the reference; the judgment stays.
        assert_eq!(s.screen(), Screen::Ready);
        tap(&mut s, 0, 0); // DEL
        assert!(
            kernal_text(&s)[6].trim_end() == "HI",
            "{:?}",
            kernal_text(&s)[6]
        );
    }

    /// Matrix position (column, row) of a character the monitor needs.
    fn key_of(c: char) -> (usize, usize) {
        match c {
            ' ' => (7, 4),
            '\n' => (0, 1),
            '0' => (4, 3),
            '1' => (7, 0),
            '2' => (7, 3),
            '3' => (1, 0),
            '4' => (1, 3),
            '5' => (2, 0),
            '6' => (2, 3),
            '7' => (3, 0),
            '8' => (3, 3),
            '9' => (4, 0),
            'A' => (1, 2),
            'B' => (3, 4),
            'C' => (2, 4),
            'D' => (2, 2),
            'E' => (1, 6),
            'F' => (2, 5),
            'M' => (4, 4),
            'W' => (1, 1),
            'X' => (2, 7),
            _ => panic!("no key for {c:?}"),
        }
    }

    fn type_line(s: &mut Simulation, text: &str) {
        for c in text.chars() {
            let (col, row) = key_of(c);
            tap(s, col, row);
        }
    }

    #[test]
    fn monitor_reads_and_writes_memory() {
        let mut s = sim(vec![]);
        type_line(&mut s, "W 0800 A5\n");
        let t = kernal_text(&s);
        assert!(t[7].starts_with(":0800 A5"), "{:?}", t);
        type_line(&mut s, "M 0400\n");
        let t = kernal_text(&s);
        // Screen RAM starts with the banner's first characters.
        assert!(t[9].starts_with(":0400 "), "{:?}", t);
        type_line(&mut s, "X\n");
        assert!(
            kernal_text(&s)[11].starts_with("?"),
            "{:?}",
            kernal_text(&s)
        );
    }

    #[test]
    fn input_area_scrolls_below_the_banner() {
        let mut s = sim(vec![]);
        let banner: Vec<String> = kernal_text(&s)[..6].to_vec();
        type_line(&mut s, "W 0800 A5\n");
        for _ in 0..10 {
            type_line(&mut s, "X\n");
        }
        let t = kernal_text(&s);
        assert_eq!(&t[..6], &banner[..], "{t:?}");
        assert!(
            !t.iter().any(|l| l.starts_with("W 0800")),
            "scrolled away: {t:?}"
        );
        assert!(t[23].starts_with("?") && t[22].starts_with("X"), "{t:?}");
        // The monitor still finds the command line after a scroll.
        type_line(&mut s, "M 0800\n");
        let t = kernal_text(&s);
        assert!(t[23].starts_with(":0800 A5"), "{t:?}");
        assert!(t[22].starts_with("M 0800"), "{t:?}");
    }

    #[test]
    fn stuck_cia_row_kills_keys() {
        let mut s = sim(vec![Fault::StuckPin {
            component: "U1".into(),
            pin: 13, // PB3: the keyboard row of 4, 6, 8, 0, -
            level: PinLevel::High,
        }]);
        tap(&mut s, 1, 3); // 4: dead
        tap(&mut s, 3, 5); // H: works
        assert!(kernal_text(&s)[6].starts_with("H"), "{:?}", kernal_text(&s));
    }

    #[test]
    fn shorted_sid_data_pin_holds_the_whole_bus() {
        let fault = || {
            vec![Fault::StuckPin {
                component: "U9".into(),
                pin: 18, // D3
                level: PinLevel::Low,
            }]
        };
        let s = sim(fault());
        assert_eq!(s.wiring().bus_data_stuck, (0x08, 0x00));
        assert_eq!(s.screen(), Screen::Black);
        // The probe finds D3 held low on every chip, its neighbours alive.
        assert_eq!(s.probe_logic("U6", 34).unwrap(), LogicLevel::Low);
        assert_eq!(s.probe_logic("U4", 15).unwrap(), LogicLevel::Low);
        assert_eq!(s.probe_logic("U6", 35).unwrap(), LogicLevel::Pulsing);
        // Even the diagnostic cartridge cannot run.
        let d = with_diag(fault(), 150);
        assert!(!diag_row(&d, 3).ends_with("OK"));
        // Without the SID the machine boots; with a new one it is healthy.
        let mut s = off(fault());
        s.remove("U9").unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.screen(), Screen::Ready);
        let mut s = off(fault());
        s.replace("U9").unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn stuck_char_rom_address_pin_swaps_letters() {
        let fault = || {
            vec![Fault::StuckPin {
                component: "U5".into(),
                pin: 5, // A3: odd/even character pairs alias
                level: PinLevel::High,
            }]
        };
        let s = sim(fault());
        assert_eq!(s.wiring().char_rom.line_mask, 1 << 3);
        // The machine runs fine, only the shapes come from the wrong place.
        assert!(kernal_text(&s).iter().any(|l| l.starts_with("READY.")));
        assert_eq!(s.screen(), Screen::Garbage);
        let mut s = off(fault());
        s.replace("U5").unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn stuck_kernal_address_pin_crashes_the_boot() {
        let s = sim(vec![Fault::StuckPin {
            component: "U4".into(),
            pin: 10, // A0
            level: PinLevel::Low,
        }]);
        assert_eq!(s.wiring().rom.line_mask, 1);
        assert_eq!(s.screen(), Screen::Black);
    }

    #[test]
    fn port_pin_fault_does_not_hold_the_data_bus() {
        let s = sim(vec![Fault::StuckPin {
            component: "U1".into(),
            pin: 13,
            level: PinLevel::High,
        }]);
        assert_eq!(s.wiring().bus_data_stuck, (0, 0));
        // An open data leg just stops the chip talking, nothing is held.
        let s = sim(vec![Fault::ColdJoint {
            component: "U2".into(),
            pin: 30,
        }]);
        assert_eq!(s.wiring().bus_data_stuck, (0, 0));
        assert_eq!(s.wiring().io_data_open, [0, 0, 0, 0x08]);
        assert_eq!(s.screen(), Screen::Ready);
        let d = with_diag(
            vec![Fault::ColdJoint {
                component: "U2".into(),
                pin: 30,
            }],
            150,
        );
        assert!(diag_row(&d, 9).ends_with("BAD"), "{}", diag_row(&d, 9));
        assert!(diag_row(&d, 8).ends_with("OK"));
    }

    #[test]
    fn cold_sid_data_leg_garbles_the_sound() {
        let cold = || {
            vec![Fault::ColdJoint {
                component: "U9".into(),
                pin: 18, // D3: the TEST bit of every voice control write
            }]
        };
        let s = sim(cold());
        assert_eq!(s.screen(), Screen::Ready);
        assert_eq!(s.audio(), Audio::Garbled);
        // The cartridge's C-E-G test really sounds different.
        let samples = |faults: Vec<Fault>| {
            let mut s = off(faults);
            s.insert_cartridge(Cartridge::diagnostic()).unwrap();
            s.set_power(true);
            let mut out = Vec::new();
            for _ in 0..10 {
                s.run(20 * crate::machine::CYCLES_PER_FRAME);
                out.extend(s.take_audio());
            }
            out
        };
        assert_ne!(samples(cold()), samples(vec![]));
        let d = with_diag(cold(), 150);
        assert!(diag_row(&d, 10).ends_with("BAD"), "{}", diag_row(&d, 10));
    }

    #[test]
    fn cold_vic_data_leg_garbles_the_picture_and_its_registers() {
        let cold = || {
            vec![Fault::ColdJoint {
                component: "U7".into(),
                pin: 4, // D3
            }]
        };
        let s = sim(cold());
        assert_eq!(s.wiring().io_data_open, [0x08, 0, 0, 0]);
        assert_ne!(s.screen(), Screen::Ready);
        // The diagnostic cartridge runs, but the VIC-II draws it garbled.
        let d = with_diag(cold(), 150);
        assert!(!diag_row(&d, 0).contains("DIAGNOSTIC"));
        let mut s = off(cold());
        s.reflow("U7", 4).unwrap();
        s.set_power(true);
        s.settle();
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn stuck_dram_address_pin_aliases_ram() {
        let s = sim(vec![Fault::StuckPin {
            component: "U10".into(),
            pin: 10, // A7
            level: PinLevel::Low,
        }]);
        let w = s.wiring();
        assert_eq!((w.dram[0].addr_mask, w.dram[0].addr_val), (0x80, 0x00));
        // Cells with A7 set alias onto those without: the RAM test stops
        // early and the screen shows doubled text.
        assert!(
            kernal_text(&s)
                .iter()
                .any(|l| l.contains("30721 BYTES FREE"))
        );
        assert_eq!(s.screen(), Screen::Garbage);
    }

    fn kernal_text(s: &Simulation) -> Vec<String> {
        s.machine().map(|m| m.screen_text()).unwrap_or_default()
    }

    #[test]
    fn open_kernal_boots_a_healthy_board() {
        let s = sim(vec![]);
        let text = kernal_text(&s);
        assert!(
            text.iter().any(|l| l.contains("38911 BYTES FREE")),
            "{text:#?}"
        );
        assert!(text.iter().any(|l| l == "READY."), "{text:#?}");
        // The KERNAL really runs from U4 now: its chip select pulses.
        assert_eq!(s.probe_logic("U4", 22).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.screen(), Screen::Ready);
    }

    #[test]
    fn screen_is_black_until_the_kernal_has_set_up_the_vic() {
        let mut s = Simulation::new(builtin::board("250469").unwrap(), vec![]);
        s.set_power(true);
        assert_eq!(s.screen(), Screen::Black);
        s.settle();
        assert_eq!(s.screen(), Screen::Ready);
    }

    #[test]
    fn stuck_rom_data_pin_crashes_the_boot() {
        // U4 pin 11 = data bit 0 of the 23128.
        let s = sim(vec![Fault::StuckPin {
            component: "U4".into(),
            pin: 11,
            level: PinLevel::High,
        }]);
        assert_ne!(s.screen(), Screen::Ready);
    }

    #[test]
    fn stuck_char_rom_pin_garbles_only_the_glyphs() {
        // U5 pin 9 = data bit 0 of the 2332: every glyph gets a stray column.
        let s = sim(vec![Fault::StuckPin {
            component: "U5".into(),
            pin: 9,
            level: PinLevel::High,
        }]);
        assert_eq!(s.screen(), Screen::Garbage);
        assert!(kernal_text(&s).iter().any(|l| l == "READY."));
    }

    #[test]
    fn unknown_pin_is_an_error() {
        let s = sim(vec![]);
        assert_eq!(
            s.measure_dc("U6", 99),
            Err(MeasureError::NoSuchPin("U6".into(), 99))
        );
        assert!(matches!(
            s.probe_logic("U99", 1),
            Err(MeasureError::NoSuchComponent(_))
        ));
    }

    #[test]
    fn power_on_reset_chain() {
        let ok = sim(vec![]);
        assert_eq!(ok.probe_logic("U6", 40).unwrap(), LogicLevel::High);
        assert_eq!(ok.probe_logic("U23", 6).unwrap(), LogicLevel::Low);

        // Dead Schmitt inverter: U22 sees floating (high) inputs and holds
        // /RES low, the CPU never runs.
        let s = sim(vec![Fault::Dead {
            component: "U23".into(),
        }]);
        assert_eq!(s.probe_logic("U23", 6).unwrap(), LogicLevel::Floating);
        assert_eq!(s.probe_logic("U6", 40).unwrap(), LogicLevel::Low);
        // Its clock goes through, but it fetches nothing.
        assert_eq!(s.probe_logic("U6", 39).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.probe_logic("U6", 7).unwrap(), LogicLevel::Floating);
        assert_eq!(s.screen(), Screen::Black);

        // Reset driver output stuck low: same symptom, U23 itself is fine.
        let s = sim(vec![Fault::StuckPin {
            component: "U22".into(),
            pin: 2,
            level: PinLevel::Low,
        }]);
        assert_eq!(s.probe_logic("U23", 6).unwrap(), LogicLevel::Low);
        assert_eq!(s.probe_logic("U6", 40).unwrap(), LogicLevel::Low);
        assert_eq!(s.screen(), Screen::Black);

        // Dead open-collector driver: the pull-up releases /RES.
        let s = sim(vec![Fault::Dead {
            component: "U22".into(),
        }]);
        assert_eq!(s.probe_logic("U6", 40).unwrap(), LogicLevel::High);
        // Only the serial bus, driven by the same chip, is gone.
        let no_disk = Symptoms {
            disk: false,
            ..Symptoms::HEALTHY
        };
        assert_eq!(s.symptoms(), no_disk);
    }

    fn dc(s: &Simulation, d: &str, pin: u8) -> f32 {
        s.measure_dc(d, pin).unwrap()
    }

    #[test]
    fn healthy_capacitors_keep_the_designed_rails() {
        let mut s = sim(vec![]);
        s.run(5_000_000); // C43 takes a few seconds for the last bit
        assert!(approx(dc(&s, "C63", 1), 11.38));
        assert!(approx(dc(&s, "C66", 1), 22.56));
        assert!(approx(dc(&s, "C43", 1), 5.05));
    }

    #[test]
    fn r17_c59_power_on_rc_settles_at_5v() {
        let s = sim(vec![]);
        assert!(approx(dc(&s, "C59", 1), 5.05));
        let s = sim(vec![Fault::Short {
            component: "C59".into(),
        }]);
        assert!(dc(&s, "C59", 1) < 0.1);
    }

    #[test]
    fn shorted_reservoir_c63_blows_the_fuse() {
        let s = sim(vec![Fault::Short {
            component: "C63".into(),
        }]);
        assert!(
            s.events()
                .iter()
                .any(|e| e == "F1 blew: short circuit through C63")
        );
        assert_eq!(dc(&s, "C63", 1), 0.0);
        assert_eq!(s.audio(), Audio::Silent);
        assert_eq!(s.screen(), Screen::Ready);
    }

    #[test]
    fn dried_c63_sags_9v_unreg_but_sid_survives() {
        let s = sim(vec![Fault::Dried {
            component: "C63".into(),
            remaining: 0.05,
        }]);
        // No filtering left: 2/pi of the 12.18 V peak.
        assert!(approx(dc(&s, "CR2", 1), 7.76));
        assert!(approx(dc(&s, "U9", 28), 9.0));
        assert_eq!(s.audio(), Audio::Ok);
    }

    #[test]
    fn shorted_c66_starves_the_sid_supply() {
        let s = sim(vec![Fault::Short {
            component: "C66".into(),
        }]);
        assert_eq!(dc(&s, "C66", 1), 0.0);
        assert_eq!(dc(&s, "U9", 28), 0.0);
        assert!(approx(dc(&s, "C63", 1), 11.38));
        assert!(s.events().is_empty(), "C45 limits the current: F1 holds");
        assert_eq!(s.audio(), Audio::Silent);
    }

    #[test]
    fn open_pump_capacitor_only_loses_the_margin() {
        let s = sim(vec![Fault::Open {
            component: "C45".into(),
        }]);
        assert!(approx(dc(&s, "C66", 1), 10.68));
        assert!(approx(dc(&s, "U9", 28), 9.0));
        assert_eq!(s.audio(), Audio::Ok);

        // Aged together with a dried C63 the regulator drops out.
        let s = sim(vec![
            Fault::Open {
                component: "C45".into(),
            },
            Fault::Dried {
                component: "C63".into(),
                remaining: 0.05,
            },
        ]);
        assert!(dc(&s, "U9", 28) < 7.0);
        assert_eq!(s.audio(), Audio::Silent);
    }

    #[test]
    fn leaky_c66_sags_the_pump() {
        let s = sim(vec![Fault::Leaky {
            component: "C66".into(),
            ohms: 100.0,
        }]);
        // 0.236 A out of 330 uF, recharged at 50 Hz: about 7.1 V average sag.
        assert!(approx(dc(&s, "C66", 1), 22.56 - 7.14));
        assert_eq!(s.audio(), Audio::Ok);
    }

    /// Seconds /RES stays low after the power comes on.
    fn reset_pulse(faults: Vec<Fault>) -> f64 {
        let mut s = off(faults);
        s.set_power(true);
        let mut ms = 0;
        while s.probe_logic("U6", 40).unwrap() == LogicLevel::Low && ms < 2000 {
            assert!(s.machine().is_none(), "the CPU waits for /RES");
            s.run(985);
            ms += 1;
        }
        f64::from(ms) / 1000.0
    }

    #[test]
    fn reset_is_low_first_and_then_settles() {
        // C43 220 uF over 3.3 k to 1.7 V: 0.3 s.
        let good = reset_pulse(vec![]);
        assert!((0.25..0.35).contains(&good), "{good} s");
        // Dried to a tenth: a tenth of the time.
        let dried = reset_pulse(vec![Fault::Dried {
            component: "C43".into(),
            remaining: 0.1,
        }]);
        assert!((0.02..0.05).contains(&dried), "{dried} s");
        // A little leakage: later.
        let leaky = reset_pulse(vec![Fault::Leaky {
            component: "C43".into(),
            ohms: 2_500.0,
        }]);
        assert!(leaky > good && leaky < 2.0, "{leaky} s");
        // Dead U23: never.
        assert_eq!(
            reset_pulse(vec![Fault::Dead {
                component: "U23".into()
            }]),
            2.0
        );
    }

    #[test]
    fn scope_keeps_the_power_on_reset() {
        let mut s = off(vec![]);
        s.set_power(true);
        // At once: the pin is low and the capacitor empty, the clock runs.
        assert!(dc(&s, "U6", 40) < 0.2 && dc(&s, "U23", 5) < 0.1);
        assert_eq!(s.probe_logic("U6", 39).unwrap(), LogicLevel::Pulsing);
        s.settle();
        assert!(dc(&s, "U23", 5) > 4.5);
        // One second across, long after: low, then high, no way back.
        let t = s.scope("U6", 40, 1.0, 100).unwrap();
        let rise = t.iter().position(|c| c.1 > 4.0).unwrap();
        assert!((38..=42).contains(&rise), "{rise}");
        assert!(t[..rise].iter().all(|c| c.1 < 0.5));
        assert!(t[rise + 1..].iter().all(|c| c.0 > 4.0));
        // The capacitor charges in a curve; U23 pin 6 is the inverse.
        let rc = s.scope("U23", 5, 1.0, 100).unwrap();
        assert!(rc.windows(2).all(|w| w[1].1 >= w[0].1));
        assert!((1.4..2.0).contains(&rc[rise].1), "{}", rc[rise].1);
        let n = s.scope("U23", 6, 1.0, 100).unwrap();
        assert!(n[rise - 5].0 > 4.0 && n[rise + 5].1 < 0.5);
        // A fast timebase shows the present: high.
        let fast = s.scope("U6", 40, 1e-3, 50).unwrap();
        assert!(fast.iter().all(|c| c.0 > 4.0));
    }

    #[test]
    fn reset_capacitor_faults() {
        // Shorted C43: U23 sees 0 V and keeps /RES low.
        let s = sim(vec![Fault::Short {
            component: "C43".into(),
        }]);
        assert_eq!(dc(&s, "U23", 5), 0.0);
        assert_eq!(s.probe_logic("U23", 6).unwrap(), LogicLevel::High);
        assert_eq!(s.probe_logic("U6", 40).unwrap(), LogicLevel::Low);
        assert_eq!(s.screen(), Screen::Black);

        // Leaky C43 (1 k) divides RP3 down below the Schmitt threshold.
        let s = sim(vec![Fault::Leaky {
            component: "C43".into(),
            ohms: 1000.0,
        }]);
        assert!(approx(dc(&s, "U23", 5), 1.17));
        assert_eq!(s.screen(), Screen::Black);

        // A slightly leaky (10 k) or dried C43 still releases reset.
        for f in [
            Fault::Leaky {
                component: "C43".into(),
                ohms: 10_000.0,
            },
            Fault::Dried {
                component: "C43".into(),
                remaining: 0.1,
            },
        ] {
            let s = sim(vec![f]);
            assert_eq!(s.probe_logic("U6", 40).unwrap(), LogicLevel::High);
            assert_eq!(s.screen(), Screen::Ready);
        }
    }

    /// The datasette (#139): PLAY pulls the sense line, the KERNAL switches
    /// the motor on, the tape's pulses reach /FLAG.
    #[test]
    fn the_tape_turns_when_play_is_down() {
        let play = |faults| {
            let mut s = sim(faults);
            s.set_power(true);
            s.settle();
            s.connect_deck(crate::disk_tools::tape());
            s.run(100_000);
            let idle = s.deck().unwrap().position();
            s.deck_mut().unwrap().set_play(true);
            s.run(2_100_000); // the probe remembers a while
            (s, idle)
        };
        let (mut s, idle) = play(vec![]);
        assert_eq!(idle, 0.0);
        assert!(s.deck().unwrap().turning());
        assert_eq!(s.tape_motor(), TapeMotor::Ok);
        assert!(dc(&s, "Q1", 1) > 5.0, "the motor has its supply");
        assert_eq!(s.probe_logic("CN3", 6).unwrap(), LogicLevel::Low);
        assert_eq!(s.probe_logic("CN3", 4).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.probe_logic("U6", 24).unwrap(), LogicLevel::Low);
        assert_eq!(s.screen(), Screen::Ready);
        s.deck_mut().unwrap().set_play(false);
        s.run(100_000);
        assert_eq!(dc(&s, "Q1", 1), 0.0, "STOP: the motor is off again");
        s.set_power(false);
        assert!(!s.deck().unwrap().turning(), "it survives the power switch");
        // No motor supply: the key goes down, nothing moves.
        let open = |c: &str| {
            vec![Fault::Open {
                component: c.into(),
            }]
        };
        let (s, _) = play(open("Q1"));
        assert_eq!(s.deck().unwrap().position(), 0.0);
        // The motor that never stops still needs PLAY to move the tape.
        let (s, idle) = play(open("Q2"));
        assert!(idle == 0.0 && s.deck().unwrap().turning());
        assert_eq!(s.tape_motor(), TapeMotor::AlwaysOn);
    }

    #[test]
    fn a_joystick_pulls_its_port_lines() {
        let up = |faults: Vec<Fault>, port: u8, pin: (&str, u8)| {
            let mut s = sim(faults);
            s.set_power(true);
            s.settle();
            s.set_joystick(port, 0b10001); // up and fire
            s.run(2_100_000);
            let held = s.probe_logic(pin.0, pin.1).unwrap();
            s.set_joystick(port, 0);
            s.run(2_100_000);
            (held, s.probe_logic(pin.0, pin.1).unwrap())
        };
        // Port 1: nobody else pulls the rows of the keyboard.
        assert_eq!(
            up(vec![], 1, ("CN9", 6)),
            (LogicLevel::Low, LogicLevel::High)
        );
        assert_eq!(
            up(vec![], 1, ("CN9", 1)),
            (LogicLevel::Low, LogicLevel::High)
        );
        assert_eq!(up(vec![], 1, ("CN9", 2)).0, LogicLevel::High);
        // Port 2 shares its lines with the keyboard scan.
        assert_eq!(
            up(vec![], 2, ("CN8", 6)),
            (LogicLevel::Low, LogicLevel::Pulsing)
        );
        // Without ground at the plug the switches do nothing.
        let lost = vec![Fault::ColdJoint {
            component: "CN9".into(),
            pin: 8,
        }];
        assert_eq!(up(lost, 1, ("CN9", 6)).0, LogicLevel::High);
    }

    #[test]
    fn cassette_motor_is_off_until_q2_fails() {
        let s = sim(vec![]);
        // P5 high: Q2 holds Q1's base at ground, motor pin dead.
        assert_eq!(s.probe_logic("U6", 24).unwrap(), LogicLevel::High);
        assert_eq!(dc(&s, "CR1", 1), 0.0);
        assert_eq!(dc(&s, "Q1", 1), 0.0);
        // Open Q2: the zener sets the base, the motor runs all the time.
        let s = sim(vec![Fault::Open {
            component: "Q2".into(),
        }]);
        assert!(approx(dc(&s, "CR1", 1), 6.8));
        assert!(approx(dc(&s, "Q1", 1), 6.15));
        // Open CR1 as well: the base follows 9V UNREG through R1.
        let s = sim(vec![
            Fault::Open {
                component: "Q2".into(),
            },
            Fault::Open {
                component: "CR1".into(),
            },
        ]);
        assert!(dc(&s, "Q1", 1) > 10.0);
        // Dead CPU: P5 floats, Q2 off, motor runs.
        let s = sim(vec![Fault::Dead {
            component: "U6".into(),
        }]);
        assert!(approx(dc(&s, "Q1", 1), 6.15));
    }

    #[test]
    fn tod_clock_reaches_both_cias() {
        let s = sim(vec![]);
        assert_eq!(s.probe_logic("CR6", 1).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.probe_logic("U1", 19).unwrap(), LogicLevel::Pulsing);
        assert_eq!(s.probe_logic("U2", 19).unwrap(), LogicLevel::Pulsing);
        // Shorted filter cap: no TOD pulses, the inverter output sits high.
        let s = sim(vec![Fault::Short {
            component: "C44".into(),
        }]);
        assert_eq!(s.probe_logic("U23", 1).unwrap(), LogicLevel::Low);
        assert_eq!(s.probe_logic("U2", 19).unwrap(), LogicLevel::High);
        // Dead U23: TOD floats.
        let s = sim(vec![Fault::Dead {
            component: "U23".into(),
        }]);
        assert_eq!(s.probe_logic("U1", 19).unwrap(), LogicLevel::Floating);
    }

    #[test]
    fn super_pla_supply_pins() {
        let s = sim(vec![]);
        assert!(approx(dc(&s, "U8", 64), 5.05));
        assert_eq!(dc(&s, "U8", 16), 0.0);
        assert!(approx(dc(&s, "C58", 1), 5.05));
    }

    #[test]
    fn worn_power_switch_cuts_both_rails() {
        let s = sim(vec![]);
        assert!(approx(dc(&s, "SW1", 5), 5.05));
        assert!(approx(s.measure_ac("SW1", 2).unwrap(), 9.6));
        let s = sim(vec![Fault::Open {
            component: "SW1".into(),
        }]);
        assert!(approx(dc(&s, "SW1", 4), 5.05));
        assert_eq!(dc(&s, "SW1", 5), 0.0);
        assert_eq!(s.measure_ac("F1", 1).unwrap(), 0.0);
        assert_eq!(s.screen(), Screen::NoSignal);
    }

    #[test]
    fn sid_filter_caps_reach_the_synth_and_the_symptoms() {
        let s = sim(vec![]);
        assert_eq!(s.sid_filter_caps(), [FilterCap::NOMINAL; 2]);
        assert_eq!(s.wiring().sid_filter, [FilterCap::NOMINAL; 2]);
        let s = sim(vec![Fault::Open {
            component: "C71".into(),
        }]);
        assert_eq!(s.sid_filter_caps()[1], FilterCap::STRAY);
        assert_eq!(s.audio(), Audio::FilterFault);
        assert_eq!(s.screen(), Screen::Ready);
        let s = sim(vec![Fault::Short {
            component: "C70".into(),
        }]);
        assert_eq!(s.sid_filter_caps()[0], FilterCap::Shorted);
        assert_eq!(s.audio(), Audio::FilterFault);
        // A cold joint on the SID's CAP2B pin disconnects C71 too.
        let s = sim(vec![Fault::ColdJoint {
            component: "U9".into(),
            pin: 4,
        }]);
        assert_eq!(s.sid_filter_caps()[1], FilterCap::STRAY);
        // Slightly low (within 30 %) still sounds right.
        let s = sim(vec![Fault::Dried {
            component: "C70".into(),
            remaining: 0.8,
        }]);
        assert_eq!(s.audio(), Audio::Ok);
        // No sound at all wins over a bad filter.
        let s = sim(vec![
            Fault::Open {
                component: "C71".into(),
            },
            Fault::Dead {
                component: "U9".into(),
            },
        ]);
        assert_eq!(s.audio(), Audio::Silent);
    }

    #[test]
    fn the_keyboard_has_faults_of_its_own() {
        use crate::builtin;
        let mut s = builtin::case("020_space_bar").unwrap().start().unwrap();
        s.set_power(true);
        s.settle();
        assert!(!s.key_works(7, 4) && s.key_works(7, 1), "only SPACE");
        assert!(!s.keyboard_ok());
        assert!(s.clean_keyboard().is_err(), "machine is on");
        s.set_power(false);
        assert_eq!(s.clean_keyboard(), Ok(1));
        s.set_power(true);
        s.settle();
        assert!(s.keyboard_ok());

        let mut s = builtin::case("021_keyboard_wire").unwrap().start().unwrap();
        let dead = (0..64).filter(|k| !s.key_works(k / 8, k % 8));
        assert_eq!(dead.collect::<Vec<_>>(), (8..16).collect::<Vec<_>>());
        // Plugging it out and in does not mend the wire, solder does.
        s.remove("KB1").unwrap();
        assert!(!s.key_works(0, 1), "nothing works unplugged");
        let same = Install {
            new_part: false,
            fit_socket: false,
        };
        s.install("KB1", same).unwrap();
        assert!(s.key_works(0, 1) && !s.key_works(1, 1));
        assert_eq!(s.reflow("KB1", 19), Ok(true));
        assert!(s.key_works(1, 1));
        s.set_harness(true).unwrap();
        assert!(!s.key_works(1, 1), "the harness is in its place");
    }
}
