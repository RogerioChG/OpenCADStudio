//! IDs estáveis de objetos elétricos (F0.2) e `AEASSIGNIDS`, o comando
//! interno que migra um desenho para eles.
//!
//! Todo objeto elétrico leva `ID=<GUID>` no seu registro XDATA
//! `OCS_ELECTRICAL`. Objetos criados pelos comandos da Elétrica recebem o
//! seu quando são adicionados (`el_add`, `AEWIRE`, `AEMULTIBUS`); um fio
//! interrompido por um componente mantém seu id no primeiro pedaço, um fio
//! recomposto depois de um apagamento mantém o do primeiro pedaço, e um
//! contato alternado mantém o seu próprio. O id é XDATA simples, então
//! sobrevive a salvar e reabrir DWG/DXF.
//!
//! `AEASSIGNIDS` (sem botão na faixa de opções) dá um id a todo objeto
//! elétrico que não tem — desenhos feitos antes dos ids estáveis e blocos
//! desenhados no AutoCAD Electrical que o leitor reconhece (componentes,
//! números de fio, setas de sinal, fios nas camadas de fio) — e renova ids
//! encontrados em mais de um objeto. Um COPY simples copia o XDATA, então
//! uma cópia repete o GUID do original: o objeto mais antigo (menor identificador)
//! fica com ele e os outros recebem novos; as partes de uma escada copiada
//! são distinguidas das do original pelo deslocamento e compartilham um
//! GUID novo (com o registro movido para onde estão, e um nome livre).
//!
//! Ainda não feito: renovar o GUID no momento do COPY. O gancho pós-commit
//! (`live.rs`, F0.3/F2.1) vê os identificadores adicionados de um passo de COPY; a
//! regra a acrescentar lá é "uma entidade adicionada cujo GUID outra
//! entidade já carrega recebe um novo" (o mesmo planejador,
//! [`el::record::assign_ids`], limitado às entidades do passo). Até lá,
//! `AEASSIGNIDS` corrige isso, e o índice do projeto (F1) precisa tratar um
//! GUID duplicado como conflito.

use iced::Task;
use ocs_electrical as el;

use super::drawing;
use crate::app::{Message, OpenCADStudio};

impl OpenCADStudio {
    /// Dá a todo objeto elétrico da aba `i` um id próprio. Retorna
    /// quantas entidades mudaram.
    pub(in crate::app::electrical) fn el_assign_ids(&mut self, i: usize) -> usize {
        let doc = &self.tabs[i].scene.session.document;
        let settings = drawing::read(doc).schematic.settings;
        let (slots, handles, undecided) = drawing::id_slots_checked(doc, &settings);
        let plan = el::record::assign_ids(&slots, &mut drawing::new_guid);
        // Nunca um palpite: escadas cujas cópias não dá para distinguir
        // ficam como estão, selecionadas para o usuário examinar.
        if !undecided.is_empty() {
            self.tabs[i].scene.select_entities(&undecided);
        }
        if plan.is_empty() {
            if undecided.is_empty() {
                self.el_say(crate::t!("Every electrical object already has an ID of its own."));
            } else {
                self.el_error(crate::t!("%{count} ladder part(s) could not be told apart from a copy and keep their IDs; erase or redraw the stray parts and run AEASSIGNIDS again.", count = undecided.len()));
            }
            return 0;
        }
        let duplicates = plan.iter().filter(|c| c.reason == el::record::IdReason::Duplicate).count();
        let changed: Vec<document::EntityType> = plan
            .iter()
            .filter_map(|c| {
                let mut e = self.tabs[i].scene.session.document.get_entity(handles[c.index])?.clone();
                drawing::set_record(&mut e, &c.record);
                Some(e)
            })
            .collect();
        let n = changed.len();
        self.el_undo(i, "AEASSIGNIDS");
        for e in changed {
            self.el_update(i, e);
        }
        if undecided.is_empty() {
            self.el_say(crate::t!("IDs assigned to %{count} electrical object(s); %{duplicates} copied ID(s) renewed.", count = n, duplicates = duplicates));
        } else {
            self.el_error(crate::t!("IDs assigned to %{count} electrical object(s) (%{duplicates} copied ID(s) renewed); %{held} ladder part(s) held back: they could not be told apart from a copy. Erase or redraw the stray parts and run AEASSIGNIDS again.", count = n, duplicates = duplicates, held = undecided.len()));
        }
        n
    }
}

fn start_assign_ids(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    app.el_request(i, |app| {
        app.el_assign_ids(i);
    });
    Some(Task::none())
}

inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEASSIGNIDS"], start_assign_ids));

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, HashSet};

    use document::entities::Line;
    use document::types::Vector3;
    use document::{EntityType, Handle};
    use el::geom::p;

    use super::super::Request;
    use super::*;

    fn app() -> (OpenCADStudio, usize) {
        let mut app = OpenCADStudio::new_for_test();
        let _ = app.automation_op(r#"{"op":"new"}"#);
        let i = app.active_tab;
        (app, i)
    }

    fn ladder(x: f64) -> el::ladder::Ladder {
        el::ladder::Ladder { origin: p(x, 0.0), width: 200.0, spacing: 20.0, rungs: 4, first_ref: 100, increment: 1, show_refs: true, draw_rungs: true, phases: 1 }
    }

    /// Identificador → registro de toda entidade que tem um.
    fn records(app: &OpenCADStudio, i: usize) -> HashMap<Handle, el::record::Record> {
        app.tabs[i].scene.session.document.entities().filter_map(|e| Some((e.common().handle, drawing::record_of(e)?))).collect()
    }

    /// Um desenho feito com os comandos da Elétrica: escada, componentes,
    /// números de fio, uma seta de sinal.
    fn circuit(app: &mut OpenCADStudio, i: usize) {
        app.electrical(i, Request::InsertLadder(ladder(0.0)));
        app.electrical(i, Request::InsertComponent { symbol: "HPB11".into(), at: p(40.0, 0.0), values: vec![("TAG1".into(), "PB100".into())] });
        app.electrical(i, Request::InsertComponent { symbol: "HCR1".into(), at: p(150.0, 0.0), values: vec![("TAG1".into(), "CR100".into())] });
        app.electrical(i, Request::InsertComponent { symbol: "HCR21".into(), at: p(60.0, -20.0), values: vec![("TAG2".into(), "CR100".into())] });
        app.electrical(i, Request::WireNumbers { all: false, fixed: false });
    }

    #[test]
    fn f0_validation_split_ladder_rail_keeps_identity_after_dwg_reopen() {
        let (mut app, i) = app();
        // Coordenadas livres e trilho cortado reproduzem a geometria do A13,
        // sem depender do arquivo temporário usado na validação visual.
        let origin = p(9.931203120709483, 267.02753072281587);
        app.electrical(i, Request::InsertLadder(el::ladder::Ladder {
            origin, rungs: 12, ..ladder(0.0)
        }));
        for (symbol, at, field, tag) in [
            ("HCR1", origin.add(p(150.0, -20.0)), "TAG1", "K101"),
            ("HCR21", origin.add(p(80.0, -60.0)), "TAG2", "K101"),
            ("VLT1", origin.add(p(200.0, -100.0)), "TAG1", "P105"),
        ] {
            app.electrical(i, Request::InsertComponent { symbol: symbol.into(), at,
                values: vec![(field.into(), tag.into())] });
        }
        app.electrical(i, Request::WireNumbers { all: true, fixed: false });
        let before = records(&app, i);
        assert_eq!(before.values().filter(|record| record.kind == "LADDER").count(), 14);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("F0.DWG");
        let saved = app.automation_op(&serde_json::json!({"op":"save","path":path}).to_string());
        assert_eq!(saved["ok"], true, "{saved}");
        drop(app);
        let mut reopened = OpenCADStudio::new_for_test();
        let opened = reopened.automation_op(&serde_json::json!({"op":"open","path":path}).to_string());
        assert_eq!(opened["ok"], true, "{opened}");
        let j = reopened.active_tab;
        assert_eq!(records(&reopened, j), before, "o codec deve preservar o XDATA");
        assert_eq!(run_said(&mut reopened), ["Every electrical object already has an ID of its own."]);
        assert_eq!(records(&reopened, j), before);
        let settings = drawing::read(&reopened.tabs[j].scene.session.document).schematic.settings;
        assert!(drawing::id_slots_checked(&reopened.tabs[j].scene.session.document, &settings).2.is_empty());
    }

    #[test]
    fn electrical_objects_are_born_with_a_guid_that_survives_dxf_and_dwg() {
        let (mut app, i) = app();
        circuit(&mut app, i);
        let doc = &app.tabs[i].scene.session.document;
        let snap = drawing::read(doc);
        let recs = records(&app, i);
        // Componentes, fios (os trilhos compartilham o da escada), números de fio.
        for c in &snap.schematic.components {
            let r = &recs[&Handle::new(c.key)];
            assert_eq!(r.kind, "COMP");
            assert!(el::record::is_guid(&r.id), "{r:?}");
        }
        for w in &snap.schematic.wires {
            let r = &recs[&Handle::new(w.key)];
            assert_eq!(r.kind, if w.rail { "LADDER" } else { "WIRE" });
            assert!(el::record::is_guid(&r.id), "{r:?}");
        }
        assert!(!snap.wire_numbers.is_empty());
        for n in &snap.wire_numbers {
            let r = &recs[&n.handle];
            assert_eq!(r.kind, "WIRENO");
            assert!(el::record::is_guid(&r.id));
        }
        // A escada mantém seu nome curto ao lado do GUID.
        assert_eq!(snap.ladder_ids, vec!["L1".to_string()]);
        let ladder_ids: HashSet<&str> = recs.values().filter(|r| r.kind == "LADDER").map(|r| r.id.as_str()).collect();
        assert_eq!(ladder_ids.len(), 1, "every part shares the ladder's GUID");
        // Dois objetos nunca compartilham um GUID (as partes da escada são um objeto).
        let single: Vec<&str> = recs.values().filter(|r| r.kind != "LADDER").map(|r| r.id.as_str()).collect();
        assert_eq!(single.iter().collect::<HashSet<_>>().len(), single.len());
        // Nada para a migração fazer.
        assert_eq!(app.el_assign_ids(i), 0);

        let by_kind_and_place = |app: &OpenCADStudio, i: usize| -> Vec<(String, String, String)> {
            let mut v: Vec<(String, String, String)> = app.tabs[i]
                .scene
                .session
                .document
                .entities()
                .filter_map(|e| {
                    let r = drawing::record_of(e)?;
                    let place = match e {
                        EntityType::Line(l) => format!("{:.3},{:.3}-{:.3},{:.3}", l.start.x, l.start.y, l.end.x, l.end.y),
                        EntityType::Insert(ins) => format!("{}@{:.3},{:.3}", ins.block_name, ins.insert_point.x, ins.insert_point.y),
                        EntityType::Text(t) => format!("text {}", t.value),
                        _ => String::new(),
                    };
                    Some((r.kind.clone(), place, r.id.clone()))
                })
                .collect();
            v.sort();
            v
        };
        let before = by_kind_and_place(&app, i);
        let dir = std::env::temp_dir().join(format!("ocs_ae_ids_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        for ext in ["dxf", "dwg"] {
            let path = dir.join(format!("ids.{ext}")).to_string_lossy().replace('\\', "/");
            let _ = app.automation_op(&format!(r#"{{"op":"save","path":"{path}"}}"#));
            let mut back = OpenCADStudio::new_for_test();
            let published = std::fs::read(&path).unwrap();
            let opened = back.automation_op(&format!(r#"{{"op":"open","path":"{path}"}}"#));
            assert_eq!(opened["ok"], true, "read under original editor: {opened}");
            assert_eq!(opened["read_only_against_editors"], true);
            let j = back.active_tab;
            assert!(back.tabs[j].edit_lock_conflict);
            assert!(back.tabs[j].edit_lease.is_none(), "no exclusion granted to the reader");
            assert!(back.tabs[j].disk_fingerprint.is_some(), "same observed bytes form the CAS base");
            let refused = back.automation_op(&format!(r#"{{"op":"save","path":"{path}"}}"#));
            assert_eq!(refused["ok"], false, "current source remains protected: {refused}");
            assert_eq!(std::fs::read(&path).unwrap(), published, "refused reader cannot publish");
            assert_eq!(by_kind_and_place(&back, j), before, "{ext}: every GUID reads back on its object");
            assert_eq!(drawing::read(&back.tabs[j].scene.session.document).ladder_ids, vec!["L1".to_string()], "{ext}");
            assert_eq!(back.el_assign_ids(j), 0, "{ext}: reopening keeps every id");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn aeassignids_migrates_old_drawings_and_renews_copies() {
        let (mut app, i) = app();
        circuit(&mut app, i);
        // Transforma em desenho antigo: nenhum registro além do da escada, com id local.
        let ents: Vec<EntityType> = app.tabs[i].scene.session.document.entities().cloned().collect();
        for mut e in ents {
            match drawing::record_of(&e) {
                Some(r) if r.kind == "LADDER" => {
                    let old = el::ladder::Ladder::from_record(&r).unwrap().to_record("L1");
                    drawing::set_record(&mut e, &old);
                    app.el_update(i, e);
                }
                Some(_) => {
                    e.common_mut().extended_data = Default::default();
                    app.el_update(i, e);
                }
                None => {}
            }
        }
        // Um fio desenhado com LINE na camada de fio, e um bloco do AutoCAD
        // Electrical (sem registro).
        let mut line = Line::from_points(Vector3::new(0.0, -100.0, 0.0), Vector3::new(30.0, -100.0, 0.0));
        line.common.layer = "WIRES".into();
        let plain = app.tabs[i].scene.add_entities(vec![EntityType::Line(line)])[0];
        assert!(drawing::record_of(app.tabs[i].scene.session.document.get_entity(plain).unwrap()).is_none());
        // COPY da escada: XDATA copiado como está, geometria movida.
        let snap = drawing::read(&app.tabs[i].scene.session.document);
        let coil = snap.schematic.components.iter().find(|c| c.tag == "CR100" && c.role == el::symbols::Role::Parent).unwrap().key;
        let ladder_parts: Vec<Handle> = snap.ladder_parts.values().flatten().copied().collect();
        // O COPY real da cena.
        let copy = |app: &mut OpenCADStudio, hs: &[Handle], dx: f64| -> Vec<Handle> {
            app.tabs[i].scene.copy_entities(hs, &crate::command::EntityTransform::Translate(glam::DVec3::new(dx, 0.0, 0.0)))
        };
        let ladder_copy = copy(&mut app, &ladder_parts, 400.0);
        assert_eq!(drawing::read(&app.tabs[i].scene.session.document).schematic.ladders.len(), 2, "a copied ladder reads as a second ladder");

        let n = app.el_assign_ids(i);
        assert!(n > 0);
        let recs = records(&app, i);
        let snap = drawing::read(&app.tabs[i].scene.session.document);
        for c in &snap.schematic.components {
            assert!(el::record::is_guid(&recs[&Handle::new(c.key)].id), "{}", c.symbol);
        }
        for w in &snap.schematic.wires {
            assert!(el::record::is_guid(&recs[&Handle::new(w.key)].id));
        }
        assert_eq!(recs[&plain].kind, "WIRE");
        for nref in &snap.wire_numbers {
            assert_eq!(recs[&nref.handle].kind, "WIRENO");
        }
        // A escada e sua cópia: um GUID cada, compartilhado pelas partes;
        // nomes mantidos e tornados únicos; o registro da cópia movido com ela.
        let original: HashSet<&str> = ladder_parts.iter().map(|h| recs[h].id.as_str()).collect();
        let copied: HashSet<&str> = ladder_copy.iter().map(|h| recs[h].id.as_str()).collect();
        assert_eq!((original.len(), copied.len()), (1, 1));
        assert_ne!(original, copied);
        assert_eq!(recs[&ladder_parts[0]].get(el::record::NAME), Some("L1"));
        assert_eq!(recs[&ladder_copy[0]].get(el::record::NAME), Some("L2"));
        assert_eq!(recs[&ladder_copy[0]].get("X"), Some("400"));
        let mut names = snap.ladder_ids.clone();
        names.sort();
        assert_eq!(names, vec!["L1".to_string(), "L2".to_string()]);

        // COPY depois da migração: as cópias repetem GUIDs, os originais
        // mantêm os seus, uma segunda execução renova só as cópias.
        let coil_id = recs[&Handle::new(coil)].id.clone();
        let ladder_id = recs[&ladder_parts[0]].id.clone();
        let coil_copy = copy(&mut app, &[Handle::new(coil)], 1000.0)[0];
        assert_ne!(coil_copy, Handle::new(coil));
        let ladder_copy2 = copy(&mut app, &ladder_parts, 800.0);
        assert_eq!(records(&app, i)[&coil_copy].id, coil_id, "COPY repeats the GUID");
        let n = app.el_assign_ids(i);
        assert_eq!(n, 1 + ladder_copy2.len());
        let recs = records(&app, i);
        assert_eq!(recs[&Handle::new(coil)].id, coil_id);
        assert_ne!(recs[&coil_copy].id, coil_id);
        assert!(ladder_parts.iter().all(|h| recs[h].id == ladder_id), "the original ladder keeps its GUID");
        let copied2: HashSet<&str> = ladder_copy2.iter().map(|h| recs[h].id.as_str()).collect();
        assert_eq!(copied2.len(), 1, "one new GUID shared by the copy's parts");
        assert!(!copied2.contains(ladder_id.as_str()) && copied2.is_disjoint(&copied));
        assert_eq!(recs[&ladder_copy2[0]].get(el::record::NAME), Some("L3"));
        // Idempotente.
        assert_eq!(app.el_assign_ids(i), 0);
    }

    #[test]
    fn a_toggled_contact_and_a_broken_wire_keep_their_ids() {
        let (mut app, i) = app();
        app.electrical(i, Request::InsertLadder(ladder(0.0)));
        let snap = drawing::read(&app.tabs[i].scene.session.document);
        let rung = snap.schematic.wires.iter().find(|w| !w.rail && w.a.y.abs() < 1e-6).unwrap().key;
        let rung_id = records(&app, i)[&Handle::new(rung)].id.clone();
        app.electrical(i, Request::InsertComponent { symbol: "HCR21".into(), at: p(60.0, 0.0), values: vec![("TAG2".into(), "CR1".into())] });
        let recs = records(&app, i);
        let snap = drawing::read(&app.tabs[i].scene.session.document);
        let pieces: Vec<&str> = snap.schematic.wires.iter().filter(|w| !w.rail && w.a.y.abs() < 1e-6).map(|w| recs[&Handle::new(w.key)].id.as_str()).collect();
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces.iter().filter(|id| **id == rung_id).count(), 1, "one piece keeps the wire's id");
        let contact = snap.schematic.components[0].key;
        let id = recs[&Handle::new(contact)].id.clone();
        app.electrical(i, Request::ToggleNoNc(contact));
        assert_eq!(records(&app, i)[&Handle::new(contact)].id, id);
    }

    /// Regressão: COPY de uma escada encostada no original, exatamente uma
    /// largura de escada à direita ou à esquerda (um trilho da cópia fica
    /// sobre um trilho do original, registros idênticos byte a byte). Cada
    /// cópia recebe um GUID próprio compartilhado por todas as suas partes; o
    /// original mantém seu GUID; uma segunda execução não muda nada.
    #[test]
    fn adjacent_ladder_copies_get_one_guid_each() {
        for dxs in [vec![200.0], vec![-200.0], vec![200.0, -200.0]] {
            let (mut app, i) = app();
            app.electrical(i, Request::InsertLadder(ladder(0.0)));
            let parts: Vec<Handle> = drawing::read(&app.tabs[i].scene.session.document).ladder_parts.values().flatten().copied().collect();
            let original = records(&app, i)[&parts[0]].clone();
            let copies: Vec<Vec<Handle>> = dxs
                .iter()
                .map(|dx| app.tabs[i].scene.copy_entities(&parts, &crate::command::EntityTransform::Translate(glam::DVec3::new(*dx, 0.0, 0.0))))
                .collect();
            let recs = records(&app, i);
            assert!(copies.iter().flatten().all(|h| recs[h] == original), "COPY keeps the record byte for byte");
            assert!(app.el_assign_ids(i) > 0);
            let recs = records(&app, i);
            assert!(parts.iter().all(|h| recs[h] == original), "{dxs:?}: the original is untouched");
            let mut seen: HashSet<String> = [original.id.clone()].into_iter().collect();
            for (copy, dx) in copies.iter().zip(&dxs) {
                let ids: HashSet<&str> = copy.iter().map(|h| recs[h].id.as_str()).collect();
                assert_eq!(ids.len(), 1, "{dxs:?}: the copy at {dx} has one GUID: {ids:?}");
                assert!(seen.insert(ids.into_iter().next().unwrap().to_string()), "{dxs:?}: a GUID of its own");
                assert_eq!(recs[&copy[0]].get("X"), Some(el::settings::fmt_num(*dx).as_str()));
            }
            assert_eq!(drawing::read(&app.tabs[i].scene.session.document).schematic.ladders.len(), dxs.len() + 1);
            assert_eq!(app.el_assign_ids(i), 0, "{dxs:?}: idempotent");
        }
    }

    /// Um trilho solto copiado sobre o outro trilho do original não pode ser
    /// distinguido dele: AEASSIGNIDS o relata e não muda nenhum registro de escada.
    #[test]
    fn an_undecidable_ladder_copy_is_reported_not_guessed() {
        let (mut app, i) = app();
        app.electrical(i, Request::InsertLadder(el::ladder::Ladder { show_refs: false, ..ladder(0.0) }));
        let doc = &app.tabs[i].scene.session.document;
        let parts: Vec<Handle> = drawing::read(doc).ladder_parts.values().flatten().copied().collect();
        let left = *parts
            .iter()
            .min_by(|a, b| {
                let x = |h: &Handle| match doc.get_entity(*h) {
                    Some(EntityType::Line(l)) => l.start.x,
                    _ => f64::MAX,
                };
                x(a).total_cmp(&x(b))
            })
            .unwrap();
        let stray = app.tabs[i].scene.copy_entities(&[left], &crate::command::EntityTransform::Translate(glam::DVec3::new(200.0, 0.0, 0.0)));
        let before: Vec<el::record::Record> = parts.iter().chain(&stray).map(|h| records(&app, i)[h].clone()).collect();
        let (_, _, undecided) = drawing::id_slots_checked(&app.tabs[i].scene.session.document, &el::settings::Settings::default());
        assert_eq!(undecided.len(), parts.len() + stray.len(), "the whole ladder is held back");
        app.el_assign_ids(i);
        let after: Vec<el::record::Record> = parts.iter().chain(&stray).map(|h| records(&app, i)[h].clone()).collect();
        assert_eq!(after, before, "nothing guessed");
    }

    /// O que o `AEASSIGNIDS` disse, executado como comando.
    fn run_said(app: &mut OpenCADStudio) -> Vec<String> {
        let before = app.command_line.history.len();
        let _ = app.dispatch_command("AEASSIGNIDS");
        app.command_line.history[before..].iter().map(|entry| entry.text.clone()).collect()
    }

    /// Os três desfechos do `AEASSIGNIDS` dizem cada um só o que aconteceu:
    /// nada a fazer; tudo retido por ambiguidade (sem mensagem de sucesso);
    /// alguns ids atribuídos e algumas partes de escada retidas.
    #[test]
    fn aeassignids_tells_done_held_back_and_partial_apart() {
        let up_to_date = "Every electrical object already has an ID of its own.";
        // Nada a fazer.
        let (mut app, i) = app();
        app.electrical(i, Request::InsertLadder(el::ladder::Ladder { show_refs: false, ..ladder(0.0) }));
        let said = run_said(&mut app);
        assert_eq!(said, vec![up_to_date.to_string()], "{said:?}");
        // Só retido: um trilho solto sobre o outro trilho, nada mais a fazer.
        let doc = &app.tabs[i].scene.session.document;
        let parts: Vec<Handle> = drawing::read(doc).ladder_parts.values().flatten().copied().collect();
        let left = *parts
            .iter()
            .min_by(|a, b| {
                let x = |h: &Handle| match doc.get_entity(*h) {
                    Some(EntityType::Line(l)) => l.start.x,
                    _ => f64::MAX,
                };
                x(a).total_cmp(&x(b))
            })
            .unwrap();
        app.tabs[i].scene.copy_entities(&[left], &crate::command::EntityTransform::Translate(glam::DVec3::new(200.0, 0.0, 0.0)));
        let said = run_said(&mut app);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with("✕ INVALID: 3 ladder part(s) could not be told apart from a copy"), "{said:?}");
        assert!(!said.iter().any(|s| s == up_to_date || s.starts_with("IDs assigned")), "{said:?}");
        // Parcial: um fio sem id recebe um, a escada fica retida.
        let mut line = Line::from_points(Vector3::new(0.0, -200.0, 0.0), Vector3::new(30.0, -200.0, 0.0));
        line.common.layer = "WIRES".into();
        app.tabs[i].scene.add_entities(vec![EntityType::Line(line)]);
        let said = run_said(&mut app);
        assert_eq!(
            said,
            vec!["✕ INVALID: IDs assigned to 1 electrical object(s) (0 copied ID(s) renewed); 3 ladder part(s) held back: they could not be told apart from a copy. Erase or redraw the stray parts and run AEASSIGNIDS again.".to_string()],
        );
        // Tudo atribuído: a mensagem simples.
        let (mut app, i) = self::app();
        let mut line = Line::from_points(Vector3::new(0.0, 0.0, 0.0), Vector3::new(30.0, 0.0, 0.0));
        line.common.layer = "WIRES".into();
        app.tabs[i].scene.add_entities(vec![EntityType::Line(line)]);
        let said = run_said(&mut app);
        assert_eq!(said, vec!["IDs assigned to 1 electrical object(s); 0 copied ID(s) renewed.".to_string()]);
        assert_eq!(run_said(&mut app), vec![up_to_date.to_string()]);
    }

    #[test]
    fn ambiguous_ids_emit_only_a_warning_and_leave_history_and_records_untouched() {
        let (mut app, i) = app();
        app.electrical(i, Request::InsertLadder(el::ladder::Ladder { show_refs: false, ..ladder(0.0) }));
        let doc = &app.tabs[i].scene.session.document;
        let left = doc.entities().find_map(|e| match e {
            EntityType::Line(l) if l.start.x == 0.0 && l.end.x == 0.0
                && drawing::record_of(e).is_some_and(|r| r.kind == "LADDER") => Some(l.common.handle),
            _ => None,
        }).unwrap();
        app.tabs[i].scene.copy_entities(&[left], &crate::command::EntityTransform::Translate(glam::DVec3::new(200.0, 0.0, 0.0)));
        let (_, _, held) = drawing::id_slots_checked(&app.tabs[i].scene.session.document, &el::settings::Settings::default());
        assert_eq!(held.len(), 3, "the fixture has an ambiguous ladder, not a block-definition line");
        app.finish_all_pending_history();
        let before = records(&app, i);
        let entries = app.tabs[i].history.undo_stack.len();
        for _ in 0..2 {
            let said = run_said(&mut app);
            app.finish_all_pending_history();
            assert_eq!(said.len(), 1, "{said:?}");
            assert!(said[0].contains("keep their IDs"), "{said:?}");
            assert!(!said[0].contains("already has an ID"), "{said:?}");
            assert!(!said[0].contains("IDs assigned"), "{said:?}");
            assert_eq!(records(&app, i), before);
            assert_eq!(app.tabs[i].history.undo_stack.len(), entries, "no migration step for held records");
        }
    }
}

