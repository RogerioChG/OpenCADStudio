//! Coleta de entrada da F1 ligada ao documento. Nenhuma gravação no documento acontece até o Dispatch.
use crate::command::{CadCommand, CmdOption, CmdResult, InputKind, SelectionGathering};
use document::{EntityType, Handle};
use glam::DVec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct PartFields {
    pub code: String,
    pub description: String,
    pub material: String,
    pub revision: String,
    pub variant: String,
}
impl PartFields {
    fn field(&self, i: usize) -> &str {
        match i {
            0 => &self.code,
            1 => &self.description,
            2 => &self.material,
            3 => &self.revision,
            _ => &self.variant,
        }
    }
    fn set(&mut self, i: usize, value: String) {
        *match i {
            0 => &mut self.code,
            1 => &mut self.description,
            2 => &mut self.material,
            3 => &mut self.revision,
            _ => &mut self.variant,
        } = value;
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Apply {
    pub document: u64,
    pub command: String,
    pub handles: Vec<u64>,
    pub target: Option<u64>,
    pub fields: PartFields,
    pub anchor: Option<[f64; 3]>,
    pub position: Option<[f64; 3]>,
    #[serde(default)]
    pub item_number: Option<u32>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    Select,
    Target,
    Field(usize),
    ItemNumber,
    Anchor,
    Position,
    Confirm,
}

pub struct MechanicalCommand {
    name: &'static str,
    apply: Apply,
    step: Step,
    parts: BTreeMap<u64, PartFields>,
}
impl MechanicalCommand {
    pub fn new(
        name: &'static str,
        document: u64,
        selected: Vec<Handle>,
        parts: BTreeMap<u64, PartFields>,
    ) -> Self {
        let step = match name {
            "OCMPARTREF" => {
                if selected.is_empty() {
                    Step::Select
                } else {
                    Step::Field(0)
                }
            }
            "OCMPARTEDIT" | "OCMBALLOON" | "OCMVIEWREF" | "OCMITEMNUMBER" => Step::Target,
            "OCMPARTSLIST" => Step::Position,
            _ => Step::Confirm,
        };
        let mut cmd = Self {
            name,
            step,
            parts,
            apply: Apply {
                document,
                command: name.into(),
                handles: if name == "OCMPARTREF" {
                    selected.iter().map(|h| h.value()).collect()
                } else {
                    vec![]
                },
                target: None,
                fields: PartFields::default(),
                anchor: None,
                position: None,
                item_number: None,
            },
        };
        if step == Step::Target {
            if let Some(h) = selected.iter().find(|h| cmd.parts.contains_key(&h.value())) {
                cmd.target(*h);
            }
        }
        cmd
    }
    fn dispatch(&self) -> CmdResult {
        CmdResult::Dispatch(format!(
            "_OCMAPPLY {}",
            serde_json::to_string(&self.apply).expect("finite mechanical input")
        ))
    }
    fn target(&mut self, h: Handle) -> CmdResult {
        let Some(fields) = self.parts.get(&h.value()) else {
            return CmdResult::ReportError(
                crate::t!("Select an existing mechanical part.").into_owned(),
            );
        };
        self.apply.target = Some(h.value());
        self.apply.fields = fields.clone();
        self.step = match self.name {
            "OCMPARTEDIT" => Step::Field(0),
            "OCMVIEWREF" => Step::Select,
            "OCMITEMNUMBER" => Step::ItemNumber,
            _ => Step::Anchor,
        };
        CmdResult::NeedPoint
    }
    fn accept_field(&mut self, value: &str, i: usize) -> CmdResult {
        let value = value.trim();
        if value == "-" {
            self.apply.fields.set(i, String::new());
        } else if !value.is_empty() {
            self.apply.fields.set(i, value.to_owned());
        }
        if i == 0 && self.apply.fields.code.trim().is_empty() {
            return CmdResult::ReportError(
                crate::t!("A mechanical part code is required.").into_owned(),
            );
        }
        if i == 4 {
            self.dispatch()
        } else {
            self.step = Step::Field(i + 1);
            CmdResult::NeedPoint
        }
    }
}
impl CadCommand for MechanicalCommand {
    fn name(&self) -> &'static str {
        self.name
    }
    fn prompt(&self) -> String {
        let text = match self.step {
            Step::Select => crate::t!("Select mechanical geometry, then Enter (or type hexadecimal handles):").into_owned(),
            Step::Target => crate::t!("Select an existing part reference (or type its hexadecimal handle):").into_owned(),
            Step::ItemNumber => crate::t!("Enter a fixed item number (positive integer), or 0 to release:").into_owned(),
            Step::Field(i) => {
                let label = match i {
                    0 => crate::t!("Part code:"), 1 => crate::t!("Part description:"),
                    2 => crate::t!("Part material:"), 3 => crate::t!("Part revision:"), _ => crate::t!("Part variant:"),
                };
                format!("{label} <{}> {}", self.apply.fields.field(i), crate::t!("Enter keeps value; - clears optional field."))
            },
            Step::Anchor => crate::t!("Specify balloon arrow point:").into_owned(),
            Step::Position if self.name == "OCMPARTSLIST" => crate::t!("Specify mechanical parts list insertion point:").into_owned(),
            Step::Position => crate::t!("Specify balloon text point:").into_owned(),
            Step::Confirm if self.name == "OCMSETUP" => crate::t!("Apply the metric mechanical profile? Type METRIC to confirm (existing geometry is not scaled):").into_owned(),
            Step::Confirm => crate::t!("Apply mechanical annotation changes? [Apply] (Esc cancels):").into_owned(),
        };
        format!("{}  {text}", self.name)
    }
    fn input_kind(&self) -> InputKind {
        match self.step {
            Step::Anchor | Step::Position => InputKind::Point,
            _ => InputKind::FreeText,
        }
    }
    fn options(&self) -> Vec<CmdOption> {
        if self.step == Step::Confirm {
            if self.name == "OCMSETUP" {
                vec![CmdOption::new("Metric", "METRIC")]
            } else {
                vec![CmdOption::new("Apply", "APPLY")]
            }
        } else {
            vec![]
        }
    }
    fn needs_entity_pick(&self) -> bool {
        self.step == Step::Target
    }
    fn on_entity_pick(&mut self, handle: Handle, _point: DVec3) -> CmdResult {
        self.target(handle)
    }
    fn on_text_input(&mut self, text: &str) -> Option<CmdResult> {
        Some(match self.step {
            Step::Field(i) => self.accept_field(text, i),
            Step::ItemNumber => match text.trim().parse::<u32>() {
                Ok(n) => {
                    self.apply.item_number = (n != 0).then_some(n);
                    self.dispatch()
                }
                Err(_) => CmdResult::ReportError(
                    crate::t!("Enter a whole item number from 0 to 4294967295.").into_owned(),
                ),
            },
            Step::Target => match u64::from_str_radix(text.trim(), 16) {
                Ok(h) => self.target(Handle::new(h)),
                Err(_) => CmdResult::ReportError(
                    crate::t!("Enter a valid hexadecimal entity handle.").into_owned(),
                ),
            },
            Step::Select => {
                let parsed: Result<Vec<u64>, _> = text
                    .split([',', ' '])
                    .filter(|t| !t.is_empty())
                    .map(|t| u64::from_str_radix(t, 16))
                    .collect();
                if let Ok(handles) = parsed {
                    if !handles.is_empty() {
                        self.apply.handles = handles;
                    }
                }
                CmdResult::NeedPoint
            }
            Step::Confirm
                if (self.name == "OCMSETUP" && text.trim().eq_ignore_ascii_case("METRIC"))
                    || (self.name != "OCMSETUP" && text.trim().eq_ignore_ascii_case("APPLY")) =>
            {
                self.dispatch()
            }
            _ => CmdResult::NeedPoint,
        })
    }
    fn on_enter(&mut self) -> CmdResult {
        match self.step {
            Step::Select if !self.apply.handles.is_empty() => {
                if self.name == "OCMVIEWREF" {
                    self.dispatch()
                } else {
                    self.step = Step::Field(0);
                    CmdResult::NeedPoint
                }
            }
            Step::Field(i) => self.accept_field("", i),
            _ => CmdResult::Cancel,
        }
    }
    fn on_point(&mut self, point: DVec3) -> CmdResult {
        if !point.is_finite() {
            return CmdResult::NeedPoint;
        }
        match self.step {
            Step::Anchor => {
                self.apply.anchor = Some(point.to_array());
                self.step = Step::Position;
                CmdResult::NeedPoint
            }
            Step::Position => {
                self.apply.position = Some(point.to_array());
                self.dispatch()
            }
            _ => CmdResult::NeedPoint,
        }
    }
    fn selection_gathering(&self) -> Option<&dyn SelectionGathering> {
        Some(self)
    }
    fn selection_gathering_mut(&mut self) -> Option<&mut dyn SelectionGathering> {
        Some(self)
    }
    fn preview_extras(&self) -> Option<&dyn crate::command::PreviewExtras> {
        Some(self)
    }
    fn preview_extras_mut(&mut self) -> Option<&mut dyn crate::command::PreviewExtras> {
        Some(self)
    }
}
impl crate::command::PreviewExtras for MechanicalCommand {
    fn preview_entities(&mut self, _doc: &document::Document, point: DVec3) -> Vec<EntityType> {
        if self.step != Step::Position || !point.is_finite() {
            return vec![];
        }
        let line = |a: DVec3, b: DVec3| {
            let mut line = document::entities::Line::new();
            line.start = document::types::Vector3::new(a.x, a.y, a.z);
            line.end = document::types::Vector3::new(b.x, b.y, b.z);
            EntityType::Line(line)
        };
        if let Some(anchor) = self.apply.anchor {
            vec![line(DVec3::from_array(anchor), point)]
        } else {
            // Só a área de inserção; a sessão deriva a TABLE com estilo.
            let a = point;
            let b = a + DVec3::new(160., 0., 0.);
            let c = b + DVec3::new(0., -20., 0.);
            let d = a + DVec3::new(0., -20., 0.);
            vec![line(a, b), line(b, c), line(c, d), line(d, a)]
        }
    }
}
impl SelectionGathering for MechanicalCommand {
    fn is_selection_gathering(&self) -> bool {
        self.step == Step::Select
    }
    fn on_selection_complete(&mut self, handles: Vec<Handle>) -> CmdResult {
        self.apply.handles = handles.into_iter().map(|h| h.value()).collect();
        CmdResult::NeedPoint
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reference_collects_all_fields_before_dispatch_and_esc_cancels() {
        let mut c =
            MechanicalCommand::new("OCMPARTREF", 42, vec![Handle::new(12)], BTreeMap::new());
        for text in ["P-1", "Plate with spaces", "Steel", "A"] {
            assert!(matches!(c.on_text_input(text), Some(CmdResult::NeedPoint)));
        }
        let Some(CmdResult::Dispatch(line)) = c.on_text_input("V1") else {
            panic!("missing dispatch")
        };
        let a: Apply = serde_json::from_str(line.strip_prefix("_OCMAPPLY ").unwrap()).unwrap();
        assert_eq!(a.document, 42);
        assert_eq!(a.handles, vec![12]);
        assert_eq!(a.fields.description, "Plate with spaces");
        assert_eq!(a.fields.variant, "V1");
        assert!(matches!(c.on_escape(), CmdResult::Cancel));
    }
    #[test]
    fn edit_keeps_defaults_and_rejects_unknown_target() {
        let fields = PartFields {
            code: "P-2".into(),
            material: "Steel".into(),
            ..Default::default()
        };
        let mut c = MechanicalCommand::new("OCMPARTEDIT", 1, vec![], BTreeMap::from([(7, fields)]));
        c.on_entity_pick(Handle::new(8), DVec3::ZERO);
        assert_eq!(c.step, Step::Target);
        c.on_entity_pick(Handle::new(7), DVec3::ZERO);
        c.on_enter();
        c.on_enter();
        c.on_text_input("Aluminum");
        c.on_enter();
        let CmdResult::Dispatch(line) = c.on_enter() else {
            panic!("missing edit")
        };
        let a: Apply = serde_json::from_str(&line[10..]).unwrap();
        assert_eq!(a.fields.code, "P-2");
        assert_eq!(a.fields.material, "Aluminum");
    }
    #[test]
    fn balloon_requires_two_finite_points() {
        let mut c = MechanicalCommand::new(
            "OCMBALLOON",
            3,
            vec![Handle::new(9)],
            BTreeMap::from([(9, PartFields::default())]),
        );
        assert!(matches!(c.on_point(DVec3::NAN), CmdResult::NeedPoint));
        assert_eq!(c.step, Step::Anchor);
        c.on_point(DVec3::ZERO);
        assert!(matches!(c.on_point(DVec3::ONE), CmdResult::Dispatch(_)));
    }
    #[test]
    fn metric_requires_explicit_confirmation() {
        let mut c = MechanicalCommand::new("OCMSETUP", 1, vec![], BTreeMap::new());
        assert!(matches!(c.on_enter(), CmdResult::Cancel));
        assert!(matches!(
            c.on_text_input("INCH"),
            Some(CmdResult::NeedPoint)
        ));
        assert!(matches!(
            c.on_text_input("METRIC"),
            Some(CmdResult::Dispatch(_))
        ));
    }
}
