//! Static mainboard description loaded from TOML.

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    PowerSupply,
    Fuse,
    /// Linear regulator: pins named IN, GND, OUT.
    Regulator,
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
}

impl ComponentDef {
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
