//! Component-level faults. This layer is our own design (see docs/architecture.md).

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Fault {
    /// Chip is internally dead: no outputs driven, no function.
    Dead { component: String },
    /// Open circuit through the part (blown fuse, cracked trace inside a part).
    Open { component: String },
    /// Power supply delivers this voltage on its +5 V DC output (the classic
    /// failing C64 brick that kills chips).
    Overvoltage { component: String, volts: f32 },
}

impl Fault {
    pub fn component(&self) -> &str {
        match self {
            Fault::Dead { component }
            | Fault::Open { component }
            | Fault::Overvoltage { component, .. } => component,
        }
    }
}
