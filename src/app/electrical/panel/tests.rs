//! A paleta Componentes Elétricos em desenhos reais: linhas lidas do
//! desenho, estado mantido por guia de documento, ações executadas no desenho
//! dono do componente e atualização pelo gancho pós-commit.

use super::*;
use crate::ui::messages::{HistoryMsg, TabMsg};
use crate::ui::window::electrical_panel::{branches, filtered, listed, GroupBy, Node};
use el::geom::p;
use ocs_electrical as el;

/// Um novo desenho numa guia própria (o caminho da guia Novo), tornado atual;
/// retorna o id da guia.
fn new_drawing(app: &mut OpenCADStudio) -> u64 {
    let tabs = app.tabs.len();
    let _ = app.update(Message::Tab(TabMsg::New));
    assert_eq!(app.tabs.len(), tabs + 1, "a tab of its own");
    app.tabs[app.active_tab].id
}

fn index_of(app: &OpenCADStudio, id: u64) -> usize {
    app.tabs.iter().position(|tab| tab.id == id).expect("the drawing is open")
}

/// Insere o componente `symbol` com a tag `tag` em `x` no desenho `id`, na
/// instalação `inst` e localização `loc`; retorna sua chave.
fn insert(app: &mut OpenCADStudio, id: u64, symbol: &str, tag: &str, x: f64, inst: &str, loc: &str) -> u64 {
    let i = index_of(app, id);
    let before: Vec<u64> = app.electrical_snapshot(i).schematic.components.iter().map(|c| c.key).collect();
    app.electrical(
        i,
        Request::InsertComponent {
            symbol: symbol.into(),
            at: p(x, 0.0),
            values: vec![
                ("TAG1".into(), tag.into()),
                ("DESC1".into(), format!("{tag} DESC")),
                ("INST".into(), inst.into()),
                ("LOC".into(), loc.into()),
            ],
        },
    );
    app.finish_all_pending_history();
    app.electrical_snapshot(i)
        .schematic
        .components
        .iter()
        .map(|c| c.key)
        .find(|key| !before.contains(key))
        .expect("the new component")
}

/// As linhas que a paleta mostra para o desenho `id`.
fn shown(app: &OpenCADStudio, id: u64) -> Rc<Vec<ComponentRow>> {
    tab_rows(&app.tabs[index_of(app, id)])
}

fn state(app: &OpenCADStudio, id: u64) -> &DocState {
    &app.tabs[index_of(app, id)].electrical.panel.state
}

fn send(app: &mut OpenCADStudio, msg: ElectricalPanelMsg) {
    let _ = app.update(Message::ElectricalPanel(msg));
}

fn selected(app: &OpenCADStudio, id: u64) -> Vec<u64> {
    app.tabs[index_of(app, id)]
        .scene
        .session
        .selection_set
        .selected
        .iter()
        .map(|h| h.value())
        .collect()
}

fn close(app: &mut OpenCADStudio, id: u64) {
    let i = index_of(app, id);
    app.tabs[i].dirty = false;
    let _ = app.update(Message::Tab(TabMsg::Close(id)));
    assert!(app.tabs.iter().all(|tab| tab.id != id), "the drawing closed");
}

/// Dois desenhos: A com uma bobina e um botão de pressão em PLANT, B com uma
/// lâmpada de sinalização na sua própria instalação. B é o atual; nada está
/// selecionado. Os códigos de família seguem o padrão do desenho (IEC por padrão: `K`, `S`).
fn two_drawings() -> (OpenCADStudio, u64, u64, u64, u64) {
    let mut app = OpenCADStudio::new_for_test();
    let a = new_drawing(&mut app);
    let coil = insert(&mut app, a, "HCR1", "CR1", 50.0, "PLANT", "MCC1");
    insert(&mut app, a, "HPB11", "PB1", 120.0, "PLANT", "DESK");
    let b = new_drawing(&mut app);
    assert_ne!(a, b, "two drawings");
    let light = insert(&mut app, b, "HLT1", "LT9", 50.0, "SHED", "BOX");
    assert_eq!(app.tabs[app.active_tab].id, b);
    // Inserir seleciona o novo componente; começa sem nada selecionado.
    for tab in &mut app.tabs {
        tab.scene.session.selection_set.selected.clear();
    }
    (app, a, b, coil, light)
}

#[test]
fn the_rows_and_the_tree_come_from_the_drawing() {
    let (app, a, b, coil, light) = two_drawings();
    let rows = shown(&app, a);
    let tags: Vec<(&str, &str, &str)> =
        rows.iter().map(|r| (r.tag.as_str(), r.installation.as_str(), r.location.as_str())).collect();
    assert!(tags.contains(&("CR1", "PLANT", "MCC1")), "{tags:?}");
    assert!(tags.contains(&("PB1", "PLANT", "DESK")), "{tags:?}");
    // Cada linha carrega seu código de família, um por tipo de dispositivo.
    let families: Vec<&str> = rows.iter().map(|r| r.family.as_str()).collect();
    assert!(families.iter().all(|f| !f.is_empty()) && families[0] != families[1], "{families:?}");
    assert_eq!(rows.len(), 2);
    let cr = rows.iter().find(|r| r.key == coil).expect("the coil by its handle");
    assert_eq!(cr.description, "CR1 DESC");
    assert_eq!(cr.symbol, "HCR1");
    // B lista só o seu próprio componente.
    let rows_b = shown(&app, b);
    assert_eq!(rows_b.iter().map(|r| r.key).collect::<Vec<_>>(), vec![light]);

    // A árvore de A: uma instalação sobre duas localizações.
    let st = state(&app, a);
    let visible = filtered(&rows, "");
    let tree: Vec<(u16, String, usize)> =
        branches(&visible, st).into_iter().map(|b| (b.depth, b.label, b.count)).collect();
    assert_eq!(tree, vec![(0, "PLANT".into(), 2), (1, "DESK".into(), 1), (1, "MCC1".into(), 1)]);
}

#[test]
fn the_filter_narrows_the_list() {
    let (mut app, a, _b, coil, _light) = two_drawings();
    send(&mut app, ElectricalPanelMsg::Filter { doc: a, text: "mcc".into() });
    let rows = shown(&app, a);
    let st = state(&app, a);
    let visible = filtered(&rows, &st.filter);
    assert_eq!(listed(&visible, st).iter().map(|r| r.key).collect::<Vec<_>>(), vec![coil]);
    // Por família, escolher um ramo de família lista seus componentes.
    send(&mut app, ElectricalPanelMsg::Filter { doc: a, text: String::new() });
    send(&mut app, ElectricalPanelMsg::GroupBy { doc: a, group_by: GroupBy::Family });
    let pb_family = rows.iter().find(|r| r.tag == "PB1").map(|r| r.family.clone()).expect("PB1");
    send(&mut app, ElectricalPanelMsg::ChooseNode { doc: a, node: Some(Node::Family(pb_family)) });
    let st = state(&app, a);
    let visible = filtered(&rows, &st.filter);
    let tags: Vec<&str> = listed(&visible, st).iter().map(|r| r.tag.as_str()).collect();
    assert_eq!(tags, vec!["PB1"]);
}

#[test]
fn each_drawing_keeps_its_own_filter_folds_and_selection() {
    let (mut app, a, b, coil, light) = two_drawings();
    send(&mut app, ElectricalPanelMsg::Filter { doc: a, text: "CR".into() });
    send(&mut app, ElectricalPanelMsg::Fold { doc: a, node: Node::Installation("PLANT".into()) });
    send(&mut app, ElectricalPanelMsg::Select { doc: a, key: coil });
    send(&mut app, ElectricalPanelMsg::Select { doc: b, key: light });
    // O estado de A nunca aparece em B.
    let sb = state(&app, b);
    assert_eq!(sb.filter, "");
    assert!(sb.folded.is_empty());
    assert_eq!(sb.selected, Some(light));
    // Mudar para A mostra o estado e as linhas de A, e de volta, os de B.
    let _ = app.update(Message::Tab(TabMsg::Switch(index_of(&app, a))));
    assert_eq!(app.tabs[app.active_tab].id, a);
    let sa = state(&app, a);
    assert_eq!(sa.filter, "CR");
    assert!(sa.folded.contains(&Node::Installation("PLANT".into())));
    assert_eq!(sa.selected, Some(coil));
    let _ = app.update(Message::Tab(TabMsg::Switch(index_of(&app, b))));
    assert_eq!(state(&app, b).filter, "");
    assert_eq!(shown(&app, b).len(), 1);
}

#[test]
fn drawn_for_another_drawing_the_pallet_reads_it_again() {
    let (mut app, a, b, _coil, _light) = two_drawings();
    let _ = app.dock_set_open(COMPONENTS, true);
    let chrome = crate::ui::dock::Chrome::default();
    let ia = index_of(&app, a);
    let ib = index_of(&app, b);
    let _ = app.electrical_panel_view(ElectricalPanelKind::Components, &app.tabs[ib], 300.0, chrome);
    assert!(app.tabs[ib].electrical.panel.state.rows.borrow().is_some(), "B was read");
    let _ = app.electrical_panel_view(ElectricalPanelKind::Components, &app.tabs[ia], 300.0, chrome);
    assert!(app.tabs[ia].electrical.panel.state.rows.borrow().is_some(), "A was read");
    // De volta a B: seu cache é descartado e lido de novo.
    let before = tab_rows(&app.tabs[ib]);
    let _ = app.electrical_panel_view(ElectricalPanelKind::Components, &app.tabs[ib], 300.0, chrome);
    assert!(!Rc::ptr_eq(&before, &tab_rows(&app.tabs[ib])), "B read again");
}

#[test]
fn the_pallet_follows_edits_and_undo_through_the_commit_hook() {
    let (mut app, a, b, _coil, _light) = two_drawings();
    let _ = app.dock_set_open(COMPONENTS, true);
    let _ = app.update(Message::Tab(TabMsg::Switch(index_of(&app, a))));
    let first = shown(&app, a);
    assert_eq!(first.len(), 2);
    // Desenho sem mudança: as mesmas linhas, sem nova leitura.
    assert!(Rc::ptr_eq(&first, &shown(&app, a)));
    let b_rows = shown(&app, b);
    insert(&mut app, a, "HLT1", "LT5", 180.0, "PLANT", "DESK");
    assert_eq!(shown(&app, a).len(), 3, "the new component shows");
    assert!(Rc::ptr_eq(&b_rows, &shown(&app, b)), "the other drawing is not read again");
    let _ = app.update(Message::History(HistoryMsg::Undo));
    assert_eq!(shown(&app, a).len(), 2, "UNDO takes it out of the pallet");
}

#[test]
fn cached_rows_follow_attribute_edits_undo_and_redo_without_touching_another_tab() {
    let (mut app, a, b, coil, _light) = two_drawings();
    let ia = index_of(&app, a);
    app.active_tab = ia;
    let original = shown(&app, a);
    let b_rows = shown(&app, b);
    app.electrical(ia, Request::EditComponent {
        key: coil,
        values: vec![("DESC1".into(), "UPDATED DESCRIPTION".into())],
    });
    app.finish_all_pending_history();
    let edited = shown(&app, a);
    assert!(!Rc::ptr_eq(&original, &edited));
    assert_eq!(edited.iter().find(|r| r.key == coil).unwrap().description, "UPDATED DESCRIPTION");
    assert!(Rc::ptr_eq(&b_rows, &shown(&app, b)));
    let _ = app.update(Message::History(HistoryMsg::Undo));
    assert_eq!(shown(&app, a).iter().find(|r| r.key == coil).unwrap().description, "CR1 DESC");
    let _ = app.update(Message::History(HistoryMsg::Redo));
    assert_eq!(shown(&app, a).iter().find(|r| r.key == coil).unwrap().description, "UPDATED DESCRIPTION");
    assert!(Rc::ptr_eq(&b_rows, &shown(&app, b)));
}

#[test]
fn zoom_to_runs_on_the_drawing_that_owns_the_component() {
    let (mut app, a, b, coil, _light) = two_drawings();
    let ib = index_of(&app, b);
    app.tabs[ib].scene.session.selection_set.selected.clear();
    // B é o atual; o item foi desenhado para A.
    send(&mut app, ElectricalPanelMsg::ZoomTo { doc: a, key: coil });
    assert_eq!(app.tabs[app.active_tab].id, a, "A comes forward");
    assert_eq!(selected(&app, a), vec![coil]);
    assert!(selected(&app, b).is_empty(), "nothing happened on B");
    assert_eq!(state(&app, a).selected, Some(coil));
}

#[test]
fn edit_component_opens_its_dialog_on_the_owner_drawing() {
    let (mut app, a, b, coil, _light) = two_drawings();
    send(&mut app, ElectricalPanelMsg::Edit { doc: a, key: coil });
    let ia = index_of(&app, a);
    assert_eq!(app.active_tab, ia);
    assert_eq!(app.tabs[ia].active_cmd.as_ref().map(|c| c.name()), Some("AEEDITCOMPONENT"));
    assert!(app.tabs[index_of(&app, b)].active_cmd.is_none());
    // Enquanto um comando roda lá, Editar é recusado em vez de substituí-lo.
    send(&mut app, ElectricalPanelMsg::Edit { doc: a, key: coil });
    assert_eq!(app.tabs[ia].active_cmd.as_ref().map(|c| c.name()), Some("AEEDITCOMPONENT"));
}

#[test]
fn a_component_the_drawing_lost_is_not_acted_on() {
    let (mut app, a, _b, coil, _light) = two_drawings();
    send(&mut app, ElectricalPanelMsg::Select { doc: a, key: coil });
    let ia = index_of(&app, a);
    app.electrical(ia, Request::EraseComponents(vec![coil]));
    app.finish_all_pending_history();
    app.tabs[ia].scene.session.selection_set.selected.clear();
    let active = app.active_tab;
    send(&mut app, ElectricalPanelMsg::ZoomTo { doc: a, key: coil });
    assert_eq!(app.active_tab, active, "no tab switch for a gone component");
    assert!(selected(&app, a).is_empty());
    assert_eq!(state(&app, a).selected, None, "the lost selection is dropped");
}

#[test]
fn a_closed_drawing_takes_its_state_and_drops_its_messages() {
    let (mut app, a, b, coil, light) = two_drawings();
    send(&mut app, ElectricalPanelMsg::Filter { doc: a, text: "CR".into() });
    send(&mut app, ElectricalPanelMsg::Select { doc: b, key: light });
    close(&mut app, a);
    let active = app.tabs[app.active_tab].id;
    // Mensagens desenhadas para A antes de ela fechar chegam tarde: não fazem nada.
    send(&mut app, ElectricalPanelMsg::Filter { doc: a, text: "X".into() });
    send(&mut app, ElectricalPanelMsg::ZoomTo { doc: a, key: coil });
    send(&mut app, ElectricalPanelMsg::Edit { doc: a, key: coil });
    assert_eq!(app.tabs[app.active_tab].id, active);
    assert!(app.tabs.iter().all(|tab| tab.active_cmd.is_none()));
    let sb = state(&app, b);
    assert_eq!(sb.filter, "");
    assert_eq!(sb.selected, Some(light));
}

#[test]
fn aecomponentview_opens_the_pallet_and_the_dock_closes_it() {
    let mut app = OpenCADStudio::new_for_test();
    new_drawing(&mut app);
    assert!(!app.dock_panel_wanted(COMPONENTS));
    let _ = app.update(Message::Command("AECOMPONENTVIEW".into()));
    assert!(app.dock_panel_wanted(COMPONENTS));
    assert!(app.dock_ui.dock.is_placed(COMPONENTS), "docked where pallets open");
    let _ = app.dock_set_open(COMPONENTS, false);
    assert!(!app.dock_panel_wanted(COMPONENTS));
}

/// Regressão: B tem o AEPROPERTIES aberto com valores ainda não confirmados e
/// o usuário está em A, que está ocioso. Editar Componente (e Zoom para) na
/// paleta de A não pode tomar o lugar da caixa de diálogo de B: há uma caixa
/// de diálogo para o programa inteiro.
#[test]
fn an_open_dialog_of_another_drawing_is_not_replaced() {
    let (mut app, a, b, coil, _light) = two_drawings();
    let ib = index_of(&app, b);
    assert_eq!(app.active_tab, ib);
    let _ = app.update(Message::Command("AEPROPERTIES".into()));
    assert_eq!(app.tabs[ib].active_cmd.as_ref().map(|c| c.name()), Some("AEPROPERTIES"));
    {
        let dialog = app.plugins.plugin_dialog_state.as_mut().expect("B's dialog is open");
        assert_eq!(dialog.tab_id, Some(b));
        // Um valor digitado mas não confirmado.
        let field = dialog.text_values.keys().next().cloned().expect("a text field");
        dialog.text_values.insert(field, "UNCONFIRMED".into());
    }
    let before = app.plugins.plugin_dialog_state.clone();
    // O usuário vai para A, deixando aberta a caixa de diálogo de B.
    app.active_tab = index_of(&app, a);
    let ia = app.active_tab;
    assert!(app.tabs[ia].active_cmd.is_none(), "A is idle");

    send(&mut app, ElectricalPanelMsg::Edit { doc: a, key: coil });
    send(&mut app, ElectricalPanelMsg::ZoomTo { doc: a, key: coil });

    assert_eq!(app.plugins.plugin_dialog_state, before, "B's dialog, values and owner are intact");
    assert_eq!(app.tabs[ib].active_cmd.as_ref().map(|c| c.name()), Some("AEPROPERTIES"), "B's command stays");
    assert!(app.tabs[ia].active_cmd.is_none(), "no editor was opened on A");
    assert!(selected(&app, a).is_empty(), "no zoom/selection on A");
    assert_eq!(app.active_tab, ia);
    // A recusa é informada na linha de comando.
    let said = format!("{:?}", app.command_line.history);
    assert!(said.contains("Finish or cancel the open dialog first."), "{said}");
}
