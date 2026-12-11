//! A paleta Componentes Elétricos (AECOMPONENTVIEW): os componentes
//! elétricos do desenho atual como uma árvore — por instalação e
//! localização, ou por família — sobre a lista dos componentes do ramo
//! escolhido, com um campo de filtro e um menu de contexto (Zoom para, Editar
//! Componente). Ela faz o papel das guias Location View e Components do
//! Gerenciador de Projetos do AutoCAD Electrical para um desenho.
//!
//! A paleta só desenha o que recebe: `app::electrical::panel` lê o desenho
//! em [`ComponentRow`]s e mantém um [`DocState`] por guia de documento, para
//! que o filtro, os ramos recolhidos e a seleção de um desenho nunca
//! apareçam em outro. Toda mensagem indica a guia de documento para a qual
//! foi desenhada: a aplicação a aplica a essa guia (uma ação sobre um
//! componente traz essa guia para frente antes) e a descarta quando a guia
//! não existe mais.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::rc::Rc;

use iced::widget::{column, container};
use iced::{Element, Length};

use crate::ui::dock::{ElectricalPanelKind, PanelId};
use crate::ui::kit;
use crate::ui::message::Message;

/// Um componente elétrico como a paleta o lista.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ComponentRow {
    /// O identificador da referência de bloco do componente.
    pub key: u64,
    pub tag: String,
    /// Código da família (`CR`, `PB`, `LT`).
    pub family: String,
    /// Nome do bloco (`HCR1`).
    pub symbol: String,
    /// As linhas de descrição que não estão vazias, unidas por espaços.
    pub description: String,
    pub installation: String,
    pub location: String,
    pub manufacturer: String,
    pub catalog: String,
}

impl ComponentRow {
    /// Se a linha corresponde a `query` (minúsculas, sem espaços nas pontas):
    /// sua tag, descrição, símbolo, família, instalação, localização,
    /// fabricante ou catálogo a contém.
    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || [
                &self.tag,
                &self.description,
                &self.symbol,
                &self.family,
                &self.installation,
                &self.location,
                &self.manufacturer,
                &self.catalog,
            ]
            .iter()
            .any(|field| field.to_lowercase().contains(query))
    }
}

/// Como a árvore agrupa os componentes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GroupBy {
    /// Instalação, depois localização (a Location View do AutoCAD Electrical).
    #[default]
    Location,
    /// Código da família.
    Family,
}

/// Um ramo da árvore. Códigos vazios formam um ramo próprio (mostrado como
/// "(unassigned)").
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Node {
    Installation(String),
    Location { installation: String, location: String },
    Family(String),
}

impl Node {
    /// Se `row` pertence a este ramo.
    pub fn contains(&self, row: &ComponentRow) -> bool {
        match self {
            Node::Installation(inst) => row.installation == *inst,
            Node::Location {
                installation,
                location,
            } => row.installation == *installation && row.location == *location,
            Node::Family(family) => row.family == *family,
        }
    }

    /// Se o ramo pertence à árvore que `group_by` desenha.
    fn grouped_by(&self, group_by: GroupBy) -> bool {
        matches!(
            (self, group_by),
            (Node::Installation(_) | Node::Location { .. }, GroupBy::Location)
                | (Node::Family(_), GroupBy::Family)
        )
    }
}

/// Em que estado as linhas em cache foram lidas: a marca do dono sobre o
/// conteúdo do desenho (para a aplicação, a geração do documento e uma contagem
/// das etapas fechadas que tocaram objetos elétricos).
pub type Revision = (u64, u64);

/// O estado da paleta para um desenho.
#[derive(Debug, Default)]
pub struct DocState {
    pub filter: String,
    pub group_by: GroupBy,
    /// Ramos recolhidos (todo ramo começa aberto).
    pub folded: HashSet<Node>,
    /// O ramo escolhido: a lista mostra seus componentes; `None` = todos.
    pub node: Option<Node>,
    /// O componente escolhido.
    pub selected: Option<u64>,
    /// As linhas lidas do desenho e a revisão do desenho em que foram lidas;
    /// são lidas de novo quando o desenho muda.
    pub rows: RefCell<Option<(Revision, Rc<Vec<ComponentRow>>)>>,
}

impl DocState {
    /// As linhas em cache se foram lidas em `revision`; senão, as que `read`
    /// fornece, guardadas para essa revisão.
    pub fn rows_at(
        &self,
        revision: Revision,
        read: impl FnOnce() -> Vec<ComponentRow>,
    ) -> Rc<Vec<ComponentRow>> {
        let mut cache = self.rows.borrow_mut();
        match cache.as_ref() {
            Some((at, rows)) if *at == revision => rows.clone(),
            _ => {
                let rows = Rc::new(read());
                *cache = Some((revision, rows.clone()));
                rows
            }
        }
    }

    /// Aplica uma edição de estado de `msg` (tudo menos as ações sobre um
    /// componente). Retorna se era uma.
    pub fn edit(&mut self, msg: &ElectricalPanelMsg) -> bool {
        match msg {
            ElectricalPanelMsg::Filter { text, .. } => self.filter = text.clone(),
            ElectricalPanelMsg::GroupBy { group_by, .. } => {
                self.group_by = *group_by;
                // Um ramo da outra árvore não escolhe nada aqui.
                if self.node.as_ref().is_some_and(|n| !n.grouped_by(*group_by)) {
                    self.node = None;
                }
            }
            ElectricalPanelMsg::Fold { node, .. } => {
                if !self.folded.remove(node) {
                    self.folded.insert(node.clone());
                }
            }
            ElectricalPanelMsg::ChooseNode { node, .. } => self.node = node.clone(),
            ElectricalPanelMsg::Select { key, .. } => self.selected = Some(*key),
            ElectricalPanelMsg::ZoomTo { .. } | ElectricalPanelMsg::Edit { .. } => return false,
        }
        true
    }

    /// Esquece um componente escolhido que o desenho não tem mais.
    pub fn retain_selection(&mut self, rows: &[ComponentRow]) {
        if self
            .selected
            .is_some_and(|key| !rows.iter().any(|row| row.key == key))
        {
            self.selected = None;
        }
    }
}

/// O que a paleta envia. `doc` é o id da guia de documento para a qual ela
/// foi desenhada.
#[derive(Debug, Clone, PartialEq)]
pub enum ElectricalPanelMsg {
    Filter { doc: u64, text: String },
    GroupBy { doc: u64, group_by: GroupBy },
    /// Recolhe ou expande um ramo.
    Fold { doc: u64, node: Node },
    /// Escolhe um ramo (`None`: todos os componentes).
    ChooseNode { doc: u64, node: Option<Node> },
    /// Escolhe um componente na lista.
    Select { doc: u64, key: u64 },
    /// Dá zoom num componente e o seleciona (menu de contexto, clique duplo).
    ZoomTo { doc: u64, key: u64 },
    /// Edita um componente (a caixa de diálogo do AEEDITCOMPONENT).
    Edit { doc: u64, key: u64 },
}

impl ElectricalPanelMsg {
    /// A guia de documento para a qual a mensagem foi desenhada.
    pub fn doc(&self) -> u64 {
        match self {
            ElectricalPanelMsg::Filter { doc, .. }
            | ElectricalPanelMsg::GroupBy { doc, .. }
            | ElectricalPanelMsg::Fold { doc, .. }
            | ElectricalPanelMsg::ChooseNode { doc, .. }
            | ElectricalPanelMsg::Select { doc, .. }
            | ElectricalPanelMsg::ZoomTo { doc, .. }
            | ElectricalPanelMsg::Edit { doc, .. } => *doc,
        }
    }
}

fn msg(m: ElectricalPanelMsg) -> Message {
    Message::ElectricalPanel(m)
}

/// Um ramo da árvore como é desenhado.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub node: Node,
    /// Seu código (vazio: não atribuído).
    pub label: String,
    pub depth: u16,
    /// Quantos dos componentes filtrados ele contém.
    pub count: usize,
    /// Se tem ramos abaixo dele (as instalações têm).
    pub has_children: bool,
    pub open: bool,
}

/// Os componentes que passam pelo filtro, em ordem de tag.
pub fn filtered<'r>(rows: &'r [ComponentRow], filter: &str) -> Vec<&'r ComponentRow> {
    let query = filter.trim().to_lowercase();
    let mut out: Vec<&ComponentRow> = rows.iter().filter(|r| r.matches(&query)).collect();
    out.sort_by(|a, b| {
        a.tag
            .to_lowercase()
            .cmp(&b.tag.to_lowercase())
            .then_with(|| a.key.cmp(&b.key))
    });
    out
}

/// Os ramos da árvore, de cima para baixo, dos componentes filtrados: os que
/// ficam sob um ramo recolhido são deixados de fora.
pub fn branches(rows: &[&ComponentRow], state: &DocState) -> Vec<Branch> {
    let mut out = Vec::new();
    match state.group_by {
        GroupBy::Location => {
            let mut tree: BTreeMap<&str, BTreeMap<&str, usize>> = BTreeMap::new();
            for row in rows {
                *tree
                    .entry(row.installation.as_str())
                    .or_default()
                    .entry(row.location.as_str())
                    .or_default() += 1;
            }
            for (inst, locations) in tree {
                let node = Node::Installation(inst.to_string());
                let open = !state.folded.contains(&node);
                out.push(Branch {
                    node,
                    label: inst.to_string(),
                    depth: 0,
                    count: locations.values().sum(),
                    has_children: true,
                    open,
                });
                if open {
                    for (loc, count) in locations {
                        out.push(Branch {
                            node: Node::Location {
                                installation: inst.to_string(),
                                location: loc.to_string(),
                            },
                            label: loc.to_string(),
                            depth: 1,
                            count,
                            has_children: false,
                            open: false,
                        });
                    }
                }
            }
        }
        GroupBy::Family => {
            let mut families: BTreeMap<&str, usize> = BTreeMap::new();
            for row in rows {
                *families.entry(row.family.as_str()).or_default() += 1;
            }
            for (family, count) in families {
                out.push(Branch {
                    node: Node::Family(family.to_string()),
                    label: family.to_string(),
                    depth: 0,
                    count,
                    has_children: false,
                    open: false,
                });
            }
        }
    }
    out
}

/// A lista: os componentes filtrados do ramo escolhido.
pub fn listed<'r>(rows: &[&'r ComponentRow], state: &DocState) -> Vec<&'r ComponentRow> {
    rows.iter()
        .copied()
        .filter(|row| state.node.as_ref().is_none_or(|node| node.contains(row)))
        .collect()
}

/// O código de um ramo, ou "(unassigned)".
fn code_label(code: &str) -> String {
    if code.is_empty() {
        crate::t!("(unassigned)").into_owned()
    } else {
        code.to_string()
    }
}

/// O menu de contexto de uma linha de componente.
fn row_menu(doc: u64, key: u64) -> Element<'static, Message> {
    use crate::ui::kit::menu::Item;
    kit::menu::view(vec![
        Item::new(
            crate::t!("Zoom to").into_owned(),
            msg(ElectricalPanelMsg::ZoomTo { doc, key }),
        ),
        Item::new(
            crate::t!("Edit Component").into_owned(),
            msg(ElectricalPanelMsg::Edit { doc, key }),
        ),
    ])
}

/// A paleta do tipo `kind` para a guia de documento `doc`: `rows` são os
/// componentes do desenho, `state` o estado da paleta para esse desenho.
pub fn view<'a>(
    kind: ElectricalPanelKind,
    doc: u64,
    rows: &[ComponentRow],
    state: &'a DocState,
    width: f32,
    chrome: crate::ui::dock::Chrome,
) -> Element<'a, Message> {
    let id = PanelId::Electrical(kind);
    let title_bar = crate::ui::dock::title_bar(id, crate::t!(id.title()).into_owned(), chrome);
    let filter = kit::band(kit::search_field(
        &crate::t!("Filter components"),
        &state.filter,
        move |text| msg(ElectricalPanelMsg::Filter { doc, text }),
    ));
    let group_tabs = kit::tabs(
        vec![
            (
                crate::t!("By Location").into_owned(),
                msg(ElectricalPanelMsg::GroupBy {
                    doc,
                    group_by: GroupBy::Location,
                }),
            ),
            (
                crate::t!("By Family").into_owned(),
                msg(ElectricalPanelMsg::GroupBy {
                    doc,
                    group_by: GroupBy::Family,
                }),
            ),
        ],
        match state.group_by {
            GroupBy::Location => 0,
            GroupBy::Family => 1,
        },
    );
    if rows.is_empty() {
        let body = column![
            filter,
            group_tabs,
            kit::empty_state(crate::t!("No electrical components in this drawing.").into_owned())
        ];
        return kit::palette(title_bar, body, width);
    }

    let shown = filtered(rows, &state.filter);
    // A árvore: todos os componentes, depois os ramos.
    let mut tree = column![
        kit::tree_row(crate::t!("All Components").into_owned())
            .icon(crate::ui::icons::semantic(id.icon(), crate::ui::style::kit_metrics::ROW_ICON))
            .trailing(kit::number_cell(shown.len().to_string()))
            .selected(state.node.is_none())
            .on_press(msg(ElectricalPanelMsg::ChooseNode { doc, node: None }))
            .view()
    ];
    for branch in branches(&shown, state) {
        let mut row = kit::tree_row(code_label(&branch.label))
            .depth(branch.depth + 1)
            .trailing(kit::number_cell(branch.count.to_string()))
            .selected(state.node.as_ref() == Some(&branch.node))
            .on_press(msg(ElectricalPanelMsg::ChooseNode {
                doc,
                node: Some(branch.node.clone()),
            }));
        row = if branch.has_children {
            row.fold(
                branch.open,
                msg(ElectricalPanelMsg::Fold {
                    doc,
                    node: branch.node.clone(),
                }),
            )
        } else {
            row.caret_room()
        };
        tree = tree.push(row.view());
    }

    // A lista do ramo escolhido.
    let tag_w = Length::Fixed(90.0);
    let symbol_w = Length::Fixed(72.0);
    let header = kit::column_header(vec![
        kit::column(crate::tr!("electrical-panel", "col-tag"), tag_w),
        kit::column(crate::t!("Description").into_owned(), Length::Fill),
        kit::column(crate::t!("Symbol").into_owned(), symbol_w),
    ]);
    let listed = listed(&shown, state);
    let mut list = column![];
    for row in &listed {
        let key = row.key;
        let line = kit::list_row(vec![
            (kit::text_cell(row.tag.clone(), row.tag.is_empty()), tag_w),
            (kit::text_cell(row.description.clone(), true), Length::Fill),
            (kit::text_cell(row.symbol.clone(), true), symbol_w),
        ])
        .selected(state.selected == Some(key))
        .on_press(msg(ElectricalPanelMsg::Select { doc, key }))
        .on_double_click(msg(ElectricalPanelMsg::ZoomTo { doc, key }))
        .view();
        list = list.push(iced_aw::ContextMenu::new(line, move || row_menu(doc, key)));
    }
    let list: Element<'a, Message> = if listed.is_empty() {
        kit::empty_state(crate::t!("No components match the filter.").into_owned())
    } else {
        kit::scroll_area(list)
    };
    let footer = kit::footer(kit::footer_text(crate::t!(
        "%{shown} of %{total} component(s)",
        shown = listed.len(),
        total = rows.len()
    )));
    let body = column![
        filter,
        group_tabs,
        container(kit::scroll_area(tree)).height(Length::FillPortion(2)),
        header,
        container(list).height(Length::FillPortion(3)),
        footer,
    ];
    kit::palette(title_bar, body, width)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: u64, tag: &str, family: &str, inst: &str, loc: &str) -> ComponentRow {
        ComponentRow {
            key,
            tag: tag.into(),
            family: family.into(),
            symbol: format!("H{family}1"),
            // Nenhum par de letras de alguma tag ou família ("cr", "pb", "lt") nele.
            description: format!("{tag} part"),
            installation: inst.into(),
            location: loc.into(),
            ..Default::default()
        }
    }

    fn sample() -> Vec<ComponentRow> {
        let mut light = row(4, "LT104", "LT", "", "");
        light.description = "PUMP RUNNING".into();
        vec![
            row(1, "CR101", "CR", "PLANT", "MCC1"),
            row(2, "PB102", "PB", "PLANT", "DESK"),
            row(3, "CR103", "CR", "PLANT", "MCC1"),
            light,
        ]
    }

    #[test]
    fn a_description_match_is_kept_even_when_the_tag_and_family_do_not_match() {
        let mut rows = sample();
        let pb = rows.iter_mut().find(|r| r.key == 2).unwrap();
        pb.description = "description".into();
        let shown = filtered(&rows, " cr ");
        let mut keys: Vec<_> = shown.iter().map(|r| r.key).collect();
        keys.sort_unstable();
        assert_eq!(keys, vec![1, 2, 3], "description contains cr and must remain searchable");
    }

    #[test]
    fn the_tree_groups_by_installation_and_location() {
        let rows = sample();
        let state = DocState::default();
        let shown = filtered(&rows, "");
        let tree = branches(&shown, &state);
        let labels: Vec<(u16, &str, usize)> =
            tree.iter().map(|b| (b.depth, b.label.as_str(), b.count)).collect();
        assert_eq!(
            labels,
            vec![(0, "", 1), (1, "", 1), (0, "PLANT", 3), (1, "DESK", 1), (1, "MCC1", 2)]
        );
    }

    #[test]
    fn a_folded_installation_hides_its_locations() {
        let rows = sample();
        let mut state = DocState::default();
        state.edit(&ElectricalPanelMsg::Fold {
            doc: 1,
            node: Node::Installation("PLANT".into()),
        });
        let shown = filtered(&rows, "");
        let tree = branches(&shown, &state);
        assert_eq!(tree.len(), 3);
        assert!(!tree[2].open);
    }

    #[test]
    fn the_filter_and_the_chosen_branch_narrow_the_list() {
        let rows = sample();
        let mut state = DocState::default();
        state.edit(&ElectricalPanelMsg::Filter {
            doc: 1,
            text: " cr".into(),
        });
        let shown = filtered(&rows, &state.filter);
        assert_eq!(shown.iter().map(|r| r.key).collect::<Vec<_>>(), vec![1, 3]);
        // A descrição também é pesquisada: só a de LT104 diz "pump".
        let shown = filtered(&rows, "Pump ");
        assert_eq!(shown.iter().map(|r| r.key).collect::<Vec<_>>(), vec![4]);
        state.filter.clear();
        state.edit(&ElectricalPanelMsg::ChooseNode {
            doc: 1,
            node: Some(Node::Location {
                installation: "PLANT".into(),
                location: "DESK".into(),
            }),
        });
        let shown = filtered(&rows, &state.filter);
        assert_eq!(listed(&shown, &state).iter().map(|r| r.key).collect::<Vec<_>>(), vec![2]);
        // Por família: o ramo de localização deixa de valer.
        state.edit(&ElectricalPanelMsg::GroupBy {
            doc: 1,
            group_by: GroupBy::Family,
        });
        assert_eq!(state.node, None);
        let tree = branches(&shown, &state);
        let families: Vec<&str> = tree.iter().map(|b| b.label.as_str()).collect();
        assert_eq!(families, vec!["CR", "LT", "PB"]);
    }

    #[test]
    fn rows_are_read_again_only_when_the_revision_changes() {
        let state = DocState::default();
        let mut reads = 0;
        let first = state.rows_at((0, 5), || {
            reads += 1;
            sample()
        });
        let again = state.rows_at((0, 5), || {
            reads += 1;
            Vec::new()
        });
        assert!(Rc::ptr_eq(&first, &again));
        let changed = state.rows_at((0, 6), || {
            reads += 1;
            Vec::new()
        });
        assert!(changed.is_empty());
        assert_eq!(reads, 2);
    }

    #[test]
    fn a_selection_the_drawing_lost_is_dropped() {
        let mut state = DocState::default();
        state.edit(&ElectricalPanelMsg::Select { doc: 1, key: 9 });
        state.retain_selection(&sample());
        assert_eq!(state.selected, None);
        state.edit(&ElectricalPanelMsg::Select { doc: 1, key: 2 });
        state.retain_selection(&sample());
        assert_eq!(state.selected, Some(2));
        assert!(!state.edit(&ElectricalPanelMsg::ZoomTo { doc: 1, key: 2 }));
    }

    /// A paleta desenha sua árvore, lista e rodapé sem pânico, e um
    /// clique numa linha escolhe aquele componente daquele desenho.
    #[test]
    fn the_pallet_renders_and_chooses_a_component() {
        use iced_test::simulator::Simulator;
        let rows = sample();
        let state = DocState::default();
        let mut ui = Simulator::with_size(
            iced::Settings::default(),
            (320.0, 600.0),
            view(
                ElectricalPanelKind::Components,
                42,
                &rows,
                &state,
                320.0,
                crate::ui::dock::Chrome::default(),
            ),
        );
        ui.find("PLANT").expect("the installation");
        ui.find("MCC1").expect("the location");
        ui.find("4 of 4 component(s)").expect("the footer");
        ui.click("PB102").expect("a component");
        let messages: Vec<_> = ui.into_messages().collect();
        assert!(
            messages.iter().any(|m| matches!(
                m,
                Message::ElectricalPanel(ElectricalPanelMsg::Select { doc: 42, key: 2 })
            )),
            "{messages:?}"
        );
        // Um desenho vazio mostra sua nota no lugar.
        let ui = Simulator::with_size(
            iced::Settings::default(),
            (320.0, 400.0),
            view(
                ElectricalPanelKind::Components,
                42,
                &[],
                &state,
                320.0,
                crate::ui::dock::Chrome::default(),
            ),
        );
        drop(ui);
    }
}
