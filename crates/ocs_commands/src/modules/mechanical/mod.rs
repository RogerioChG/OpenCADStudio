//! Faixa de opções mecânica nativa. Só os comandos F1 implementados são expostos.
pub mod interactive;

use crate::modules::{CadModule, IconKind, ModuleEvent, RibbonGroup, RibbonItem, ToolDef};
use std::sync::OnceLock;

pub struct MechanicalModule;
pub const COMMANDS: &[&str] = &[
    "OCMSETUP",
    "OCMPARTREF",
    "OCMPARTEDIT",
    "OCMVIEWREF",
    "OCMBOM",
    "OCMPARTSLIST",
    "OCMBALLOON",
    "OCMRENUMBER",
    "OCMITEMNUMBER",
    "OCMAUDIT",
    "OCMUPDATE",
];
inventory::submit!(crate::command::CommandRegistration { names: COMMANDS });

fn tool(id: &'static str, label: &'static str, svg: &'static [u8]) -> RibbonItem {
    RibbonItem::LargeTool(ToolDef {
        id,
        label,
        icon: IconKind::Svg(svg),
        event: ModuleEvent::Command(id.into()),
    })
}
macro_rules! tool {
    ($id:literal, $label:literal, $icon:literal) => {
        tool(
            $id,
            $label,
            include_bytes!(concat!(
                "../../../../../assets/icons/mechanical/",
                $icon,
                ".svg"
            )),
        )
    };
}
impl CadModule for MechanicalModule {
    fn id(&self) -> &'static str {
        "mechanical"
    }
    fn title(&self) -> &'static str {
        "Mechanical"
    }
    fn ribbon_groups(&self) -> &[RibbonGroup] {
        static GROUPS: OnceLock<Vec<RibbonGroup>> = OnceLock::new();
        GROUPS.get_or_init(|| {
            vec![
                RibbonGroup {
                    title: "Mechanical Setup",
                    tools: vec![tool!("OCMSETUP", "Mechanical Profile", "setup")],
                },
                RibbonGroup {
                    title: "Mechanical Parts",
                    tools: vec![
                        tool!("OCMPARTREF", "Part Reference", "partref"),
                        tool!("OCMPARTEDIT", "Edit Part Properties", "partedit"),
                        tool!("OCMVIEWREF", "Additional Part View", "viewref"),
                    ],
                },
                RibbonGroup {
                    title: "Mechanical Documentation",
                    tools: vec![
                        tool!("OCMBOM", "Mechanical BOM", "bom"),
                        tool!("OCMPARTSLIST", "Mechanical Parts List", "partslist"),
                        tool!("OCMBALLOON", "Mechanical Balloon", "balloon"),
                        tool!("OCMRENUMBER", "Renumber Mechanical Items", "renumber"),
                        tool!("OCMITEMNUMBER", "Fix Mechanical Item Number", "itemnumber"),
                    ],
                },
                RibbonGroup {
                    title: "Mechanical Verification",
                    tools: vec![
                        tool!("OCMAUDIT", "Mechanical Audit", "audit"),
                        tool!("OCMUPDATE", "Update Mechanical Annotations", "update"),
                    ],
                },
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mechanical_ribbon_exposes_exactly_the_implemented_commands() {
        let module = MechanicalModule;
        let mut shown = std::collections::BTreeSet::new();
        for group in module.ribbon_groups() {
            for item in &group.tools {
                let RibbonItem::LargeTool(tool) = item else {
                    panic!("unexpected mechanical tool layout")
                };
                assert!(COMMANDS.contains(&tool.id));
                assert!(shown.insert(tool.id), "duplicate ribbon command");
                assert!(matches!(&tool.event, ModuleEvent::Command(command) if command == tool.id));
            }
        }
        assert_eq!(shown.len(), COMMANDS.len());
        let names = crate::command::all_registered_command_names();
        for command in COMMANDS {
            assert!(names.contains(command));
        }
        assert!(crate::modules::registry::all_modules()
            .iter()
            .any(|m| m.id() == "mechanical"));
    }
}
