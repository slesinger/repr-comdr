//! GDExtension entry point. Keeps Godot types at the edge: all logic lives in
//! `c64-hw`, this crate only converts to/from Variants.

use c64_hw::case::{self, Case};
use c64_hw::{Audio, CaseOutcome, LogicLevel, Screen, Simulation, builtin};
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
    base: Base<RefCounted>,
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

    /// Load a case onto the bench (machine powered off). Returns false if unknown.
    #[func]
    fn load_case(&mut self, id: GString) -> bool {
        let Some(case) = builtin::case(&id.to_string()) else {
            return false;
        };
        let Some(sim) = case.start() else {
            return false;
        };
        self.sim = Some(sim);
        self.case = Some(case);
        true
    }

    #[func]
    fn case_info(&self) -> VarDictionary {
        let mut d = VarDictionary::new();
        if let Some(c) = &self.case {
            d.set("id", c.id.as_str());
            d.set("title", c.title.as_str());
            d.set("customer", c.customer.as_str());
        }
        d
    }

    /// Components of the loaded board, for building the 3D scene.
    #[func]
    fn components(&self) -> Array<VarDictionary> {
        let mut out = Array::new();
        let Some(sim) = &self.sim else { return out };
        for c in &sim.board().components {
            let mut d = VarDictionary::new();
            d.set("designator", c.designator.as_str());
            d.set("part", c.part.as_str());
            d.set("off_board", c.off_board);
            d.set("pos_mm", Vector2::new(c.pos_mm[0], c.pos_mm[1]));
            d.set("size_mm", Vector2::new(c.size_mm[0], c.size_mm[1]));
            d.set("verified", c.verified);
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
        if let Some(s) = &mut self.sim {
            s.set_power(on);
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

    /// "no_signal" | "black" | "garbage" | "ready"
    #[func]
    fn screen(&self) -> GString {
        let s = match self.sim.as_ref().map(|s| (s.is_powered(), s.screen())) {
            None | Some((false, _)) => "off",
            Some((true, Screen::NoSignal)) => "no_signal",
            Some((true, Screen::Black)) => "black",
            Some((true, Screen::Garbage)) => "garbage",
            Some((true, Screen::Ready)) => "ready",
        };
        GString::from(s)
    }

    /// "off" | "silent" | "ok"
    #[func]
    fn audio(&self) -> GString {
        let s = match self.sim.as_ref().map(|s| (s.is_powered(), s.audio())) {
            None | Some((false, _)) => "off",
            Some((true, Audio::Silent)) => "silent",
            Some((true, Audio::Ok)) => "ok",
        };
        GString::from(s)
    }

    /// DC volts at a pin, or NAN if the pin is not modelled.
    #[func]
    fn measure_dc(&self, designator: GString, pin: i64) -> f64 {
        self.with_pin(designator, pin, |s, d, p| s.measure_dc(d, p).map(f64::from))
            .unwrap_or(f64::NAN)
    }

    /// AC volts at a pin, or NAN if the pin is not modelled.
    #[func]
    fn measure_ac(&self, designator: GString, pin: i64) -> f64 {
        self.with_pin(designator, pin, |s, d, p| s.measure_ac(d, p).map(f64::from))
            .unwrap_or(f64::NAN)
    }

    /// "low" | "high" | "pulsing" | "floating", or "" if not modelled.
    #[func]
    fn probe_logic(&self, designator: GString, pin: i64) -> GString {
        self.with_pin(designator, pin, |s, d, p| {
            s.probe_logic(d, p).map(level_name)
        })
        .map(GString::from)
        .unwrap_or_default()
    }

    /// Replace a component. Returns "" on success, otherwise the reason.
    #[func]
    fn replace(&mut self, designator: GString) -> GString {
        match self.sim.as_mut() {
            None => GString::from("no case loaded"),
            Some(s) => match s.replace(&designator.to_string()) {
                Ok(()) => GString::new(),
                Err(e) => GString::from(e.as_str()),
            },
        }
    }

    /// "fixed" | "partially_fixed" | "not_fixed"
    #[func]
    fn evaluate(&self) -> GString {
        let r = match self.sim.as_ref().map(case::evaluate) {
            Some(CaseOutcome::Fixed) => "fixed",
            Some(CaseOutcome::PartiallyFixed) => "partially_fixed",
            _ => "not_fixed",
        };
        GString::from(r)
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
    fn with_pin<T, E>(
        &self,
        designator: GString,
        pin: i64,
        f: impl FnOnce(&Simulation, &str, u8) -> Result<T, E>,
    ) -> Option<T> {
        let sim = self.sim.as_ref()?;
        let pin = u8::try_from(pin).ok()?;
        f(sim, &designator.to_string(), pin).ok()
    }
}
