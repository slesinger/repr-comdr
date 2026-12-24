//! Component-level faults. This layer is our own design (see docs/architecture.md).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fault {
    /// Chip is internally dead: no outputs driven, no function.
    Dead { component: String },
    /// Open circuit through the part (blown fuse, cracked trace inside a part).
    Open { component: String },
    /// Short circuit through the part: a diode conducting both ways, a
    /// transistor shorted collector to emitter. On a chip: an internal
    /// short from its supply pin to GND that loads the rail down and heats
    /// the chip (see `sim/load.rs`).
    Short { component: String },
    /// Power supply delivers this voltage on its +5 V DC output (the classic
    /// failing C64 brick that kills chips).
    Overvoltage { component: String, volts: f32 },
    /// One pin of a chip is stuck at a level: a shorted output driver, or a
    /// dead cell array behind one data pin of a memory chip. The chip still
    /// works otherwise; the stuck bit shows wherever the chip drives or
    /// stores data through that pin.
    StuckPin {
        component: String,
        pin: u8,
        level: PinLevel,
    },
    /// Cracked or cold solder joint: one leg of a part has lost contact
    /// with its pad. The part itself is fine; resoldering the joint (or
    /// replacing the part) fixes it. The leg floats: the chip sees an open
    /// input, an output reaches nothing.
    ColdJoint { component: String, pin: u8 },
    /// Oxide or dirt on one contact of a connector or a chip socket: no
    /// connection there (#146). Contact cleaner helps, and so does reseating
    /// a socketed chip, which wipes its contacts.
    DirtyContact { component: String, pin: u8 },
    /// Broken copper trace right at one pin (corrosion, a crack, a slipped
    /// screwdriver): the pin is cut off its net like a cold joint, but the
    /// part and its joint are fine. Neither resoldering nor a new part
    /// helps; a wire bridge from the pin to the net does.
    OpenTrace { component: String, pin: u8 },
    /// Electrolytic capacitor that has dried out: only `remaining` (0..1) of
    /// its rated capacitance is left. Filters ripple worse, times shorter.
    Dried { component: String, remaining: f32 },
    /// Electrolytic capacitor that conducts DC: a leakage resistance of
    /// `ohms` in parallel with the capacitance.
    Leaky { component: String, ohms: f32 },
    /// One key of the keyboard makes no contact: its conductive pad is worn
    /// or dirty. Cleaning the contacts or another keyboard fixes it.
    DeadKey {
        component: String,
        /// Matrix position: column = CIA 1 PA line, row = PB line.
        column: u8,
        row: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinLevel {
    Low,
    High,
}

impl Fault {
    /// This fault cuts pin `pin` of `designator` off its net.
    pub fn cuts(&self, designator: &str, pin: u8) -> bool {
        matches!(self, Fault::ColdJoint { component, pin: p }
            | Fault::DirtyContact { component, pin: p }
            | Fault::OpenTrace { component, pin: p }
            if component == designator && *p == pin)
    }

    /// Lives on the board, not in the part: replacing the part keeps it.
    pub fn in_board(&self) -> bool {
        matches!(self, Fault::OpenTrace { .. })
    }

    pub fn component(&self) -> &str {
        match self {
            Fault::Dead { component }
            | Fault::Open { component }
            | Fault::Short { component }
            | Fault::Overvoltage { component, .. }
            | Fault::StuckPin { component, .. }
            | Fault::ColdJoint { component, .. }
            | Fault::DirtyContact { component, .. }
            | Fault::OpenTrace { component, .. }
            | Fault::Dried { component, .. }
            | Fault::Leaky { component, .. }
            | Fault::DeadKey { component, .. } => component,
        }
    }
}
