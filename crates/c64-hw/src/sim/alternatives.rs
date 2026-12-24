//! Fitting the parts of [`crate::alternatives`] and what they change.

use super::*;
use crate::alternatives::{self, Alternative, ORIGINAL};
use crate::machine::PALETTE;
use crate::sid::Model;

/// Colours of the HDMI output: cleaner and stronger than over composite.
/// Made up, the real part lets its owner choose them.
const HDMI_PALETTE: [[u8; 3]; 16] = [
    [0x00, 0x00, 0x00],
    [0xFF, 0xFF, 0xFF],
    [0xA0, 0x24, 0x28],
    [0x58, 0xD8, 0xE0],
    [0xA8, 0x38, 0xB8],
    [0x40, 0xB8, 0x40],
    [0x28, 0x28, 0xC0],
    [0xF0, 0xF0, 0x60],
    [0xB0, 0x60, 0x18],
    [0x68, 0x40, 0x00],
    [0xE0, 0x70, 0x70],
    [0x48, 0x48, 0x48],
    [0x80, 0x80, 0x80],
    [0x98, 0xFF, 0x90],
    [0x70, 0x78, 0xFF],
    [0xB8, 0xB8, 0xB8],
];

impl Simulation {
    /// The alternative part in this place, if there is one.
    pub fn alternative(&self, designator: &str) -> Option<&'static Alternative> {
        alternatives::by_id(self.alternatives.get(designator)?)
    }

    fn has_alternative(&self, designator: &str, id: &str) -> bool {
        self.alternatives.get(designator).is_some_and(|a| a == id)
    }

    /// Put an alternative part (or a new original, [`ORIGINAL`]) into the
    /// place of `designator`; what is there now comes out first.
    pub fn fit_alternative(&mut self, designator: &str, id: &str) -> Result<(), String> {
        if self.powered {
            return Err("switch the machine off before swapping parts".into());
        }
        let name = if id == ORIGINAL {
            "original part"
        } else {
            alternatives::for_part(designator)
                .find(|a| a.id == id)
                .ok_or_else(|| format!("no {id} for {designator}"))?
                .name
        };
        if designator == "M1" {
            // The can goes with everything in it, and its legs get new solder.
            let of_can = |d: &str| d == "M1" || d.starts_with("M1-");
            self.faults
                .retain(|f| !of_can(f.component()) || f.in_board());
            self.removed.retain(|d| !of_can(d));
            self.lid_off = false;
        } else {
            if !self.is_removed(designator) {
                self.remove(designator)?;
            }
            self.install(
                designator,
                Install {
                    new_part: true,
                    fit_socket: false,
                },
            )?;
        }
        self.alternatives.remove(designator);
        if id != ORIGINAL {
            self.alternatives.insert(designator.into(), id.into());
        }
        self.events.push(format!("{name} fitted as {designator}"));
        Ok(())
    }

    pub(crate) fn keep_alternatives_of(&mut self, other: &Simulation) {
        self.alternatives = other.alternatives.clone();
    }

    /// Faults left on the board, without those in parts that an alternative
    /// has made useless: nobody will ever notice them again.
    pub(crate) fn faults_that_matter(&self) -> usize {
        let useless = |d: &str| {
            self.sid_filters_itself() && matches!(d, "C70" | "C71")
                || self.on_hdmi() && d.starts_with("M1-")
        };
        self.faults
            .iter()
            .filter(|f| !useless(f.component()))
            .count()
    }

    /// The SID has no use for the filter capacitors on the board.
    pub(super) fn sid_filters_itself(&self) -> bool {
        self.has_alternative("U9", "armsid") || self.has_alternative("U9", "swinsid")
    }

    pub(super) fn sid_model(&self) -> Model {
        match self.alternatives.get("U9").map(String::as_str) {
            Some("6581") => Model::Mos6581,
            Some("swinsid") => Model::WriteOnly,
            _ => Model::Mos8580,
        }
    }

    /// The TV hangs on the HDMI socket of the VIC-II's replacement.
    pub(super) fn on_hdmi(&self) -> bool {
        self.has_alternative("U7", "kawari")
    }

    /// The board's ROMs with the KERNAL that is in U4 now.
    pub(super) fn fitted_firmware(&self) -> Arc<Firmware> {
        if self.has_alternative("U4", "eprom") {
            Arc::new(self.firmware.night())
        } else {
            self.firmware.clone()
        }
    }

    pub(super) fn hdmi_colours(frame: &mut Frame) {
        for p in frame.rgba.chunks_exact_mut(4) {
            if let Some(i) = PALETTE.iter().position(|c| c[..] == p[..3]) {
                p[..3].copy_from_slice(&HDMI_PALETTE[i]);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin;

    fn board(faults: Vec<Fault>) -> Simulation {
        Simulation::new(builtin::board("250469").unwrap(), faults)
    }

    fn open(d: &str) -> Fault {
        Fault::Open {
            component: d.into(),
        }
    }

    fn on(mut s: Simulation) -> Simulation {
        s.set_power(true);
        s.settle();
        s
    }

    #[test]
    fn a_healthy_machine_stays_healthy_with_every_alternative() {
        let b = builtin::board("250469").unwrap();
        for a in alternatives::ALL {
            assert!(b.component(a.designator).is_some(), "{}", a.id);
            assert!(a.source.starts_with("https://"), "{}", a.id);
            let mut s = board(vec![]);
            s.fit_alternative(a.designator, a.id).unwrap();
            assert_eq!(s.alternative(a.designator), Some(a));
            let mut s = on(s);
            assert_eq!(s.symptoms(), Symptoms::HEALTHY, "{}", a.id);
            assert!(s.fit_alternative(a.designator, ORIGINAL).is_err(), "live");
            s.set_power(false);
            s.fit_alternative(a.designator, ORIGINAL).unwrap();
            assert_eq!(s.alternative(a.designator), None);
        }
        assert!(board(vec![]).fit_alternative("U1", "armsid").is_err());
    }

    #[test]
    fn an_alternative_replaces_the_bad_part_and_goes_when_an_original_comes() {
        let mut s = board(vec![Fault::Dead {
            component: "U9".into(),
        }]);
        s.fit_alternative("U9", "swinsid").unwrap();
        assert!(s.faults().is_empty());
        // Out and in again it is still the same part.
        s.remove("U9").unwrap();
        s.install("U9", Install::default()).unwrap();
        assert!(s.alternative("U9").is_some());
        s.replace("U9").unwrap();
        assert!(s.alternative("U9").is_none());
    }

    #[test]
    fn a_digital_sid_does_not_care_about_the_filter_capacitors() {
        assert_eq!(on(board(vec![open("C71")])).audio(), Audio::FilterFault);
        let mut s = board(vec![open("C71")]);
        s.fit_alternative("U9", "armsid").unwrap();
        assert_eq!(on(s).audio(), Audio::Ok);
        let mut s = board(vec![open("C71")]);
        s.fit_alternative("U9", "6581").unwrap();
        assert_eq!(on(s).audio(), Audio::FilterFault);
    }

    #[test]
    fn hdmi_goes_past_the_modulator() {
        let mut s = board(vec![open("M1-Q2")]);
        s.fit_alternative("U7", "kawari").unwrap();
        let s = on(s);
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
        assert_ne!(s.tv_frame(), s.frame(), "its own colours");
        // The old way out is as dead as before.
        assert_eq!(s.probe_logic("CN5", 1), Ok(LogicLevel::Low));
    }

    #[test]
    fn going_around_a_fault_counts_as_a_repair() {
        use crate::case::{CaseOutcome, evaluate};
        for (fault, d, id) in [("C71", "U9", "armsid"), ("M1-C6", "U7", "kawari")] {
            let mut s = board(vec![open(fault)]);
            assert_ne!(evaluate(&s), CaseOutcome::Fixed);
            s.fit_alternative(d, id).unwrap();
            assert_eq!(evaluate(&s), CaseOutcome::Fixed, "{id}");
        }
        let mut s = board(vec![open("C71")]);
        s.fit_alternative("U7", "kawari").unwrap();
        assert_ne!(evaluate(&s), CaseOutcome::Fixed, "not that one");
    }

    #[test]
    fn the_av_board_takes_the_whole_can_away() {
        let mut s = board(vec![open("M1-C6")]);
        s.set_lid(true).unwrap();
        s.remove("M1-Q1").unwrap();
        s.fit_alternative("M1", "av_board").unwrap();
        assert!(s.set_lid(true).is_err());
        assert!(s.remove("M1-Q1").is_err());
        assert_eq!(on(s).symptoms(), Symptoms::HEALTHY);
    }

    #[test]
    fn the_night_kernal_is_green_on_black() {
        let mut s = board(vec![]);
        s.fit_alternative("U4", "eprom").unwrap();
        let s = on(s);
        let m = s.machine().unwrap();
        assert_eq!((m.border_color() & 15, m.vic_reg(0x21) & 15), (0, 0));
        assert_eq!(m.color_ram(41) & 15, 13);
        assert_eq!(s.screen(), Screen::Ready);
    }
}
