//! Ponto de entrada da associatividade ao vivo (F2.1): o observador da
//! Elétrica no gancho pós-commit do hospedeiro (`history::commit_hook`).
//!
//! Por enquanto só descobre se um passo fechado tocou objetos elétricos —
//! qualquer coisa que leve o registro XDATA `OCS_ELECTRICAL`, e referências
//! de bloco que o leitor de desenho trata como elétricas (componentes,
//! números de fio, setas de sinal, pontos, o bloco de configuração `WD_M`) —
//! e registra isso no log. Nenhuma regra de atualização roda ainda.
//!
//! A verificação é O(k) nas k entidades que o passo mudou: uma consulta ao
//! documento e uma olhada no registro e nos atributos da própria entidade,
//! nunca uma varredura do desenho. Linhas nas camadas de fio não são
//! classificadas aqui: as camadas de fio são uma configuração do projeto
//! (`WD_M`), e lê-la é uma varredura do desenho; as regras de atualização
//! levarão as configurações de que precisam.

use std::cell::{Cell, RefCell};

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
    b.len() >= 7 && b[0].eq_ignore_ascii_case(&b'X') && b[1].is_ascii_digit() && b[2..6].eq_ignore_ascii_case(b"TERM")
}

/// Se `e` é um objeto elétrico.
pub(in crate::app) fn is_electrical(e: &EntityType) -> bool {
    if e.common().extended_data.get_record(el::record::APP).is_some() {
        return true;
    }
    let EntityType::Insert(ins) = e else {
        return false;
    };
    let name = ins.block_name.trim();
    if name.eq_ignore_ascii_case(drawing::WD_M)
        || name.eq_ignore_ascii_case(drawing::DOT)
        || name.get(..5).is_some_and(|prefix| prefix.eq_ignore_ascii_case("WD_WN"))
        || el::signals::signal_kind(name).is_some()
    {
        return true;
    }
    // Um componente, como o leitor de desenho o entende: um atributo de tag,
    // ou um nome de símbolo ACADE com pontos de conexão.
    let tagged = ins
        .attributes
        .iter()
        .any(|a| ["TAG1", "TAG1F", "TAG2"].iter().any(|t| a.tag.eq_ignore_ascii_case(t)));
    tagged
        || (el::symbols::classify(name).is_some()
            && ins.attributes.iter().any(|a| is_connection_tag(&a.tag)))
}

fn observe(app: &mut OpenCADStudio, delta: &CommitDelta) {
    let Some(tab) = app.tabs.get(delta.tab) else {
        return;
    };
    let doc = &tab.scene.session.document;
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
        if delta.structure_changed { " (tables changed too)" } else { "" }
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

inventory::submit!(CommitObserver { name: "electrical-live", notify: observe });

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::electrical::Request;
    use crate::app::Message;
    use crate::ui::command_line::CommandLineMsg;
    use crate::ui::messages::HistoryMsg;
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
