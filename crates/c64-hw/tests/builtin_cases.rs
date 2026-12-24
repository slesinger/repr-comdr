use c64_hw::case::evaluate;
use c64_hw::{CaseOutcome, Symptoms, builtin};

#[test]
fn every_builtin_case_is_broken_and_fixable() {
    let cases = builtin::cases();
    assert!(!cases.is_empty());
    // Every case boots two machines several times: share them out.
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get());
    std::thread::scope(|s| {
        for part in cases.chunks(cases.len().div_ceil(workers)) {
            s.spawn(|| part.iter().for_each(broken_and_fixable));
        }
    });
}

fn broken_and_fixable(case: &c64_hw::Case) {
    let mut sim = case
        .start()
        .unwrap_or_else(|| panic!("{}: unknown board", case.id));
    for f in &case.faults {
        assert!(
            sim.board().component(f.component()).is_some(),
            "{}: fault on unknown component {}",
            case.id,
            f.component()
        );
    }
    sim.set_power(true);
    assert_ne!(
        sim.symptoms(),
        Symptoms::HEALTHY,
        "{}: case must start broken",
        case.id
    );
    assert_ne!(evaluate(&sim), CaseOutcome::Fixed);

    sim.set_power(false);
    sim.set_lid(true).unwrap();
    for f in case.faults.clone() {
        match f {
            // Copper on the board: a wire bridge, not a new part.
            c64_hw::fault::Fault::OpenTrace { component, pin } => {
                assert_eq!(sim.bridge(&component, pin), Ok(true), "{}", case.id);
            }
            // Fresh solder is enough, also on a connector.
            c64_hw::fault::Fault::ColdJoint { component, pin }
                if component.starts_with("CN") || component == "M1" =>
            {
                assert_eq!(sim.reflow(&component, pin), Ok(true), "{}", case.id);
            }
            // Contact cleaner, on a connector or in a socket.
            c64_hw::fault::Fault::DirtyContact { component, .. } => {
                assert!(sim.clean_contacts(&component).is_ok(), "{}", case.id);
            }
            f => sim.replace(f.component()).unwrap(),
        }
    }
    assert_eq!(
        evaluate(&sim),
        CaseOutcome::Fixed,
        "{}: replacing faulty parts must fix it",
        case.id
    );
}

#[test]
fn every_component_cites_a_source() {
    // Board::from_toml already rejects unknown source keys and "verified"
    // entries with fewer than two sources; here: nothing comes from nowhere.
    let b = builtin::board("250469").unwrap();
    for c in &b.components {
        assert!(!c.sources.is_empty(), "{} has no source", c.designator);
    }
}

#[test]
fn every_case_cites_a_source() {
    for case in builtin::cases() {
        assert!(!case.sources.is_empty(), "{} has no source", case.id);
    }
}

#[test]
fn every_builtin_case_has_a_named_difficulty() {
    for case in builtin::cases() {
        assert!(
            c64_hw::case::difficulty_name(case.difficulty).is_some(),
            "{}: difficulty {} out of range",
            case.id,
            case.difficulty
        );
    }
}

#[test]
fn random_job_pool_falls_back_to_nearest_level() {
    use c64_hw::case::{DIFFICULTY_NAMES, ids_for_difficulty};
    let cases = builtin::cases();
    for level in 1..=DIFFICULTY_NAMES.len() as u8 {
        let ids = ids_for_difficulty(&cases, level);
        assert!(!ids.is_empty(), "level {level}: empty pool");
        let picked = builtin::case(&ids[0]).unwrap().difficulty;
        let exact = cases.iter().any(|c| c.difficulty == level);
        let lower_exists = cases.iter().any(|c| c.difficulty < level);
        if exact {
            assert!(
                ids.iter()
                    .all(|id| builtin::case(id).unwrap().difficulty == level)
            );
        } else if lower_exists {
            assert!(picked < level, "level {level}: should fall back down");
        } else {
            assert!(picked > level);
        }
    }
    assert!(ids_for_difficulty(&[], 3).is_empty());
}

#[test]
fn unreadable_markings_name_real_parts() {
    let b = builtin::board("250469").unwrap();
    for case in builtin::cases() {
        for d in &case.unreadable {
            assert!(
                b.component(d).is_some(),
                "{}: unreadable {d} not on the board",
                case.id
            );
        }
    }
}

#[test]
fn hardest_levels_have_several_faults_at_once() {
    for case in builtin::cases().iter().filter(|c| c.difficulty == 5) {
        assert!(
            case.faults.len() >= 2,
            "{}: a Wizard job needs several faults",
            case.id
        );
    }
    assert!(
        builtin::cases().iter().any(|c| c.difficulty == 5),
        "no Wizard job"
    );
}

#[test]
fn multi_fault_cases_show_every_fault() {
    use c64_hw::sim::{Audio, Screen};
    for (id, screen) in [
        ("009_nephew_repair", Screen::Garbage),
        ("010_flood_damage", Screen::Black),
    ] {
        let mut sim = builtin::case(id).unwrap().start().unwrap();
        sim.set_power(true);
        sim.settle();
        let s = sim.symptoms();
        assert_eq!((s.screen, s.audio), (screen, Audio::Silent), "{id}");
    }
}

#[test]
fn a_new_fuse_blows_until_the_short_behind_it_is_gone() {
    let mut sim = builtin::case("019_fuse_blows_again")
        .unwrap()
        .start()
        .unwrap();
    assert!(sim.is_blown_fuse("F1"));
    sim.replace("F1").unwrap();
    assert!(!sim.is_blown_fuse("F1"));
    assert_ne!(evaluate(&sim), CaseOutcome::Fixed);
    sim.set_power(true);
    assert!(sim.is_blown_fuse("F1"), "C63 still shorted");
    sim.set_power(false);
    assert!(sim.measure_ohms_to_gnd("C63", 1).unwrap().unwrap() < 1.0);
    sim.replace("C63").unwrap();
    sim.replace("F1").unwrap();
    sim.set_power(true);
    assert!(!sim.is_blown_fuse("F1"));
    sim.set_power(false);
    assert_eq!(evaluate(&sim), CaseOutcome::Fixed);
}
