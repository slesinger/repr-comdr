//! Static mainboard description loaded from TOML.

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    PowerSupply,
    Fuse,
    /// Power switch, one or more poles: pins IN1/OUT1, IN2/OUT2, ... A fault
    /// `open` (worn contacts) cuts every pole.
    Switch,
    /// Three-pin linear regulator: pins named IN, GND, OUT.
    Regulator,
    /// Full-wave bridge: pins AC, +, -. Param `ripple_v`.
    BridgeRectifier,
    /// Diode charge pump stacking the AC peak on a DC base: pins AC, BASE,
    /// OUT and PUMP (the diode junction behind the pump capacitor). Param
    /// `ripple_v`. Its capacitors are separate `Capacitor` parts.
    ChargePump,
    /// Electrolytic capacitor: pins `+`, `-`. Params `uf` (rated
    /// capacitance), `v_rated`. Filter, pump and timing roles come from the
    /// nets on its pins (see `sim.rs`).
    Capacitor,
    /// Resistor: pins 1, 2. Param `ohms`. So far only seen by the ohmmeter
    /// (`network.rs`); the power model still uses `fed_from` for bias paths.
    Resistor,
    /// Resistor pack (SIP) with a common pin: pin named `C` is the common
    /// end, every other pin is one resistor of `ohms` to it. Only the pins
    /// that are modelled so far are listed.
    ResistorNetwork,
    /// Zener diode: pins A, K. Param `vz`.
    Zener,
    /// Small signal diode: pins A, K.
    Diode,
    /// NPN transistor: pins B, C, E. Params `vbe`, `vce_sat`.
    Npn,
    Cpu,
    Pla,
    /// Clock generator (8701 on 250469).
    Oscillator,
    RomBasic,
    RomKernal,
    RomChar,
    Vic,
    Sid,
    Cia,
    Dram,
    /// Glue logic: 74xx TTL gates and 4066 analog switches (14-pin DIP).
    /// Each gate's role comes from the nets on its pins; on 250469 U23
    /// (74LS14) and U22 (7406) form the power-on reset (see `sim.rs`).
    Logic,
    /// Port or header to the outside: part of the board, only measured.
    Connector,
    /// The keyboard, on its cable: pins as on the plug (ROW0-7, COL0-7).
    Keyboard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetKind {
    Dc,
    Ac,
    Gnd,
    Logic,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NetDef {
    pub name: String,
    pub kind: NetKind,
    /// Spec voltage (DC rails, AC supplies).
    #[serde(default)]
    pub nominal: f32,
    /// What a healthy machine actually measures; defaults to `nominal`.
    #[serde(default)]
    pub typical: Option<f32>,
}

impl NetDef {
    pub fn typical(&self) -> f32 {
        self.typical.unwrap_or(self.nominal)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PinDef {
    pub number: u8,
    /// Contact name printed on the board where it is not the number, such
    /// as "C" on the user port.
    #[serde(default)]
    pub pad: Option<String>,
    pub name: String,
    pub net: String,
    /// Key into `Board::sources` backing this pin assignment.
    #[serde(default)]
    pub src: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ComponentDef {
    pub designator: String,
    pub part: String,
    pub kind: ComponentKind,
    #[serde(default)]
    pub off_board: bool,
    /// Sits in a socket from the factory (pull it instead of desoldering).
    #[serde(default)]
    pub socketed: bool,
    /// Sits in the closed can of this part (the RF modulator M1).
    #[serde(default)]
    pub inside: Option<String>,
    pub pos_mm: [f32; 2],
    pub size_mm: [f32; 2],
    /// Designator and part confirmed by at least two independent sources.
    #[serde(default)]
    pub verified: bool,
    /// Keys into `Board::sources`.
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub pins: Vec<PinDef>,
    /// Net that feeds this part through an element not modelled (yet), e.g.
    /// the bias resistor of a zener reference.
    #[serde(default)]
    pub fed_from: Option<String>,
    /// Electrical parameters used by the simulation (volts, ohms, ...).
    #[serde(default)]
    pub params: std::collections::BTreeMap<String, f32>,
}

impl ComponentDef {
    /// Parameter value, or `default` when the board file does not give one.
    pub fn param(&self, name: &str, default: f32) -> f32 {
        self.params.get(name).copied().unwrap_or(default)
    }

    pub fn pin(&self, number: u8) -> Option<&PinDef> {
        self.pins.iter().find(|p| p.number == number)
    }

    pub fn pin_named(&self, name: &str) -> Option<&PinDef> {
        self.pins.iter().find(|p| p.name == name)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Board {
    pub id: String,
    pub name: String,
    pub size_mm: [f32; 2],
    /// Source key -> citation (document, URL).
    #[serde(default)]
    pub sources: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub nets: Vec<NetDef>,
    pub components: Vec<ComponentDef>,
}

#[derive(Debug)]
pub enum BoardError {
    Parse(toml::de::Error),
    Invalid(String),
}

impl std::fmt::Display for BoardError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BoardError::Parse(e) => write!(f, "board parse error: {e}"),
            BoardError::Invalid(s) => write!(f, "invalid board: {s}"),
        }
    }
}

impl std::error::Error for BoardError {}

impl Board {
    pub fn from_toml(src: &str) -> Result<Self, BoardError> {
        let board: Board = toml::from_str(src).map_err(BoardError::Parse)?;
        board.validate()?;
        Ok(board)
    }

    fn validate(&self) -> Result<(), BoardError> {
        let mut seen = std::collections::HashSet::new();
        for c in &self.components {
            if !seen.insert(c.designator.as_str()) {
                return Err(BoardError::Invalid(format!(
                    "duplicate designator {}",
                    c.designator
                )));
            }
            for src in c
                .sources
                .iter()
                .chain(c.pins.iter().filter_map(|p| p.src.as_ref()))
            {
                if !self.sources.contains_key(src) {
                    return Err(BoardError::Invalid(format!(
                        "{}: unknown source key {src}",
                        c.designator
                    )));
                }
            }
            if let Some(n) = &c.fed_from
                && self.net(n).is_none()
            {
                return Err(BoardError::Invalid(format!(
                    "{}: fed_from unknown net {n}",
                    c.designator
                )));
            }
            if c.verified && c.sources.len() < 2 {
                return Err(BoardError::Invalid(format!(
                    "{} is marked verified but has fewer than two sources",
                    c.designator
                )));
            }
            let mut pins = std::collections::HashSet::new();
            for p in &c.pins {
                if !pins.insert(p.number) {
                    return Err(BoardError::Invalid(format!(
                        "duplicate pin {} on {}",
                        p.number, c.designator
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn component(&self, designator: &str) -> Option<&ComponentDef> {
        self.components.iter().find(|c| c.designator == designator)
    }

    pub fn net(&self, name: &str) -> Option<&NetDef> {
        self.nets.iter().find(|n| n.name == name)
    }

    pub fn components_of(&self, kind: ComponentKind) -> impl Iterator<Item = &ComponentDef> {
        self.components.iter().filter(move |c| c.kind == kind)
    }
}
