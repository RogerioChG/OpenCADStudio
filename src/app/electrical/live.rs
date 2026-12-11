//! Conectividade por desenho, atualizada sob demanda após avisos pós-commit.
//! A leitura preserva as convenções de escadas, números de fio e sinais;
//! somente as diferenças entre modelos chegam ao índice espacial.
//! Os demais comportamentos automáticos da F2.1 continuam separados.

#[cfg(test)]
use std::cell::Cell;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::app::tab_document::DocumentTab;
use el::connectivity::{Delta, LiveSchematic};
use el::model::{Network, Schematic};

use document::{EntityType, Handle};
use ocs_electrical as el;

use super::drawing;
#[cfg(test)]
use crate::app::history::commit_hook::CommitOrigin;
use crate::app::history::commit_hook::{CommitDelta, CommitObserver};
use crate::app::OpenCADStudio;

/// O que o observador viu por último.
#[cfg(test)]
#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::app) struct LiveHit {
    pub tab_id: u64,
    pub origin: Option<CommitOrigin>,
    pub added: Vec<Handle>,
    pub modified: Vec<Handle>,
    pub removed: Vec<Handle>,
}

#[cfg(test)]
thread_local! {
    /// Deltas que tocaram objetos elétricos, nesta thread (a da interface).
    static HITS: Cell<u64> = const { Cell::new(0) };
    static LAST: RefCell<Option<LiveHit>> = const { RefCell::new(None) };
}

/// Quantos deltas tocaram objetos elétricos até agora.
#[cfg(test)]
pub(in crate::app) fn hits() -> u64 {
    HITS.with(Cell::get)
}

/// A parte elétrica do último delta que tocou objetos elétricos.
#[cfg(test)]
pub(in crate::app) fn last_hit() -> Option<LiveHit> {
    LAST.with(|last| last.borrow().clone())
}

/// `X?TERMnn`: um atributo de ponto de conexão.
fn is_connection_tag(tag: &str) -> bool {
    let b = tag.as_bytes();
    b.len() >= 7
        && b[0].eq_ignore_ascii_case(&b'X')
        && b[1].is_ascii_digit()
        && b[2..6].eq_ignore_ascii_case(b"TERM")
}

/// Se `e` é um objeto elétrico.
pub(in crate::app) fn is_electrical(e: &EntityType) -> bool {
    if e.common()
        .extended_data
        .get_record(el::record::APP)
        .is_some()
    {
        return true;
    }
    let EntityType::Insert(ins) = e else {
        return false;
    };
    let name = ins.block_name.trim();
    if name.eq_ignore_ascii_case(drawing::WD_M)
        || name.eq_ignore_ascii_case(drawing::DOT)
        || name
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("WD_WN"))
        || el::signals::signal_kind(name).is_some()
    {
        return true;
    }
    // Mesmo critério do leitor: tag ou símbolo ACADE com pontos de conexão.
    let tagged = ins.attributes.iter().any(|a| {
        ["TAG1", "TAG1F", "TAG2"]
            .iter()
            .any(|t| a.tag.eq_ignore_ascii_case(t))
    });
    tagged
        || (el::symbols::classify(name).is_some()
            && ins.attributes.iter().any(|a| is_connection_tag(&a.tag)))
}

const FULL_REBUILD_THRESHOLD: usize = 256;

/// Cache derivado: não altera o desenho, o histórico nem dados permanentes.
#[derive(Debug, Default)]
pub(super) struct ConnectivityState {
    live: Option<LiveSchematic>,
    generation: u64,
    builds: u64,
    deltas: u64,
    walked: usize,
    /// Avisos são dicas: a leitura também cobre alterações ainda sem commit.
    pending: HashSet<Handle>,
    tables_dirty: bool,
    /// Evita construir um índice vazio e comparar mapas em desenhos comuns.
    empty: bool,
}

impl ConnectivityState {
    /// A leitura completa também captura efeitos indiretos: mover um fio pode
    /// transferir seu número a outro, e editar uma seta pode mudar vários links.
    fn refresh(&mut self, s: &Schematic, generation: u64) {
        self.pending.clear();
        self.tables_dirty = false;
        if s.wires.is_empty() && s.components.is_empty() && s.links.is_empty() {
            self.empty = true;
            self.live = None;
            self.generation = generation;
            self.walked = 0;
            return;
        }
        self.empty = false;
        if self.live.is_none() || self.generation != generation {
            self.rebuild(s, generation);
            return;
        }
        let mut delta = Delta::default();
        if let Some(live) = &self.live {
            let old = live.schematic();
            let wires: HashMap<_, _> = old.wires.iter().map(|w| (w.key, w)).collect();
            let components: HashMap<_, _> = old.components.iter().map(|c| (c.key, c)).collect();
            let mut gone_w: HashSet<_> = wires.keys().copied().collect();
            let mut gone_c: HashSet<_> = components.keys().copied().collect();
            for w in &s.wires {
                gone_w.remove(&w.key);
                match wires.get(&w.key) {
                    None => delta.wires_added.push(w.clone()),
                    Some(old) if old.a != w.a || old.b != w.b || old.rail != w.rail => {
                        delta.wires_modified.push(w.clone())
                    }
                    _ => {}
                }
            }
            for c in &s.components {
                gone_c.remove(&c.key);
                match components.get(&c.key) {
                    None => delta.components_added.push(c.clone()),
                    Some(old) if old.pins != c.pins || old.passthrough != c.passthrough => {
                        delta.components_modified.push(c.clone())
                    }
                    _ => {}
                }
            }
            delta.wires_removed = gone_w.into_iter().collect();
            delta.components_removed = gone_c.into_iter().collect();
            if old.links != s.links {
                delta.links = Some(s.links.clone());
            }
        }
        let changed = delta.wires_added.len()
            + delta.wires_modified.len()
            + delta.wires_removed.len()
            + delta.components_added.len()
            + delta.components_modified.len()
            + delta.components_removed.len();
        // A diferença é exata mesmo antes do aviso pós-commit. Handles comuns
        // e mudanças de tabela não medem o tamanho da diferença elétrica.
        if changed > FULL_REBUILD_THRESHOLD {
            self.rebuild(s, generation);
        } else if let Some(live) = &mut self.live {
            if !delta.is_empty() {
                let builds = live.builds();
                self.walked = live.apply_delta(&delta);
                self.builds += live.builds() - builds;
                self.deltas += 1;
            }
            live.sync_attributes_and_order(s);
        }
    }

    fn rebuild(&mut self, s: &Schematic, generation: u64) {
        self.live = Some(LiveSchematic::new(s.clone()));
        self.generation = generation;
        self.builds += 1;
        self.walked = s.wires.len();
    }

    /// O motor já segue a ordem do desenho, inclusive depois de UNDO.
    fn networks(&self) -> Vec<Network> {
        if self.empty {
            return Vec::new();
        }
        self.live
            .as_ref()
            .expect("initialized connectivity")
            .networks()
    }
}

/// O instantâneo só lê os dados. A conectividade é consultada por quem pede
/// redes; referências cruzadas e configurações não pagam por um grafo.
pub(super) type NetworkSource = (Rc<RefCell<ConnectivityState>>, u64);

pub(super) fn snapshot(tab: &DocumentTab) -> drawing::Snapshot {
    let mut snapshot = drawing::read(&tab.scene.session.document);
    snapshot.live_state = Some((
        Rc::clone(&tab.electrical.connectivity),
        tab.document_generation,
    ));
    snapshot
}

pub(super) fn networks(
    state: &RefCell<ConnectivityState>,
    s: &Schematic,
    generation: u64,
) -> Vec<Network> {
    let mut state = state.borrow_mut();
    state.refresh(s, generation);
    state.networks()
}

fn observe(app: &mut OpenCADStudio, delta: &CommitDelta) {
    let Some(tab) = app.tabs.get(delta.tab).filter(|tab| tab.id == delta.tab_id) else {
        return;
    };
    {
        let mut state = tab.electrical.connectivity.borrow_mut();
        state.pending.extend(delta.touched());
        state.tables_dirty |= delta.structure_changed;
    }
    // A classificação e as listas de diagnóstico não custam nada em produção
    // quando o nível debug está desligado.
    if cfg!(test) || log::log_enabled!(log::Level::Debug) {
        let doc = &tab.scene.session.document;
        let now = |h: &Handle| doc.get_entity(*h).is_some_and(is_electrical);
        let then = |h: &Handle| delta.before(*h).is_some_and(|e| is_electrical(e));
        let added: Vec<_> = delta.added.iter().copied().filter(now).collect();
        let modified: Vec<_> = delta
            .modified
            .iter()
            .copied()
            .filter(|h| now(h) || then(h))
            .collect();
        let removed: Vec<_> = delta.removed.iter().copied().filter(then).collect();
        if added.is_empty() && modified.is_empty() && removed.is_empty() {
            return;
        }
        log::debug!(
            "electrical live: drawing {} {:?} touched +{} ~{} -{} electrical objects",
            delta.tab_id,
            delta.origin,
            added.len(),
            modified.len(),
            removed.len()
        );
        #[cfg(test)]
        {
            HITS.with(|hits| hits.set(hits.get() + 1));
            LAST.with(|last| {
                *last.borrow_mut() = Some(LiveHit {
                    tab_id: delta.tab_id,
                    origin: Some(delta.origin),
                    added,
                    modified,
                    removed,
                })
            });
        }
    }
}

inventory::submit!(CommitObserver {
    name: "electrical-live",
    notify: observe
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::electrical::Request;
    use crate::app::Message;
    use crate::ui::command_line::CommandLineMsg;
    use crate::ui::messages::{HistoryMsg, TabMsg};
    use el::geom::p;

    fn type_line(app: &mut OpenCADStudio, text: &str) {
        let _ = app.update(Message::CommandInput(text.to_string()));
        let _ = app.update(Message::CommandLine(CommandLineMsg::Submit));
    }

    /// Um desenho com uma bobina de relé; o gancho entregou sua inserção.
    fn with_coil() -> (OpenCADStudio, usize, Handle) {
        let mut app = OpenCADStudio::new_for_test();
        let _ = app.automation_op(r#"{"op":"new"}"#);
        let i = app.active_tab;
        app.electrical(
            i,
            Request::InsertComponent {
                symbol: "HCR1".into(),
                at: p(50.0, 0.0),
                values: vec![("TAG1".into(), "K1".into())],
            },
        );
        app.finish_all_pending_history();
        let snapshot = app.electrical_snapshot(i);
        let _ = snapshot.networks();
        let coil = snapshot.schematic.components[0].key;
        (app, i, Handle::new(coil))
    }

    /// Consulta real: o observador não constrói nem atualiza o índice.
    fn assert_incremental(app: &OpenCADStudio, i: usize) {
        let snapshot = app.electrical_snapshot(i);
        assert_eq!(
            snapshot.networks(),
            el::connectivity::Connectivity::build(&snapshot.schematic)
                .networks(&snapshot.schematic)
        );
        let xrefs = drawing::read_xrefs(&app.tabs[i].scene.session.document);
        assert!(xrefs.wires.is_empty() && xrefs.links.is_empty());
        assert_eq!(xrefs.components, snapshot.schematic.components);
        assert_eq!(xrefs.settings, snapshot.schematic.settings);
        assert_eq!(xrefs.ladders, snapshot.schematic.ladders);
        assert_eq!(
            el::xref::compute(&xrefs),
            el::xref::compute(&snapshot.schematic)
        );
        let state = app.tabs[i].electrical.connectivity.borrow();
        if let Some(live) = &state.live {
            assert_eq!(live.schematic().wires, snapshot.schematic.wires);
            assert_eq!(live.schematic().components, snapshot.schematic.components);
        }
    }

    fn add_wires(
        app: &mut OpenCADStudio,
        i: usize,
        segments: &[(el::geom::P2, el::geom::P2)],
    ) -> Vec<Handle> {
        app.el_undo(i, "AEWIRE");
        let entities = segments
            .iter()
            .map(|(a, b)| {
                let mut line = document::entities::Line::from_points(
                    super::super::v3(*a),
                    super::super::v3(*b),
                );
                line.common.layer = "WIRES".into();
                EntityType::Line(line)
            })
            .collect();
        let handles = app.el_add(i, entities);
        app.finish_all_pending_history();
        handles
    }

    #[test]
    fn incremental_observer_matches_full_build_through_edits_tees_and_replay() {
        let (mut app, i, coil) = with_coil();
        let builds = app.tabs[i].electrical.connectivity.borrow().builds;
        let pin = app.electrical_snapshot(i).schematic.components[0].pins[0];
        let wires = add_wires(&mut app, i, &[(p(0.0, 0.0), pin)]);
        assert_incremental(&app, i);
        add_wires(&mut app, i, &[(p(20.0, 0.0), p(20.0, -20.0))]);
        assert_incremental(&app, i);
        let networks = app.electrical_snapshot(i).networks();
        assert_eq!(networks.len(), 1, "a derivação em T deve unir os dois fios");
        assert_eq!(
            networks[0].pins.len(),
            1,
            "o primeiro pino começa conectado"
        );
        app.tabs[i].scene.select_entity(coil, false);
        for text in ["MOVE", "0,0", "10,0"] {
            type_line(&mut app, text);
        }
        assert_incremental(&app, i);
        assert!(
            app.electrical_snapshot(i).networks()[0].pins.is_empty(),
            "mover a bobina deve desconectar o pino"
        );
        app.el_undo(i, "ERASE");
        app.el_erase(i, &wires);
        app.finish_all_pending_history();
        assert_incremental(&app, i);
        for action in [
            HistoryMsg::Undo,
            HistoryMsg::Undo,
            HistoryMsg::Redo,
            HistoryMsg::Redo,
        ] {
            let _ = app.update(Message::History(action));
            assert_incremental(&app, i);
        }
        let state = app.tabs[i].electrical.connectivity.borrow();
        assert_eq!(state.builds, builds, "edições comuns devem aplicar deltas");
        assert!(
            state.deltas >= 7,
            "inserções, movimento, remoção e replay: {}",
            state.deltas
        );
    }

    #[test]
    fn generation_unobserved_wire_tables_and_unrelated_300_handles() {
        let (mut app, i, _) = with_coil();
        let builds = app.tabs[i].electrical.connectivity.borrow().builds;
        // Sem aviso, mas numa camada de fio real: exige delta, não build.
        let mut line = document::entities::Line::from_points(
            super::super::v3(p(0.0, 0.0)),
            super::super::v3(p(10.0, 0.0)),
        );
        line.common.layer = "WIRES".into();
        let h = app.tabs[i]
            .scene
            .session
            .document
            .add_entity(EntityType::Line(line))
            .unwrap();
        assert_incremental(&app, i);
        assert_eq!(app.tabs[i].electrical.connectivity.borrow().builds, builds);
        if let Some(EntityType::Line(line)) = app.tabs[i].scene.session.document.get_entity_mut(h) {
            line.end.y += 3.0;
        }
        assert_incremental(&app, i);
        assert_eq!(app.tabs[i].electrical.connectivity.borrow().builds, builds);
        app.tabs[i].document_generation += 1;
        assert_incremental(&app, i);
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().builds,
            builds + 1
        );
        let mut delta = CommitDelta {
            tab_id: app.tabs[i].id,
            tab: i,
            origin: CommitOrigin::Undo,
            added: vec![],
            modified: vec![],
            removed: vec![],
            before: vec![],
            structure_changed: true,
        };
        let reads = drawing::reads();
        observe(&mut app, &delta);
        assert_eq!(
            drawing::reads(),
            reads,
            "tabelas não causam leitura no observador"
        );
        assert_incremental(&app, i);
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().builds,
            builds + 1
        );
        delta.structure_changed = false;
        // Imagens anteriores presentes: isola o critério de 256 handles.
        for _ in 0..300 {
            let entity = EntityType::Line(document::entities::Line::default());
            let h = app.tabs[i]
                .scene
                .session
                .document
                .add_entity(entity)
                .unwrap();
            delta.modified.push(h);
            delta.before.push((
                h,
                std::sync::Arc::new(
                    app.tabs[i]
                        .scene
                        .session
                        .document
                        .get_entity(h)
                        .unwrap()
                        .clone(),
                ),
            ));
        }
        let reads = drawing::reads();
        observe(&mut app, &delta);
        assert_eq!(drawing::reads(), reads);
        assert_incremental(&app, i);
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().builds,
            builds + 1
        );
    }

    #[test]
    fn empty_drawing_never_builds_for_tables_or_many_plain_handles() {
        let mut app = OpenCADStudio::new_for_test();
        let _ = app.automation_op(r#"{"op":"new"}"#);
        let i = app.active_tab;
        assert_incremental(&app, i);
        let mut delta = CommitDelta {
            tab_id: app.tabs[i].id,
            tab: i,
            origin: CommitOrigin::Edit,
            added: vec![],
            modified: vec![],
            removed: vec![],
            before: vec![],
            structure_changed: true,
        };
        for _ in 0..300 {
            delta.added.push(
                app.tabs[i]
                    .scene
                    .session
                    .document
                    .add_entity(EntityType::Line(document::entities::Line::default()))
                    .unwrap(),
            );
        }
        let reads = drawing::reads();
        observe(&mut app, &delta);
        assert_eq!(drawing::reads(), reads);
        assert_incremental(&app, i);
        let state = app.tabs[i].electrical.connectivity.borrow();
        assert!(state.empty);
        assert_eq!(state.builds, 0);
    }

    #[test]
    fn reordered_wires_keep_the_full_build_pin_choice_at_an_unjoined_crossing() {
        let (app, i, _) = with_coil();
        let mut s = drawing::read(&app.tabs[i].scene.session.document).schematic;
        let point = s.components[0].pins[0];
        s.wires = vec![
            el::model::Wire {
                key: 1000,
                a: point.add(p(-5.0, 0.0)),
                b: point.add(p(5.0, 0.0)),
                rail: false,
                fixed: None,
                label: None,
                layer: "WIRES".into(),
            },
            el::model::Wire {
                key: 1001,
                a: point.add(p(0.0, -5.0)),
                b: point.add(p(0.0, 5.0)),
                rail: false,
                fixed: None,
                label: None,
                layer: "WIRES".into(),
            },
        ];
        let mut state = ConnectivityState::default();
        state.refresh(&s, 0);
        assert_eq!(state.networks(), s.networks());
        assert_eq!(state.networks().len(), 2, "cruzamento sem derivação");
        s.wires.swap(0, 1);
        state.refresh(&s, 0);
        assert_eq!(state.builds, 1, "só a ordem mudou");
        assert_eq!(state.networks(), s.networks());
    }

    #[test]
    fn each_tab_keeps_its_index_across_switches_and_reordering() {
        let (mut app, a, _) = with_coil();
        add_wires(&mut app, a, &[(p(0.0, 0.0), p(10.0, 0.0))]);
        let a_id = app.tabs[a].id;
        assert_incremental(&app, a);
        let builds = app.tabs[a].electrical.connectivity.borrow().builds;
        // O op de automação new substitui a aba atual; o teste precisa de
        // dois documentos independentes e das mensagens reais de troca.
        app.push_test_document();
        let b = app.tabs.len() - 1;
        assert_ne!(app.tabs[b].id, a_id);
        let _ = app.update(Message::Tab(TabMsg::Switch(b)));
        let _ = app.electrical_snapshot(b);
        add_wires(
            &mut app,
            b,
            &[(p(0.0, 0.0), p(10.0, 0.0)), (p(100.0, 0.0), p(110.0, 0.0))],
        );
        assert_incremental(&app, a);
        assert_incremental(&app, b);
        let _ = app.update(Message::Tab(TabMsg::Switch(a)));
        assert_eq!(app.electrical_snapshot(a).schematic.wires.len(), 1);
        let _ = app.update(Message::Tab(TabMsg::Switch(b)));
        assert_eq!(app.electrical_snapshot(b).schematic.wires.len(), 2);
        let _ = app.update(Message::Tab(TabMsg::Reorder {
            from: a,
            to: b,
            after: true,
        }));
        assert_eq!(app.tabs[b].id, a_id);
        let snapshot = app.electrical_snapshot(b);
        assert_eq!(snapshot.schematic.wires.len(), 1);
        assert_eq!(snapshot.networks(), snapshot.schematic.networks());
        assert_eq!(app.tabs[b].electrical.connectivity.borrow().builds, builds);
    }

    #[test]
    fn actual_el_requests_split_wires_fixed_numbers_signals_terminals_and_batch_undo() {
        let (mut app, i, _) = with_coil();
        app.electrical(
            i,
            Request::InsertLadder(el::ladder::Ladder {
                origin: p(0.0, 0.0),
                width: 200.0,
                spacing: 20.0,
                rungs: 4,
                first_ref: 100,
                increment: 1,
                show_refs: true,
                draw_rungs: true,
                phases: 1,
            }),
        );
        assert_incremental(&app, i);
        let before = app.electrical_snapshot(i).schematic.wires.len();
        let builds = app.tabs[i].electrical.connectivity.borrow().builds;
        let reads = drawing::reads();
        app.electrical(
            i,
            Request::InsertComponent {
                symbol: "HCR1".into(),
                at: p(100.0, -20.0),
                values: vec![("TAG1".into(), "K2".into())],
            },
        );
        // AECOMPONENT passa por el_request e consulta xrefs antes do commit.
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().builds,
            builds,
            "xref não constrói o grafo"
        );
        assert!(drawing::reads() > reads);
        assert_eq!(app.electrical_snapshot(i).schematic.wires.len(), before + 1);
        assert_incremental(&app, i);
        app.electrical(
            i,
            Request::InsertComponent {
                symbol: "HT0001".into(),
                at: p(40.0, -40.0),
                values: vec![
                    ("TAGSTRIP".into(), "TB1".into()),
                    ("TERM01".into(), "1".into()),
                ],
            },
        );
        assert_incremental(&app, i);
        assert!(app
            .electrical_snapshot(i)
            .schematic
            .components
            .iter()
            .any(|c| c.passthrough));
        let before_numbering = app.tabs[i].electrical.connectivity.borrow().deltas;
        app.electrical(
            i,
            Request::WireNumbers {
                all: true,
                fixed: true,
            },
        );
        assert_incremental(&app, i);
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().deltas,
            before_numbering,
            "números fixados só atualizam atributos"
        );
        assert!(app
            .electrical_snapshot(i)
            .schematic
            .wires
            .iter()
            .any(|w| w.fixed.is_some()));
        let deltas = app.tabs[i].electrical.connectivity.borrow().deltas;
        app.electrical(
            i,
            Request::WireNumbers {
                all: true,
                fixed: true,
            },
        );
        assert_incremental(&app, i);
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().deltas,
            deltas,
            "só atributos não alteram a grade"
        );
        let number = app.electrical_snapshot(i).wire_numbers[0].handle.value();
        app.electrical(
            i,
            Request::EditWireNumber {
                key: number,
                text: "FIX-42".into(),
                fixed: true,
            },
        );
        assert_incremental(&app, i);
        assert!(app
            .electrical_snapshot(i)
            .schematic
            .wires
            .iter()
            .any(|w| w.fixed.as_deref() == Some("FIX-42")));
        assert_eq!(app.tabs[i].electrical.connectivity.borrow().deltas, deltas);
        add_wires(
            &mut app,
            i,
            &[
                (p(300.0, 0.0), p(330.0, 0.0)),
                (p(400.0, 0.0), p(430.0, 0.0)),
            ],
        );
        let separate = app.electrical_snapshot(i).networks().len();
        for (kind, at) in [
            (el::signals::SignalKind::Source, p(330.0, 0.0)),
            (el::signals::SignalKind::Destination, p(400.0, 0.0)),
        ] {
            app.signal(
                i,
                super::super::signals::SigRequest::Insert {
                    kind,
                    at,
                    side: 1,
                    code: "SIG-LIVE".into(),
                    desc: String::new(),
                },
            );
            assert_incremental(&app, i);
        }
        assert_eq!(app.signal_snapshot(i).networks().len(), separate - 1);
        // Vários pedidos e avisos pendentes: histórico fecha tudo na fronteira.
        app.finish_all_pending_history();
        let before_batch = app.electrical_snapshot(i);
        let steps = app.tabs[i].history.undo_stack.step_labels(None).len();
        let key = app
            .electrical_snapshot(i)
            .schematic
            .components
            .iter()
            .find(|c| c.tag == "K2")
            .unwrap()
            .key;
        app.electrical(
            i,
            Request::EditComponent {
                key,
                values: vec![("DESC1".into(), "EDITADO".into())],
            },
        );
        app.electrical(i, Request::Retag);
        app.electrical(i, Request::EraseComponents(vec![key]));
        app.finish_all_pending_history();
        assert_incremental(&app, i);
        let batch = app.tabs[i].history.undo_stack.step_labels(None).len() - steps;
        assert!(batch >= 2);
        let _ = app.update(Message::History(HistoryMsg::UndoMany(batch)));
        assert_incremental(&app, i);
        let restored = app.electrical_snapshot(i);
        // UNDO pode reinserir handles ao fim do documento. O conteúdo deve
        // voltar por chave; assert_incremental já conferiu a ordem atual do
        // cache contra a ordem real do desenho, sem impor a ordem histórica.
        let mut expected_wires = before_batch.schematic.wires.clone();
        let mut restored_wires = restored.schematic.wires.clone();
        expected_wires.sort_by_key(|w| w.key);
        restored_wires.sort_by_key(|w| w.key);
        assert_eq!(restored_wires, expected_wires);
        let mut expected_components = before_batch.schematic.components.clone();
        let mut restored_components = restored.schematic.components.clone();
        expected_components.sort_by_key(|c| c.key);
        restored_components.sort_by_key(|c| c.key);
        assert_eq!(restored_components, expected_components);
        assert_eq!(restored.schematic.links, before_batch.schematic.links);
        let _ = app.update(Message::History(HistoryMsg::RedoMany(batch)));
        assert_incremental(&app, i);
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().builds,
            builds,
            "pedidos pequenos, sinais e replay usam deltas"
        );
    }

    #[test]
    fn state_permutations_and_deltas_match_full_build() {
        let mut rng = el::record::Seeded(0xF06B);
        let (app, i, _) = with_coil();
        let component = app.electrical_snapshot(i).schematic.components[0].clone();
        for _ in 0..35 {
            let mut state = ConnectivityState::default();
            let mut s = Schematic::default();
            for n in 0..35 {
                s.wires.push(el::model::Wire {
                    key: n + 1,
                    a: p((n % 7) as f64 * 10.0, (n / 7) as f64 * 10.0),
                    b: p((n % 7) as f64 * 10.0 + 10.0, (n / 7) as f64 * 10.0),
                    rail: n % 11 == 0,
                    fixed: None,
                    label: None,
                    layer: "WIRES".into(),
                });
            }
            for n in 0..4 {
                let mut c = component.clone();
                c.key = 10000 + n;
                c.pins = vec![p(n as f64 * 10.0, 0.0), p(n as f64 * 10.0, 10.0)];
                c.passthrough = n % 2 == 0;
                s.components.push(c);
            }
            state.refresh(&s, 0);
            for step in 0..40 {
                let at = (rng.next_u64() as usize) % s.wires.len();
                let other = (rng.next_u64() as usize) % s.wires.len();
                s.wires.swap(at, other);
                s.components.swap(at % 4, other % 4);
                match step % 4 {
                    0 => s.components[at % 4].pins[0].x += 10.0,
                    1 => s.components[at % 4].passthrough = !s.components[at % 4].passthrough,
                    2 => s.components[at % 4].key += 10000,
                    _ => s.components[at % 4].tag = format!("K{step}"),
                }
                match step % 6 {
                    0 => s.wires[at].b.y += 10.0,
                    1 => {
                        s.wires[at].fixed = Some(step.to_string());
                        s.wires[at].label = Some(format!("N{step}"));
                        s.wires[at].layer = format!("WIRES{}", step % 2);
                    }
                    2 => s.wires[at].rail = !s.wires[at].rail,
                    3 => {
                        let mut w = s.wires.remove(at);
                        w.key += 1000;
                        s.wires.push(w);
                    }
                    4 => s.links = vec![(s.wires[at].a, s.wires[other].b)],
                    _ => s.links.clear(),
                }
                state.refresh(&s, 0);
                assert_eq!(state.networks(), s.networks());
                assert_eq!(state.live.as_ref().unwrap().schematic().wires, s.wires);
                assert_eq!(
                    state.live.as_ref().unwrap().schematic().components,
                    s.components
                );
            }
        }
    }

    #[test]
    fn actual_electrical_difference_threshold_and_outgrown_are_counted() {
        let mut state = ConnectivityState::default();
        let mut s = Schematic::default();
        let w = |key, x| el::model::Wire {
            key,
            a: p(x, 0.0),
            b: p(x + 1.0, 0.0),
            rail: false,
            fixed: None,
            label: None,
            layer: "WIRES".into(),
        };
        s.wires = (0..300).map(|key| w(key, key as f64 * 2.0)).collect();
        state.refresh(&s, 0);
        for wire in s.wires.iter_mut().take(256) {
            wire.b.y += 0.1;
        }
        state.refresh(&s, 0);
        assert_eq!(
            state.builds, 1,
            "256 mudanças elétricas ainda são incrementais"
        );
        for wire in s.wires.iter_mut().take(257) {
            wire.b.y += 0.1;
        }
        state.refresh(&s, 0);
        assert_eq!(state.builds, 2, "257 mudanças elétricas reconstruem");
        for n in 500..550 {
            let mut wire = w(n, n as f64 * 2.0);
            wire.b.x = 1e8;
            s.wires.push(wire);
        }
        state.refresh(&s, 0);
        assert_eq!(state.builds, 3, "outgrown interno entra no contador");
        assert_eq!(state.networks(), s.networks());
    }

    #[test]
    fn moving_a_component_reaches_the_electrical_observer() {
        let (mut app, i, coil) = with_coil();
        let before = hits();
        app.tabs[i].scene.select_entity(coil, false);
        type_line(&mut app, "MOVE");
        type_line(&mut app, "0,0");
        type_line(&mut app, "10,0");
        assert!(app.tabs[i].active_cmd.is_none(), "MOVE ended");
        assert_eq!(hits(), before + 1, "one delta for one MOVE");
        let hit = last_hit().expect("a hit");
        assert_eq!(hit.tab_id, app.tabs[i].id);
        assert_eq!(hit.origin, Some(CommitOrigin::Edit));
        assert!(hit.modified.contains(&coil), "{hit:?}");
        assert!(hit.added.is_empty() && hit.removed.is_empty(), "{hit:?}");

        // UNDO entrega o mesmo identificador, somente leitura.
        let _ = app.update(Message::History(HistoryMsg::Undo));
        assert_eq!(hits(), before + 2);
        let hit = last_hit().unwrap();
        assert_eq!(hit.origin, Some(CommitOrigin::Undo));
        assert!(hit.modified.contains(&coil), "{hit:?}");
    }

    #[test]
    fn editing_a_plain_line_does_not_reach_it() {
        let (mut app, _i, _coil) = with_coil();
        let before = hits();
        type_line(&mut app, "LINE");
        for point in ["0,50", "10,50", ""] {
            type_line(&mut app, point);
        }
        let i = app.active_tab;
        let line = app.tabs[i]
            .scene
            .session
            .document
            .entities()
            .find(|e| matches!(e, EntityType::Line(_)))
            .map(|e| e.common().handle)
            .expect("the line");
        app.tabs[i].scene.select_entity(line, false);
        type_line(&mut app, "MOVE");
        type_line(&mut app, "0,0");
        type_line(&mut app, "0,10");
        assert_eq!(hits(), before, "no electrical object was touched");
    }

    #[test]
    fn electrical_objects_are_told_apart() {
        let (app, i, coil) = with_coil();
        let doc = &app.tabs[i].scene.session.document;
        assert!(is_electrical(doc.get_entity(coil).unwrap()));
        let line = EntityType::Line(document::entities::Line::default());
        assert!(!is_electrical(&line));
        assert!(is_connection_tag("X1TERM01") && is_connection_tag("x2term1a"));
        assert!(!is_connection_tag("TERM01") && !is_connection_tag("X1TER"));
    }
}
