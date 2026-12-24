//! The stories of cases 022-069 against the simulation: the machine shows
//! what the customer says, and the measurements Petr sends the player to
//! point where he says they do.

use c64_hw::cartridge::Cartridge;
use c64_hw::sim::MeasureError;
use c64_hw::{Audio, LogicLevel, Screen, Simulation, TapeMotor, builtin};

use Audio::{Garbled, Ok as Sound, Silent};
use LogicLevel::{Floating, High, Low, Pulsing};
use Screen::{Black, Garbage, NoSignal, Ready};
use TapeMotor::{AlwaysOn, Dead as NoMotor, Ok as Motor};

fn off(id: &str) -> Simulation {
    builtin::cases()
        .into_iter()
        .find(|c| c.id.starts_with(id))
        .unwrap()
        .start()
        .unwrap()
}

fn on(id: &str) -> Simulation {
    let mut s = off(id);
    s.set_power(true);
    s.settle();
    s
}

fn shows(cases: &[(&str, bool, Screen, Audio)]) {
    for (id, led, screen, audio) in cases {
        let s = on(id).symptoms();
        assert_eq!(
            (s.power_led, s.screen, s.audio),
            (*led, *screen, *audio),
            "{id}"
        );
    }
}

#[test]
fn machines_that_do_not_start() {
    shows(&[
        ("022", false, NoSignal, Silent),
        ("023", false, NoSignal, Silent),
        ("025", true, Black, Silent),
        ("026", true, NoSignal, Silent),
        ("027", true, NoSignal, Silent),
        ("029", true, Black, Silent),
        ("030", true, Black, Silent),
        ("036", true, Black, Silent),
        ("040", true, Black, Silent),
        ("041", true, Black, Silent),
    ]);
}

#[test]
fn more_machines_that_do_not_start() {
    shows(&[
        ("045", true, Black, Silent),
        ("046", true, Black, Silent),
        ("053", true, Black, Silent),
        ("055", false, NoSignal, Silent),
        ("056", false, NoSignal, Silent),
        ("058", true, Black, Silent),
        ("059", true, Black, Silent),
        ("060", true, Black, Silent),
        ("065", true, Black, Silent),
        ("034", true, Garbage, Silent),
        ("054", true, Garbage, Sound),
    ]);
}

#[test]
fn machines_that_start_with_something_missing() {
    // id, sound, keyboard, disk, tape
    for (id, audio, keyboard, disk, tape) in [
        ("024", Sound, false, true, Motor),
        ("028", Silent, true, true, Motor),
        ("032", Silent, true, false, Motor),
        ("033", Sound, true, false, Motor),
        ("035", Sound, false, true, Motor),
        ("037", Silent, true, true, Motor),
        ("038", Silent, true, true, Motor),
        ("039", Silent, true, true, NoMotor),
        ("042", Silent, true, true, Motor),
        ("043", Sound, false, true, Motor),
        ("044", Garbled, true, true, Motor),
        ("047", Sound, true, false, Motor),
        ("048", Sound, true, false, Motor),
        ("049", Sound, true, true, AlwaysOn),
        ("050", Sound, true, true, NoMotor),
        ("051", Sound, true, true, NoMotor),
        ("052", Silent, true, true, Motor),
        ("057", Silent, true, false, NoMotor),
        ("061", Silent, true, true, Motor),
        ("062", Sound, false, true, Motor),
        ("063", Sound, true, true, NoMotor),
        ("064", Silent, true, true, NoMotor),
    ] {
        let s = on(id).symptoms();
        assert_eq!(s.screen, Ready, "{id}");
        assert_eq!(
            (s.audio, s.keyboard, s.disk, s.tape),
            (audio, keyboard, disk, tape),
            "{id}"
        );
    }
}

#[test]
fn voltages_lead_to_the_fault() {
    for (id, part, pin, volts) in [
        ("022", "SW1", 4, 5.05),
        ("022", "SW1", 5, 0.0),
        ("023", "CN7", 4, 0.0),
        ("028", "U9", 28, 9.0),
        ("036", "CN7", 4, 6.35),
        ("037", "Q5", 2, 22.6),
        ("037", "Q5", 3, 0.0),
        ("038", "Q5", 2, 22.6),
        ("038", "Q5", 3, 9.6),
        ("038", "Q5", 1, 0.0),
        ("040", "U23", 5, 1.08),
        ("042", "Q5", 1, 9.0),
        ("042", "U9", 28, 1.42),
        ("049", "Q1", 1, 6.15),
        ("049", "Q2", 2, 6.8),
        ("050", "Q1", 2, 11.4),
        ("055", "CN7", 4, 0.45),
        ("059", "CN7", 4, 7.1),
        ("060", "U10", 9, 1.42),
    ] {
        let v = on(id).measure_dc(part, pin).unwrap();
        assert!((v - volts).abs() < 0.12, "{id} {part} pin {pin}: {v}");
    }
}

#[test]
fn logic_levels_lead_to_the_fault() {
    for (id, part, pin, level) in [
        ("025", "U6", 40, High),
        ("025", "U6", 1, Pulsing),
        ("025", "U6", 39, Low),
        ("026", "U7", 22, Pulsing),
        ("026", "U6", 1, Low),
        ("027", "U7", 21, Low),
        ("027", "U7", 22, Low),
        ("028", "U9", 27, Floating),
        ("036", "U5", 20, Floating),
        ("040", "U6", 40, Low),
        ("040", "U23", 6, High),
        ("041", "U6", 40, Low),
        ("041", "U22", 1, Low),
        ("041", "U22", 2, Low),
        ("043", "U1", 12, Low),
        ("045", "U6", 20, Low),
        ("045", "U6", 19, Pulsing),
        ("046", "U4", 22, Pulsing),
        ("048", "CN4", 5, Low),
        ("049", "Q2", 3, High),
        ("052", "U9", 27, Pulsing),
        ("052", "Q3", 3, Floating),
        ("053", "U6", 35, Low),
        ("053", "U6", 34, Pulsing),
    ] {
        assert_eq!(
            on(id).probe_logic(part, pin),
            Ok(level),
            "{id} {part} pin {pin}"
        );
    }
    // 048: CLK beside it is free.
    assert_ne!(on("048").probe_logic("CN4", 4), Ok(Low));
}

#[test]
fn ohms_and_junctions_lead_to_the_fault() {
    let open = |id: &str, a: (&str, u8), b: (&str, u8)| {
        assert_eq!(off(id).measure_ohms(a, b), Ok(None), "{id} {a:?} {b:?}");
    };
    open("035", ("U1", 11), ("CN1", 11));
    open("047", ("CN4", 5), ("U2", 9));
    open("052", ("R9", 1), ("R9", 2));
    open("057", ("CN4", 5), ("U2", 9));
    open("060", ("U4", 24), ("U6", 16));
    let short = |id: &str, part: &str, pin: u8| {
        let r = off(id).measure_ohms_to_gnd(part, pin).unwrap();
        assert!(r.is_some_and(|r| r < 1.0), "{id} {part} pin {pin}: {r:?}");
    };
    short("037", "Q5", 3);
    short("039", "F1", 2);
    short("051", "Q1", 3);
    short("055", "CN7", 4);
    // 039: a shorted C63 alone would leave the AC side open (case 019).
    assert_eq!(off("019").measure_ohms_to_gnd("F1", 2), Ok(None));
    let s = off("050");
    assert_eq!(s.measure_diode(("Q1", 3), ("Q1", 1)), Ok(None));
    // 051: with the zener out the short is gone, with Q2 out it stays.
    let mut s = off("051");
    s.remove("Q2").unwrap();
    assert!(s.measure_ohms_to_gnd("Q1", 3).unwrap().unwrap() < 1.0);
    s.remove("CR1").unwrap();
    assert_ne!(
        s.measure_ohms_to_gnd("Q1", 3).map(|r| r.map(|r| r < 1.0)),
        Ok::<_, MeasureError>(Some(true))
    );
}

/// Lines of the diagnostic cartridge that report something BAD.
fn cartridge_says(id: &str) -> Vec<String> {
    let mut s = off(id);
    s.insert_cartridge(Cartridge::diagnostic()).unwrap();
    s.set_harness(true).unwrap();
    s.set_power(true);
    s.run(200 * c64_hw::machine::CYCLES_PER_FRAME);
    let text = s.machine().unwrap().screen_text();
    assert!(text.iter().any(|l| l.contains("ZERO PAGE")), "{id}: runs");
    text.iter()
        .filter(|l| l.contains("BAD") && !l.contains("FLASHES"))
        .map(|l| l.trim().to_string())
        .collect()
}

#[test]
fn the_diagnostic_cartridge_names_the_chip() {
    for (id, line) in [
        ("028", "SID"),
        ("031", "CIA 1"),
        ("032", "CIA 2"),
        ("034", "COLOR RAM"),
        ("035", "KEYBOARD PORT"),
        ("043", "KEYBOARD PORT"),
        ("044", "SID"),
    ] {
        let bad = cartridge_says(id);
        assert!(bad.iter().any(|l| l.starts_with(line)), "{id}: {bad:?}");
    }
}

#[test]
fn the_diagnostic_cartridge_clears_the_rest() {
    for id in ["029", "033", "046", "048", "054"] {
        assert_eq!(cartridge_says(id), Vec::<String>::new(), "{id}");
    }
}

#[test]
fn dirty_contacts_come_clean() {
    // 061: the select is there on the board and missing on the leg.
    let s = on("061");
    assert_eq!(s.probe_logic("U9", 8), Ok(Floating));
    assert!(s.is_socketed("U9"));
    // Pulling the chip and putting the same one back wipes the contacts.
    let mut s = off("061");
    s.remove("U9").unwrap();
    s.install("U9", c64_hw::sim::Install::default()).unwrap();
    assert!(s.faults().is_empty());
    // A soldered chip has no contacts, a running machine gets no spray.
    assert!(off("061").clean_contacts("U6").is_err());
    assert!(on("061").clean_contacts("U9").is_err());
    // Neither solder nor a wire helps a contact.
    let mut s = off("062");
    assert_eq!(s.reflow("CN1", 14), Ok(false));
    assert_eq!(s.bridge("CN1", 14), Ok(false));
    assert!(!s.key_works(6, 7) && s.key_works(5, 7));
    assert!(s.inspect("CN1")[0].starts_with("pin 14"));
    assert_eq!(s.clean_contacts("CN1"), Ok(1));
    assert!(s.key_works(6, 7));
    // 063: the board's side of the dirty contact carries the signal.
    assert!(off("063").inspect("CN3")[1].starts_with("pin C"));
    // 064: no AC behind the plug, and none at the fuse.
    let s = on("064");
    assert!(s.measure_ac("F1", 1).unwrap() < 0.1 && s.measure_dc("CN7", 4).unwrap() > 4.9);
    assert!(!s.is_blown_fuse("F1"));
    // 065: one by one.
    let mut s = off("065");
    s.clean_contacts("U4").unwrap();
    s.set_power(true);
    s.settle();
    assert_eq!((s.screen(), s.audio(), s.disk_ok()), (Ready, Silent, false));
}

#[test]
fn a_blocked_keyboard_takes_no_key() {
    let mut s = on("043");
    let before = s.machine().unwrap().screen_text();
    s.set_key(1, 2, true); // A
    s.run(5 * c64_hw::machine::CYCLES_PER_FRAME);
    s.set_key(1, 2, false);
    s.run(5 * c64_hw::machine::CYCLES_PER_FRAME);
    assert_eq!(s.machine().unwrap().screen_text(), before);
}

#[test]
fn faults_hidden_behind_each_other_show_one_by_one() {
    // 056: switch, then the hot ROM, then the RAM.
    let mut s = off("056");
    s.replace("SW1").unwrap();
    s.set_power(true);
    assert!(!s.power_led());
    s.run(20 * 985_248);
    let hot = s.part_temperature_now_c("U4");
    assert!(hot > 90.0, "U4 at {hot} C");
    s.set_power(false);
    s.replace("U4").unwrap();
    s.set_power(true);
    s.settle();
    assert!(s.power_led());
    assert_eq!(s.screen(), Black);

    // 057: a new 7406 alone does not bring the drive back.
    let mut s = off("057");
    s.replace("F1").unwrap();
    s.replace("U22").unwrap();
    s.set_power(true);
    s.settle();
    assert_eq!((s.audio(), s.disk_ok()), (Sound, false));

    // 036: a new PLA dies again on the old power supply.
    let mut s = off("036");
    s.replace("U8").unwrap();
    s.set_power(true);
    s.settle();
    assert_eq!(s.screen(), Black);
}

#[test]
fn the_modulator_loses_the_picture_or_its_colour() {
    // 066: the machine plays, the VIC-II draws, the TV gets nothing.
    let s = on("066");
    assert_eq!((s.screen(), s.audio()), (Screen::NoSignal, Sound));
    assert_eq!(s.probe_logic("U7", 15), Ok(Pulsing));
    assert_eq!(
        s.probe_logic("M1", 5),
        Ok(Pulsing),
        "the colour is still mixed in"
    );
    assert_eq!(s.probe_logic("M1", 6), Ok(Low));
    // 067: grey on composite only; 068: everywhere; 069: at the can's leg.
    for (id, on_the_monitor) in [("067", true), ("068", false), ("069", false)] {
        let s = on(id);
        assert_eq!((s.screen(), s.symptoms().colour), (Ready, false), "{id}");
        let colour = s.probe_logic("CN5", 6) == Ok(Pulsing);
        assert_eq!(colour, on_the_monitor, "{id}");
    }
    let mut s = off("069");
    assert!(s.inspect("M1")[0].starts_with("pin 4"));
    assert_eq!(s.reflow("M1", 4), Ok(true));
    s.set_power(true);
    s.settle();
    assert!(s.symptoms().colour);
}
