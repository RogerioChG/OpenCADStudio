use serde::{Deserialize, Deserializer, Serialize};

pub const SCHEMA_VERSION: u32 = 1;
pub type EntityId = u64;

macro_rules! id {
    ($($name:ident),+ $(,)?) => {$ (
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub u64);
    )+};
}
id!(
    DefinitionId,
    OccurrenceId,
    ViewId,
    BomId,
    PartsListId,
    BalloonId
);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LengthUnit {
    Millimeter,
    Centimeter,
    Meter,
    Inch,
}

impl LengthUnit {
    pub fn convert(self, value: f64, to: Self) -> Result<f64, MechanicalError> {
        fn millimeters(unit: LengthUnit) -> f64 {
            match unit {
                LengthUnit::Millimeter => 1.0,
                LengthUnit::Centimeter => 10.0,
                LengthUnit::Meter => 1000.0,
                LengthUnit::Inch => 25.4,
            }
        }
        let result = value * (millimeters(self) / millimeters(to));
        if value.is_finite() && result.is_finite() {
            Ok(result)
        } else {
            Err(MechanicalError::InvalidUnits)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum LayerRole {
    Visible,
    Hidden,
    Center,
    Construction,
    Dimension,
    Symbol,
    PartsList,
    Balloon,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LayerSpec {
    pub role: LayerRole,
    pub name: String,
    pub color_index: u8,
    pub lineweight_mm: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicalProfile {
    pub id: String,
    pub revision: String,
    pub length_unit: LengthUnit,
    pub layers: Vec<LayerSpec>,
    pub text_height: f64,
    pub arrow_size: f64,
}

impl MechanicalProfile {
    /// Padrões métricos iniciais de criação. Nenhuma conformidade normativa é afirmada.
    pub fn metric() -> Self {
        use LayerRole::*;
        Self {
            id: "OCS_METRIC".into(),
            revision: "1".into(),
            length_unit: LengthUnit::Millimeter,
            text_height: 2.5,
            arrow_size: 2.5,
            layers: [
                (Visible, "OCM_VISIBLE", 7, 0.5),
                (Hidden, "OCM_HIDDEN", 3, 0.25),
                (Center, "OCM_CENTER", 1, 0.25),
                (Construction, "OCM_CONSTRUCTION", 8, 0.13),
                (Dimension, "OCM_DIMENSION", 2, 0.25),
                (Symbol, "OCM_SYMBOL", 7, 0.25),
                (PartsList, "OCM_PARTSLIST", 7, 0.25),
                (Balloon, "OCM_BALLOON", 7, 0.25),
            ]
            .into_iter()
            .map(|(role, name, color_index, lineweight_mm)| LayerSpec {
                role,
                name: name.into(),
                color_index,
                lineweight_mm,
            })
            .collect(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartProperties {
    pub code: String,
    pub revision: String,
    pub description: String,
    pub material: String,
    pub variant: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartDefinition {
    pub id: DefinitionId,
    pub properties: PartProperties,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartOccurrence {
    pub id: OccurrenceId,
    pub definition_id: DefinitionId,
    pub entity_ids: Vec<EntityId>,
    pub parent_id: Option<OccurrenceId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartView {
    pub id: ViewId,
    pub occurrence_id: OccurrenceId,
    pub entity_ids: Vec<EntityId>,
}

/// Identidade estruturada exata; sem ambiguidade de delimitador nem hash aleatório por processo.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct BomKey {
    pub code: String,
    pub revision: String,
    pub variant: String,
    pub material: String,
}

impl From<&PartProperties> for BomKey {
    fn from(p: &PartProperties) -> Self {
        Self {
            code: p.code.clone(),
            revision: p.revision.clone(),
            variant: p.variant.clone(),
            material: p.material.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BomRow {
    pub key: BomKey,
    pub item_number: u32,
    pub properties: PartProperties,
    pub quantity: u64,
    pub occurrence_ids: Vec<OccurrenceId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BomItemNumber {
    pub key: BomKey,
    pub item_number: u32,
    /// Números fixados pelo usuário ficam reservados, inclusive enquanto o item está inativo.
    #[serde(default)]
    pub fixed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BomDefinition {
    pub id: BomId,
    pub item_numbers: Vec<BomItemNumber>,
}

impl Default for BomDefinition {
    fn default() -> Self {
        Self {
            id: BomId(1),
            item_numbers: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartsList {
    pub id: PartsListId,
    pub bom_id: BomId,
    pub entity_id: EntityId,
    pub rows: Vec<BomRow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Balloon {
    pub id: BalloonId,
    pub bom_id: BomId,
    /// Âncora estável, mesmo quando propriedades mutáveis dividem ou juntam linhas da BOM.
    pub occurrence_id: OccurrenceId,
    pub item_key: BomKey,
    pub entity_id: EntityId,
    pub item_number: u32,
}

fn schema_version<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let version = u32::deserialize(deserializer)?;
    if version != SCHEMA_VERSION {
        return Err(serde::de::Error::custom(format!(
            "unsupported mechanical schema version: {version}"
        )));
    }
    Ok(version)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MechanicalDocument {
    #[serde(deserialize_with = "schema_version")]
    pub schema_version: u32,
    pub profile: Option<MechanicalProfile>,
    pub definitions: Vec<PartDefinition>,
    pub occurrences: Vec<PartOccurrence>,
    pub views: Vec<PartView>,
    pub bom: BomDefinition,
    pub parts_lists: Vec<PartsList>,
    pub balloons: Vec<Balloon>,
}

impl Default for MechanicalDocument {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            profile: None,
            definitions: vec![],
            occurrences: vec![],
            views: vec![],
            bom: BomDefinition::default(),
            parts_lists: vec![],
            balloons: vec![],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MechanicalError {
    MissingDefinition(DefinitionId),
    MissingOccurrence(OccurrenceId),
    MissingBomItem,
    IdExhausted,
    ItemNumberExhausted,
    InvalidItemNumber,
    Cycle,
    InvalidUnits,
    ItemNumberCollision(u32),
}

impl std::fmt::Display for MechanicalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingDefinition(id) => write!(f, "missing part definition {}", id.0),
            Self::MissingOccurrence(id) => write!(f, "missing physical occurrence {}", id.0),
            Self::MissingBomItem => f.write_str("missing BOM item"),
            Self::IdExhausted => f.write_str("mechanical ID space exhausted"),
            Self::ItemNumberExhausted => f.write_str("BOM item number space exhausted"),
            Self::InvalidItemNumber => {
                f.write_str("BOM item numbers must be positive with unique item keys")
            }
            Self::ItemNumberCollision(number) => {
                write!(f, "BOM item number {number} is already reserved")
            }
            Self::Cycle => f.write_str("physical occurrence parent cycle"),
            Self::InvalidUnits => f.write_str("invalid or non-finite mechanical length"),
        }
    }
}
impl std::error::Error for MechanicalError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Severity {
    Warning,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DiagnosticCode {
    DuplicateId,
    OrphanReference,
    MissingCode,
    StalePartsList,
    UnsupportedSchema,
    InvalidUnits,
    OccurrenceCycle,
    InvalidItemNumber,
    StaleBalloon,
    ConflictingEntityBinding,
}

impl DiagnosticCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DuplicateId => "MEC_DUPLICATE_ID",
            Self::OrphanReference => "MEC_ORPHAN_REFERENCE",
            Self::MissingCode => "MEC_MISSING_CODE",
            Self::StalePartsList => "MEC_STALE_PARTS_LIST",
            Self::UnsupportedSchema => "MEC_UNSUPPORTED_SCHEMA",
            Self::InvalidUnits => "MEC_INVALID_UNITS",
            Self::OccurrenceCycle => "MEC_OCCURRENCE_CYCLE",
            Self::InvalidItemNumber => "MEC_INVALID_ITEM_NUMBER",
            Self::StaleBalloon => "MEC_STALE_BALLOON",
            Self::ConflictingEntityBinding => "MEC_CONFLICTING_ENTITY_BINDING",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: DiagnosticCode,
    pub severity: Severity,
    pub object_id: Option<u64>,
    pub entity_ids: Vec<EntityId>,
    pub message: String,
}
