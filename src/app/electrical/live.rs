//! Conectividade por desenho, atualizada pelo observador pós-commit.
//! A leitura preserva as convenções de escadas, números de fio e sinais;
//! somente as diferenças entre modelos chegam ao índice espacial.
//! Os demais comportamentos automáticos da F2.1 continuam separados.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use crate::app::tab_document::DocumentTab;
use el::connectivity::{Delta, LiveSchematic};
use el::model::{Network, Schematic};

use document::{EntityType, Handle};
use ocs_electrical as el;

use super::drawing;
use crate::app::history::commit_hook::{CommitDelta, CommitObserver, CommitOrigin};
use crate::app::OpenCADStudio;

/// O que o observador viu por último.
#[derive(Debug, Clone, Default, PartialEq)]
pub(in crate::app) struct LiveHit {
    pub tab_id: u64,
    pub origin: Option<CommitOrigin>,
    pub added: Vec<Handle>,
    pub modified: Vec<Handle>,
    pub removed: Vec<Handle>,
}

thread_local! {
    /// Deltas que tocaram objetos elétricos, nesta thread (a da interface).
    static HITS: Cell<u64> = const { Cell::new(0) };
    static LAST: RefCell<Option<LiveHit>> = const { RefCell::new(None) };
}

/// Quantos deltas tocaram objetos elétricos até agora.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::app) fn hits() -> u64 {
    HITS.with(Cell::get)
}

/// A parte elétrica do último delta que tocou objetos elétricos.
#[cfg_attr(not(test), allow(dead_code))]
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
#[derive(Default)]
pub(super) struct ConnectivityState {
    live: Option<LiveSchematic>,
    generation: u64,
    builds: u64,
    deltas: u64,
    walked: usize,
}

impl ConnectivityState {
    /// A leitura completa também captura efeitos indiretos: mover um fio pode
    /// transferir seu número a outro, e editar uma seta pode mudar vários links.
    fn refresh(&mut self, s: &Schematic, generation: u64, commit: Option<&CommitDelta>) {
        let mut delta = Delta::default();
        if let Some(live) = &self.live {
            let old = live.schematic();
            let wires: HashMap<_, _> = old.wires.iter().map(|w| (w.key, w)).collect();
            let components: HashMap<_, _> = old.components.iter().map(|c| (c.key, c)).collect();
            let current_wires: HashMap<_, _> = s.wires.iter().map(|w| (w.key, w)).collect();
            let current_components: HashMap<_, _> =
                s.components.iter().map(|c| (c.key, c)).collect();
            for w in &s.wires {
                match wires.get(&w.key) {
                    None => delta.wires_added.push(w.clone()),
                    Some(old) if **old != *w => delta.wires_modified.push(w.clone()),
                    _ => {}
                }
            }
            for c in &s.components {
                match components.get(&c.key) {
                    None => delta.components_added.push(c.clone()),
                    Some(old) if **old != *c => delta.components_modified.push(c.clone()),
                    _ => {}
                }
            }
            delta.wires_removed = old
                .wires
                .iter()
                .filter(|w| !current_wires.contains_key(&w.key))
                .map(|w| w.key)
                .collect();
            delta.components_removed = old
                .components
                .iter()
                .filter(|c| !current_components.contains_key(&c.key))
                .map(|c| c.key)
                .collect();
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
        // Sem aviso confiável (inclusive leituras durante um comando), troca de
        // documento, tabelas ou replay grande: reconstrução completa explícita.
        let rebuild = self.live.is_none()
            || changed > FULL_REBUILD_THRESHOLD
            || self.generation != generation
            || commit.is_some_and(|d| {
                d.structure_changed
                    || d.touched().count() > FULL_REBUILD_THRESHOLD
                    || missing_before_images(d)
            })
            || (commit.is_none() && !delta.is_empty());
        if rebuild {
            self.live = Some(LiveSchematic::new(s.clone()));
            self.generation = generation;
            self.builds += 1;
            self.walked = s.wires.len();
        } else if let Some(live) = &mut self.live {
            if !delta.is_empty() {
                self.walked = live.apply_delta(&delta);
                self.deltas += 1;
            }
            *live.settings_mut() = s.settings.clone();
            *live.ladders_mut() = s.ladders.clone();
        }
    }

    /// O histórico pode reinserir handles no meio da ordem do documento. Os
    /// índices públicos sempre pertencem ao instantâneo recebido, não ao cache.
    fn networks(&self, s: &Schematic) -> Vec<Network> {
        let live = self.live.as_ref().expect("initialized connectivity");
        if s.wires
            .iter()
            .map(|w| w.key)
            .eq(live.schematic().wires.iter().map(|w| w.key))
            && s.components.iter().map(|c| c.key).eq(live
                .schematic()
                .components
                .iter()
                .map(|c| c.key))
        {
            return live.networks();
        }
        let wires: HashMap<_, _> = s
            .wires
            .iter()
            .enumerate()
            .map(|(i, w)| (w.key, i))
            .collect();
        let mut networks = live.networks();
        for network in &mut networks {
            for w in &mut network.wires {
                *w = wires[&live.schematic().wires[*w].key];
            }
            network.wires.sort_unstable();
            network.pins.clear();
        }
        networks.sort_by_key(|network| network.wires[0]);
        let mut network_of = vec![0; s.wires.len()];
        for (index, network) in networks.iter().enumerate() {
            for w in &network.wires {
                network_of[*w] = index;
            }
        }
        // Num cruzamento sem junção, o primeiro fio na ordem do desenho é
        // quem recebe o pino. Reavaliar a escolha evita depender da ordem de
        // reinserção do histórico, sem reconstruir o grafo de conectividade.
        for (ci, component) in s.components.iter().enumerate() {
            for (pi, point) in component.pins.iter().enumerate() {
                let mut at: Vec<_> = live
                    .wires_at(*point)
                    .into_iter()
                    .map(|i| wires[&live.schematic().wires[i].key])
                    .collect();
                at.sort_unstable();
                if let Some(w) = at.iter().find(|w| !s.wires[**w].rail).or(at.first()) {
                    networks[network_of[*w]].pins.push((ci, pi));
                }
            }
        }
        networks
    }
}

pub(super) fn snapshot(tab: &DocumentTab) -> drawing::Snapshot {
    let mut snapshot = drawing::read(&tab.scene.session.document);
    let mut state = tab.electrical.connectivity.borrow_mut();
    state.refresh(&snapshot.schematic, tab.document_generation, None);
    snapshot.live_networks = Some(state.networks(&snapshot.schematic));
    snapshot
}

fn missing_before_images(delta: &CommitDelta) -> bool {
    delta
        .modified
        .iter()
        .chain(&delta.removed)
        .any(|handle| delta.before(*handle).is_none())
}

fn observe(app: &mut OpenCADStudio, delta: &CommitDelta) {
    let Some(tab) = app.tabs.get(delta.tab).filter(|tab| tab.id == delta.tab_id) else {
        return;
    };
    let doc = &tab.scene.session.document;
    // Depois da leitura inicial, edições fora das camadas elétricas não
    // precisam varrer o desenho. A classificação usa as configurações da aba.
    let unrelated = {
        let state = tab.electrical.connectivity.borrow();
        !delta.structure_changed && delta.touched().count() <= FULL_REBUILD_THRESHOLD && !missing_before_images(delta) && state.generation == tab.document_generation
            && state.live.as_ref().is_some_and(|live| {
                let relevant = |entity: &EntityType| is_electrical(entity)
                    || matches!(entity, EntityType::Line(line) if live.schematic().settings.is_wire_layer(&line.common.layer));
                !delta.touched().any(|handle| doc.get_entity(handle).is_some_and(relevant)
                    || delta.before(handle).is_some_and(|entity| relevant(entity)))
            })
    };
    if unrelated {
        return;
    }
    let snapshot = drawing::read(doc);
    tab.electrical.connectivity.borrow_mut().refresh(
        &snapshot.schematic,
        tab.document_generation,
        Some(delta),
    );
    let now = |h: &Handle| doc.get_entity(*h).is_some_and(is_electrical);
    let then = |h: &Handle| delta.before(*h).is_some_and(|e| is_electrical(e));
    let added: Vec<Handle> = delta.added.iter().copied().filter(|h| now(h)).collect();
    let modified: Vec<Handle> = delta
        .modified
        .iter()
        .copied()
        .filter(|h| now(h) || then(h))
        .collect();
    let removed: Vec<Handle> = delta.removed.iter().copied().filter(|h| then(h)).collect();
    if added.is_empty() && modified.is_empty() && removed.is_empty() {
        return;
    }
    log::debug!(
        "electrical live: drawing {} {:?} touched +{} ~{} -{} electrical objects{}",
        delta.tab_id,
        delta.origin,
        added.len(),
        modified.len(),
        removed.len(),
        if delta.structure_changed {
            " (tables changed too)"
        } else {
            ""
        }
    );
    HITS.with(|hits| hits.set(hits.get() + 1));
    LAST.with(|last| {
        *last.borrow_mut() = Some(LiveHit {
            tab_id: delta.tab_id,
            origin: Some(delta.origin),
            added,
            modified,
            removed,
        });
    });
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
        let coil = app.electrical_snapshot(i).schematic.components[0].key;
        (app, i, Handle::new(coil))
    }

    /// Confere o índice que o observador já atualizou, sem o fallback da leitura.
    fn assert_incremental(app: &OpenCADStudio, i: usize) {
        let snapshot = drawing::read(&app.tabs[i].scene.session.document);
        let state = app.tabs[i].electrical.connectivity.borrow();
        assert_eq!(
            state.networks(&snapshot.schematic),
            el::connectivity::Connectivity::build(&snapshot.schematic)
                .networks(&snapshot.schematic)
        );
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
            state.deltas >= 8,
            "inserções, movimento, remoção e replay: {}",
            state.deltas
        );
    }

    #[test]
    fn connectivity_falls_back_for_replacements_tables_large_replay_and_unobserved_edits() {
        let (mut app, i, _) = with_coil();
        let builds = app.tabs[i].electrical.connectivity.borrow().builds;
        // Escrita fora do histórico: a próxima consulta não pode usar redes antigas.
        app.tabs[i]
            .scene
            .session
            .document
            .add_entity(EntityType::Line(document::entities::Line::from_points(
                super::super::v3(p(0.0, 0.0)),
                super::super::v3(p(10.0, 0.0)),
            )))
            .unwrap();
        let _ = app.electrical_snapshot(i);
        // Uma mudança não elétrica não exige reconstruir a conectividade.
        assert_eq!(app.tabs[i].electrical.connectivity.borrow().builds, builds);
        app.tabs[i].document_generation += 1;
        let _ = app.electrical_snapshot(i);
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
        observe(&mut app, &delta);
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().builds,
            builds + 2
        );
        delta.structure_changed = false;
        delta.removed = (1..=300).map(Handle::new).collect();
        observe(&mut app, &delta);
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().builds,
            builds + 3
        );
        assert_incremental(&app, i);
        let segments = [(p(0.0, 0.0), p(10.0, 0.0))];
        add_wires(&mut app, i, &segments);
        let handle = app.electrical_snapshot(i).schematic.wires[0].key;
        if let Some(EntityType::Line(line)) = app.tabs[i]
            .scene
            .session
            .document
            .get_entity_mut(Handle::new(handle))
        {
            line.end.x += 3.0;
        }
        let snapshot = app.electrical_snapshot(i);
        assert_eq!(snapshot.networks(), snapshot.schematic.networks());
        assert_eq!(
            app.tabs[i].electrical.connectivity.borrow().builds,
            builds + 4
        );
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
        state.refresh(&s, 0, None);
        assert_eq!(state.networks(&s), s.networks());
        assert_eq!(state.networks(&s).len(), 2, "cruzamento sem derivação");
        s.wires.swap(0, 1);
        state.refresh(&s, 0, None);
        assert_eq!(state.builds, 1, "só a ordem mudou");
        assert_eq!(state.networks(&s), s.networks());
    }

    #[test]
    fn each_tab_keeps_its_index_across_switches_and_reordering() {
        let (mut app, a, _) = with_coil();
        add_wires(&mut app, a, &[(p(0.0, 0.0), p(10.0, 0.0))]);
        let a_id = app.tabs[a].id;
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
        app.tabs.swap(a, b);
        app.active_tab = b;
        assert_eq!(app.tabs[b].id, a_id);
        let snapshot = app.electrical_snapshot(b);
        assert_eq!(snapshot.schematic.wires.len(), 1);
        assert_eq!(snapshot.networks(), snapshot.schematic.networks());
        assert_eq!(app.tabs[b].electrical.connectivity.borrow().builds, builds);
    }

    #[test]
    #[ignore]
    fn app_observer_connectivity_bench() {
        use std::time::Instant;
        let (mut app, i, _) = with_coil();
        let segments: Vec<_> = (0..2000)
            .map(|n| (p(n as f64, 0.0), p(n as f64 + 1.0, 0.0)))
            .collect();
        let handles = add_wires(&mut app, i, &segments);
        let builds = app.tabs[i].electrical.connectivity.borrow().builds;
        let mut times = Vec::new();
        for step in 0..30 {
            let mut entity = app.tabs[i]
                .scene
                .session
                .document
                .get_entity(handles[1000])
                .unwrap()
                .clone();
            if let EntityType::Line(line) = &mut entity {
                line.end.y = if step % 2 == 0 { 1.0 } else { 0.0 };
            }
            app.el_undo(i, "MOVE");
            app.el_update(i, entity);
            let start = Instant::now();
            app.finish_all_pending_history();
            let snapshot = app.electrical_snapshot(i);
            times.push(start.elapsed());
            assert_eq!(snapshot.networks(), snapshot.schematic.networks());
        }
        times.sort_unstable();
        let state = app.tabs[i].electrical.connectivity.borrow();
        assert_eq!(state.builds, builds);
        assert_eq!(state.deltas, 30);
        eprintln!("app observer: 2000 fios conectados, 30 deltas; min {:?}; mediana {:?}; p95 {:?}; máximo {:?}; {} fios revisitados; perfil {} (inclui fechar histórico, observadores, leitura e redes)", times[0], times[15], times[28], times[29], state.walked, if cfg!(debug_assertions) { "debug" } else { "release" });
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
