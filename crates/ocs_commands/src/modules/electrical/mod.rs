// A guia Elétrica: esquemas de comando à maneira do AutoCAD
// Electrical — escadas, o menu de ícones de símbolos esquemáticos, fios e números
// de fio, tags de componente e referências cruzadas, relatórios e a auditoria. Os
// comandos mantêm os nomes do AutoCAD Electrical (AELADDER, AECOMPONENT, AEWIRE,
// ...) e são executados por `app::electrical`; as regras ficam no crate do motor
// `ocs_electrical`.

use std::sync::OnceLock;

use crate::modules::{CadModule, IconKind, ModuleEvent, RibbonGroup, RibbonItem, ToolDef};

pub struct ElectricalModule;

macro_rules! icon {
    ($name:literal) => {
        IconKind::Svg(include_bytes!(concat!("../../../../../assets/icons/electrical/", $name, ".svg")))
    };
}

fn def(id: &'static str, label: &'static str, icon: IconKind) -> ToolDef {
    ToolDef { id, label, icon, event: ModuleEvent::Command(id.to_string()) }
}

/// Todos os comandos da guia, para o autocompletar e a ajuda da linha de comando.
pub const COMMANDS: &[&str] = &[
    "AEPROJECT","AENEWPROJECT","AEOPENPROJECT","AECLOSEPROJECT","AEPROJECTPROPERTIES",
    "AEADDDRAWINGS","AEADDCURRENT","AENEWSHEET","AESHEETPROPERTIES","AEMOVESHEETUP","AEMOVESHEETDOWN","AEREMOVESHEET","AEPREV","AENEXT",
    "AESAVEPROJECT","AEREBUILDINDEX","AEPROJUPDATE","AEUTILITIES","AESETUPTITLEBLOCK","AEUPDATETITLEBLOCK",
    "AECOPYPROJECT","AEZIPPROJECT","AEDELETEPROJECT","AEIMPORTPROJECT","AEIMPORTWDP","AEEXPORTWDP","AESURF","AESURFCONT",
    "AEPLANFUNCTION","AEPLACEFUNCTION","AEUNPLACEFUNCTION","AEPROJECTUNDO","AEPROJECTREDO",
    "AEPROPERTIES",
    "AECOMPONENTVIEW",
    "AECOMPONENT",
    "AERELAYMENU",
    "AEPUSHBUTTONSMENU",
    "AESELECTORSWITCHMENU",
    "AELIMITSWITCHMENU",
    "AEPILOTLIGHTSMENU",
    "AETERMINALMENU",
    "AEEDITCOMPONENT",
    "AEERASECOMP",
    "AERETAG",
    "AETOGGLENONC",
    "AEFIXTAG",
    "AEXREF",
    "AEWIRE",
    "AEWIRENO",
    "AELADDER",
    "AERUNG",
    "AEDOTTEE",
    "AEMULTIBUS",
    "AESOURCE",
    "AEDESTINATION",
    "AEUPDATESIGREF",
    "AEEDITWIRENO",
    "AEFIXWIRENO",
    "AEERASEWIRENUM",
    "AESCHEMATICREPORT",
    "AEMISSINGCATREPORT",
    "AEAUDIT",
    // Interno (sem botão na faixa de opções): dá a todo objeto elétrico um ID estável.
    "AEASSIGNIDS",
];

inventory::submit!(crate::command::CommandRegistration { names: COMMANDS });

impl CadModule for ElectricalModule {
    fn id(&self) -> &'static str {
        "electrical"
    }

    fn title(&self) -> &'static str {
        "Electrical"
    }

    fn ribbon_groups(&self) -> &[RibbonGroup] {
        static GROUPS: OnceLock<Vec<RibbonGroup>> = OnceLock::new();
        GROUPS.get_or_init(|| {
            vec![
                RibbonGroup {
                    title: "Project",
                    tools: vec![
                        RibbonItem::LargeTool(def("AEPROJECT", "Project Manager", IconKind::Svg(include_bytes!("../../../../../assets/icons/sheetset.svg")))),
                        RibbonItem::LabeledTool(def("AENEWPROJECT", "New Project", icon!("properties"))),
                        RibbonItem::LabeledTool(def("AEOPENPROJECT", "Open Project", icon!("properties"))),
                        RibbonItem::LabeledTool(def("AEPROJECTPROPERTIES", "Project Properties", icon!("properties"))),
                        RibbonItem::LargeTool(def("AEPROPERTIES", "Drawing Properties", icon!("properties"))),
                        RibbonItem::LargeTool(def("AECOMPONENTVIEW", "Components", icon!("component_view"))),
                    ],
                },
                RibbonGroup {
                    title: "Insert Components",
                    tools: vec![
                        RibbonItem::LargeTool(def("AECOMPONENT", "Icon Menu", icon!("component"))),
                        RibbonItem::ToolGrid {
                            columns: vec![
                                vec![def("AERELAYMENU", "Relays", icon!("relay")), def("AEPUSHBUTTONSMENU", "Push Buttons", icon!("pushbutton"))],
                                vec![def("AESELECTORSWITCHMENU", "Selector Switches", icon!("selector")), def("AELIMITSWITCHMENU", "Limit Switches", icon!("limit"))],
                                vec![def("AEPILOTLIGHTSMENU", "Pilot Lights", icon!("pilot")), def("AETERMINALMENU", "Terminals", icon!("terminal"))],
                            ],
                        },
                    ],
                },
                RibbonGroup {
                    title: "Edit Components",
                    tools: vec![
                        RibbonItem::LargeTool(def("AEEDITCOMPONENT", "Edit Component", icon!("edit_component"))),
                        RibbonItem::LabeledTool(def("AEERASECOMP", "Delete Component", icon!("erase_component"))),
                        RibbonItem::LabeledTool(def("AERETAG", "Retag Components", icon!("retag"))),
                        RibbonItem::LabeledTool(def("AETOGGLENONC", "Toggle NO/NC", icon!("toggle_nonc"))),
                        RibbonItem::LabeledTool(def("AEFIXTAG", "Fix/UnFix Tag", icon!("retag"))),
                        RibbonItem::LargeTool(def("AEXREF", "Cross-Reference", icon!("xref"))),
                    ],
                },
                RibbonGroup {
                    title: "Insert Wires/Wire Numbers",
                    tools: vec![
                        RibbonItem::LargeTool(def("AEWIRE", "Wire", icon!("wire"))),
                        RibbonItem::LargeTool(def("AEWIRENO", "Wire Numbers", icon!("wireno"))),
                        RibbonItem::LargeTool(def("AELADDER", "Insert Ladder", icon!("ladder"))),
                        RibbonItem::LabeledTool(def("AEDOTTEE", "Dot Tee Markers", icon!("dot_tee"))),
                        RibbonItem::LargeTool(def("AEMULTIBUS", "Multiple Bus", icon!("multibus"))),
                        RibbonItem::ToolGrid {
                            columns: vec![vec![
                                def("AESOURCE", "Source Arrow", icon!("signal_source")),
                                def("AEDESTINATION", "Destination Arrow", icon!("signal_destination")),
                                def("AEUPDATESIGREF", "Update Signal References", icon!("update_signals")),
                            ]],
                        },
                    ],
                },
                RibbonGroup {
                    title: "Edit Wires/Wire Numbers",
                    tools: vec![
                        RibbonItem::LabeledTool(def("AEEDITWIRENO", "Edit Wire Number", icon!("edit_wireno"))),
                        RibbonItem::LabeledTool(def("AEFIXWIRENO", "Fix Wire Numbers", icon!("wire_numbers_settings"))),
                        RibbonItem::LabeledTool(def("AEERASEWIRENUM", "Delete Wire Numbers", icon!("erase_wireno"))),
                        RibbonItem::LabeledTool(def("AERUNG", "Add Rung", icon!("rung"))),
                    ],
                },
                RibbonGroup {
                    title: "Reports",
                    tools: vec![
                        RibbonItem::LargeTool(def("AESCHEMATICREPORT", "Schematic Reports", icon!("report"))),
                        RibbonItem::LabeledTool(def("AEMISSINGCATREPORT", "Missing Catalog", icon!("missing_catalog"))),
                        RibbonItem::LargeTool(def("AEAUDIT", "Electrical Audit", icon!("audit"))),
                    ],
                },
            ]
        })
    }
}
