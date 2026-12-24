//! The video amplifier in the can of the RF modulator (#133). The VIC-II's
//! luminance and colour pins cannot drive a cable: two emitter followers in
//! the can do, and a capacitor mixes the colour into the composite signal the
//! TV gets. The part values follow the modulator schematic 251696 of the
//! service manual; see the notes in the board file. The RF oscillator behind
//! it is not modelled: the TV is on the A/V socket.

use super::signals::COLOR_BIAS;
use super::*;

/// What is on a net of the amplifier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Point {
    /// The video signal, around its usual working point.
    Signal,
    /// Only a DC level, volts.
    Steady(f32),
}

use Point::*;

/// Working points with a signal, from the schematic's dividers.
const COLOR_BASE_V: f32 = 3.2;
const VBE: f32 = 0.65;

/// Everything downstream of the VIC-II, worked out in signal order.
#[derive(Debug, Clone, Copy)]
pub(super) struct Video {
    lum_base: Point,
    lum_emitter: Point,
    lum_filtered: Point,
    lum_out: Point,
    composite: Point,
    color_in: Point,
    color_base: Point,
    color_emitter: Point,
    color_out: Point,
    /// The composite signal has a usable picture with sync.
    picture: bool,
    /// The composite signal has the colour carrier.
    colour: bool,
}

impl Simulation {
    /// The lid of the modulator's can is off.
    pub fn lid_off(&self) -> bool {
        self.lid_off
    }

    /// Take the lid off the modulator or put it back.
    pub fn set_lid(&mut self, off: bool) -> Result<(), String> {
        if self.powered {
            return Err("switch the machine off before opening the modulator".into());
        }
        if self.alternative("M1").is_some() {
            return Err("there is no can any more".into());
        }
        self.lid_off = off;
        Ok(())
    }

    /// The part sits in a closed can: no hand or probe gets there.
    pub(super) fn covered(&self, designator: &str) -> bool {
        (!self.lid_off || self.alternative("M1").is_some())
            && self
                .board
                .component(designator)
                .is_some_and(|c| c.inside.is_some())
    }

    /// The part passes nothing on: open, missing or with a leg off its pad.
    fn mod_cut(&self, name: &str) -> bool {
        let d = format!("M1-{name}");
        self.board.component(&d).is_some()
            && (self.is_open(&d)
                || self
                    .faults
                    .iter()
                    .any(|f| f.component() == d && (1..=3).any(|p| f.cuts(&d, p))))
    }

    fn mod_short(&self, name: &str) -> bool {
        self.is_short(&format!("M1-{name}"))
    }

    pub(super) fn video_path(&self) -> Video {
        let vcc = if self.has_cold_joint("M1", 1) {
            0.0
        } else {
            self.rail("+5V")
        };
        let on = vcc > 4.0;
        let vic = self.vic_running();
        let after = |p: Point, cut: bool| if cut { Steady(0.0) } else { p };
        // An emitter follower: the base's signal, a diode drop lower.
        let follow = |base: Point, q: &str| {
            if self.mod_cut(q) {
                Steady(0.0)
            } else if self.mod_short(q) {
                Steady(vcc)
            } else {
                match base {
                    Signal => Signal,
                    Steady(v) => Steady((v - VBE).max(0.0)),
                }
            }
        };
        // A divider of two equal resistors behind the emitter.
        let halved = |p: Point, top: &str, bottom: &str| {
            if self.mod_cut(top) || self.mod_short(bottom) {
                return Steady(0.0);
            }
            match p {
                Steady(v) if !self.mod_cut(bottom) => Steady(v / 2.0),
                p => p,
            }
        };

        // Luminance: R6 pulls the base up, the VIC-II pulls it down through D2.
        let lum_base = if !on || self.mod_cut("R6") {
            Steady(0.0)
        } else if self.mod_cut("D2") || self.has_cold_joint("M1", 2) {
            Steady(vcc - 0.1)
        } else if vic {
            Signal
        } else {
            Steady(VBE)
        };
        let lum_emitter = follow(lum_base, "Q2");
        let lum_filtered = after(lum_emitter, self.mod_cut("L2"));
        let lum_out = halved(lum_emitter, "R7", "R12");
        let y = halved(lum_filtered, "R8", "R11");

        // Colour: AC coupled onto the base divider R2/R3.
        let lost = self.has_cold_joint("M1", 4) || self.mod_cut("R1") || self.mod_short("R1");
        let color_in = if vic && !lost && !self.mod_cut("L1") {
            Signal
        } else {
            Steady(0.0)
        };
        let color_base =
            if !on || self.mod_cut("R2") || self.mod_short("R3") || self.mod_short("C2") {
                Steady(0.0)
            } else if color_in == Signal && !self.mod_cut("C1") {
                Signal
            } else {
                Steady(COLOR_BASE_V)
            };
        let color_emitter = follow(color_base, "Q1");
        let color_out = halved(color_emitter, "R4", "R5");

        // A shorted D2 lets the sync tips fall below the transistor's reach.
        let picture = y == Signal && !self.mod_short("D2") && !self.has_cold_joint("M1", 5);
        let colour = color_emitter == Signal && !self.mod_cut("C6") && !self.mod_short("R11");
        Video {
            lum_base,
            lum_emitter,
            lum_filtered,
            lum_out,
            composite: if colour { Signal } else { y },
            color_in,
            color_base,
            color_emitter,
            color_out,
            picture,
            colour,
        }
    }

    /// The composite signal reaches the TV: with a picture, and in colour.
    pub(super) fn tv_gets(&self) -> (bool, bool) {
        if self.on_hdmi() {
            return (true, true);
        }
        let v = self.video_path();
        (v.picture, v.colour)
    }

    /// A net behind the VIC-II's video pins, with its DC level.
    pub(super) fn video_point(&self, net: &str) -> Option<(Point, f32)> {
        // Checked first: this runs for every net somebody asks about.
        if !net.starts_with("MOD_") && !matches!(net, "LUM_OUT" | "COMP_OUT" | "COLOR_OUT") {
            return None;
        }
        let v = self.video_path();
        // Working points with a signal; the outputs are ESTIMATES.
        let (p, dc) = match net {
            "MOD_LUM_B" => (v.lum_base, 1.7 + VBE),
            "MOD_LUM_E" => (v.lum_emitter, 1.7),
            "MOD_LUM_F" => (v.lum_filtered, 1.7),
            "LUM_OUT" => (v.lum_out, 0.6),
            "COMP_OUT" => (v.composite, if v.picture { 0.6 } else { 0.0 }),
            "MOD_COL_A" => (v.color_in, COLOR_BIAS),
            "MOD_COL_B" => (v.color_base, COLOR_BASE_V),
            "MOD_COL_E" => (v.color_emitter, COLOR_BASE_V - VBE),
            "COLOR_OUT" => (v.color_out, (COLOR_BASE_V - VBE) * 150.0 / 330.0),
            _ => return None,
        };
        Some(match p {
            Signal => (p, dc),
            Steady(v) => (p, v),
        })
    }

    /// The picture on the TV: grey when the colour is lost on the way.
    pub fn tv_frame(&self) -> Option<Frame> {
        let mut f = self.frame()?;
        let (picture, colour) = self.tv_gets();
        if !picture {
            return None;
        }
        if self.on_hdmi() {
            Self::hdmi_colours(&mut f);
        }
        if !colour {
            for p in f.rgba.chunks_exact_mut(4) {
                let y = 0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2]);
                p[..3].fill(y as u8);
            }
        }
        Some(f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin;

    fn on(faults: Vec<Fault>) -> Simulation {
        let mut s = Simulation::new(builtin::board("250469").unwrap(), faults);
        s.set_lid(true).unwrap();
        s.set_power(true);
        s.settle();
        s
    }

    fn open(d: &str) -> Vec<Fault> {
        vec![Fault::Open {
            component: d.into(),
        }]
    }

    fn dc(s: &Simulation, d: &str, pin: u8) -> f32 {
        s.measure_dc(d, pin).unwrap()
    }

    fn level(s: &Simulation, d: &str, pin: u8) -> LogicLevel {
        s.probe_logic(d, pin).unwrap()
    }

    #[test]
    fn a_healthy_amplifier() {
        let s = on(vec![]);
        assert_eq!(s.symptoms(), Symptoms::HEALTHY);
        assert_eq!(s.tv_frame(), s.frame());
        // A transistor at work: base 0.65 V above the emitter.
        for q in ["M1-Q1", "M1-Q2"] {
            let vbe = dc(&s, q, 3) - dc(&s, q, 1);
            assert!((0.5..0.8).contains(&vbe), "{q}: {vbe}");
            assert!(dc(&s, q, 2) > 4.8, "{q}");
        }
    }

    #[test]
    fn a_dead_luminance_transistor_takes_the_picture_but_not_the_machine() {
        let s = on(open("M1-Q2"));
        assert_eq!(s.screen(), Screen::NoSignal);
        assert!(s.tv_frame().is_none());
        assert!(s.frame().is_some(), "the VIC-II draws all the same");
        assert_eq!(s.audio(), Audio::Ok);
        assert_eq!(level(&s, "M1-Q2", 3), LogicLevel::Pulsing);
        assert_eq!(level(&s, "M1-Q2", 1), LogicLevel::Low);
        assert_eq!(level(&s, "U7", 15), LogicLevel::Pulsing);
        assert_eq!(level(&s, "CN5", 1), LogicLevel::Low);
        // The colour still comes out of its own transistor.
        assert_eq!(level(&s, "CN5", 6), LogicLevel::Pulsing);
    }

    #[test]
    fn an_open_input_diode_leaves_a_steady_level() {
        let s = on(open("M1-D2"));
        assert_eq!(s.screen(), Screen::NoSignal);
        assert!(dc(&s, "M1-Q2", 3) > 4.5);
        assert!((4.0..4.6).contains(&dc(&s, "M1-Q2", 1)));
    }

    #[test]
    fn the_mixing_capacitor_only_matters_for_composite() {
        let s = on(open("M1-C6"));
        let sym = s.symptoms();
        assert_eq!((sym.screen, sym.colour), (Screen::Ready, false));
        assert_eq!(
            level(&s, "CN5", 6),
            LogicLevel::Pulsing,
            "S-video has colour"
        );
        let grey = s.tv_frame().unwrap();
        assert!(
            grey.rgba
                .chunks_exact(4)
                .all(|p| p[0] == p[1] && p[1] == p[2])
        );
        assert_ne!(Some(grey), s.frame());
    }

    #[test]
    fn a_dead_colour_transistor_has_a_base_but_no_emitter() {
        let s = on(open("M1-Q1"));
        assert!(!s.symptoms().colour);
        assert_eq!(level(&s, "M1-Q1", 3), LogicLevel::Pulsing);
        assert_eq!(dc(&s, "M1-Q1", 1), 0.0);
        assert_eq!(level(&s, "CN5", 6), LogicLevel::Low);
    }

    #[test]
    fn s_video_faults_do_not_show_on_composite() {
        for d in ["M1-R7", "M1-R4"] {
            assert_eq!(on(open(d)).symptoms(), Symptoms::HEALTHY, "{d}");
        }
    }

    #[test]
    fn nothing_in_the_can_can_be_reached_through_the_lid() {
        let mut s = Simulation::new(builtin::board("250469").unwrap(), vec![]);
        assert!(matches!(
            s.measure_ohms_to_gnd("M1-R1", 1),
            Err(MeasureError::Covered(_))
        ));
        assert!(s.remove("M1-Q2").is_err());
        assert!(
            s.measure_ohms_to_gnd("M1", 4).is_ok(),
            "its pins are outside"
        );
        s.set_lid(true).unwrap();
        assert!(s.remove("M1-Q2").is_ok());
        s.set_power(true);
        assert!(s.set_lid(false).is_err(), "not on a live machine");
    }

    #[test]
    fn the_cans_legs_can_break_too() {
        let cold = |pin| {
            on(vec![Fault::ColdJoint {
                component: "M1".into(),
                pin,
            }])
        };
        for pin in [1, 2, 5] {
            assert_eq!(cold(pin).screen(), Screen::NoSignal, "pin {pin}");
        }
        let s = cold(4);
        assert_eq!((s.screen(), s.symptoms().colour), (Screen::Ready, false));
    }
}
