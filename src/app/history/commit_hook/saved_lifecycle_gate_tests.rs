//! Diagnóstico do salvamento público e produtores reais de ciclo de vida. Sem correção de produção.
use super::*;
use crate::ui::messages::{SaveWarningMsg, UnsavedDialogMsg};
use iced::futures::StreamExt;

pub(super) fn save_state(app: &OpenCADStudio) -> Value {
    let i = app.active_tab;
    let tab = &app.tabs[i];
    json!({"tab":tab.id,"generation":tab.document_generation,"path":tab.current_path,
        "version":format!("{:?}",tab.scene.session.document.version),
        "format":app.save_dialog.save_dialog_format,"recovery":tab.recovery_save_as_required,
        "dirty":tab.dirty,"matches":app.content_matches_persisted(i),
        "read_only":app.lifecycle.read_only,"block_test":tab.block_test.is_some(),
        "block_edit":tab.active_block_edit.is_some(),"modal":format!("{:?}",app.active_modal),
        "pending_history":tab.history.pending.is_some(),"live":tab.history.commit_hook.has_unfinalized_live(),
        "active_command":tab.active_cmd.as_deref().map(|c|c.name()),
        "jobs":app.file_jobs.active_save_jobs,"autosave_jobs":app.file_jobs.autosave_jobs,
        "saves_after_autosave":app.file_jobs.saves_after_autosave.iter().map(|(owner,p)|json!({"owner":owner,"tab":p.tab_id,"generation":p.document_generation,"source_path":p.source_path,"path":p.path,"version":format!("{:?}",p.version),"continuation":format!("{:?}",p.continuation)})).collect::<Vec<_>>(),
        "color_picker":app.colors.color_picker.is_some(),"thumbnail_clean":app.thumbnail_capture_clean,
        "thumbnail_pending":app.pending.pending_native_thumbnail_save.as_ref().map(|p|json!({"tab":p.tab_id,"path":p.path,"version":format!("{:?}",p.version)})),
        "conversion_pending":app.pending.pending_conversion_save.as_ref().map(|p|p.format_name()),
        "conversion_losses":app.save_warnings.conversion_losses,
        "conversion_allowed":app.save_warnings.conversion_loss_allowed,
        "aec_ack":app.save_warnings.aec_drop_acknowledged,"aec_count":app.save_warnings.aec_drop_count,
        "ifccad_pending":app.pending.pending_ifccad_alpha_save.is_some(),
        "external_change":app.pending.pending_external_change.is_some(),
        "failure":app.pending.pending_save_failure.as_ref().map(|p|json!({"path":p.path,"error":p.error})),
        "capture":tab.saved_content.native_saves.iter().map(|(job,c)|json!({"job":job,"version":format!("{c:?}")})).collect::<Vec<_>>(),
        "disk_fingerprint":format!("{:?}",tab.disk_fingerprint),"edit_lease":tab.edit_lease.is_some(),"edit_conflict":tab.edit_lock_conflict,
        "last_error":app.command_line.last_error,
        "pending_close":app.pending.pending_close.is_some(),
        "tabs":app.tabs.iter().enumerate().map(|(index,t)|json!({"index":index,"id":t.id,"generation":t.document_generation,"path":t.current_path,"dirty":t.dirty,"matches":app.content_matches_persisted(index)})).collect::<Vec<_>>(),
        "command_tail":app.command_line.history.iter().rev().take(16).map(|line|line.text.clone()).collect::<Vec<_>>()})
}

/// Segue o fluxo público real de mensagem/Task, guardando Finished antes do update.
/// O consentimento de perda conhecida só é respondido para um destino DWG próprio existente e
/// o salvamento pendente exato. O material semântico publicado ainda precisa ser verificado.
pub(super) fn hold_public_save(app: &mut OpenCADStudio, name: &str, consent: bool) -> Message {
    let owner = app.tabs[app.active_tab].id;
    let path = app.tabs[app.active_tab].current_path.clone();
    let version = app.tabs[app.active_tab].scene.session.document.version;
    let mut trace = vec![json!({"stage":"before SaveFile","state":save_state(app)})];
    let mut streams = Vec::new();
    let header_before =
        serde_json::to_value(&app.tabs[app.active_tab].scene.session.document.header).unwrap();
    evidence(&format!("{name}-save-trace"), &json!(trace));
    let task = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        app.update(Message::Save(SaveMsg::File))
    })) {
        Ok(task) => task,
        Err(payload) => {
            let header_after =
                serde_json::to_value(&app.tabs[app.active_tab].scene.session.document.header)
                    .unwrap();
            let keys = header_before
                .as_object()
                .unwrap()
                .keys()
                .chain(header_after.as_object().unwrap().keys())
                .collect::<std::collections::BTreeSet<_>>();
            let diff = keys
                .into_iter()
                .filter_map(|key| {
                    (header_before.get(key) != header_after.get(key)).then(|| {
                        (
                            key.clone(),
                            json!({"before":header_before.get(key),"after":header_after.get(key)}),
                        )
                    })
                })
                .collect::<serde_json::Map<_, _>>();
            evidence(
                &format!("{name}-header-panic"),
                &json!({"before":header_before,"after":header_after,"diff":diff,"state":save_state(app)}),
            );
            // Só diagnóstico: preserva a falha original da guarda e faz o unwind.
            std::panic::resume_unwind(payload);
        }
    };
    if let Some(stream) = iced_runtime::task::into_stream(task) {
        streams.push(stream);
    }
    for round in 0..16 {
        while let Some(stream) = streams.last_mut() {
            match iced::futures::executor::block_on(stream.next()) {
                Some(iced_runtime::Action::Output(message)) => {
                    if let Message::Save(SaveMsg::Finished(outcome)) = &message {
                        trace.push(json!({"stage":"Finished held","job":outcome.job_id,"result":format!("{:?}",outcome.result),"state":save_state(app)}));
                        evidence(&format!("{name}-save-trace"), &json!(trace));
                        return message;
                    }
                    trace.push(json!({"stage":"public output","message":format!("{message:?}")}));
                    if let Some(next) = iced_runtime::task::into_stream(app.update(message)) {
                        streams.push(next);
                    }
                }
                Some(iced_runtime::Action::Widget(_))
                | Some(iced_runtime::Action::Tick)
                | Some(iced_runtime::Action::Reload)
                | Some(iced_runtime::Action::Window(iced_runtime::window::Action::GainFocus(_))) => {
                }
                Some(action) => {
                    trace.push(json!({"stage":"GUI runtime required","action":format!("{action:?}"),"state":save_state(app)}));
                    evidence(&format!("{name}-save-trace"), &json!(trace));
                    panic!("public Save requires actual GUI action: {action:?}");
                }
                None => {
                    streams.pop();
                }
            }
        }
        trace.push(
            json!({"stage":"Task drained before Finished","round":round,"state":save_state(app)}),
        );
        evidence(&format!("{name}-save-trace"), &json!(trace));
        if consent && app.active_modal == Some(crate::app::ModalKind::ConversionLoss) {
            let Some(crate::app::PendingConversionSave::Native(pending)) =
                app.pending.pending_conversion_save.as_ref()
            else {
                panic!("conversion modal must own the exact native save");
            };
            assert_eq!(pending.tab_id, owner);
            assert_eq!(Some(&pending.path), path.as_ref());
            assert_eq!(pending.version, version);
            assert!(pending
                .path
                .extension()
                .is_some_and(|p| p.eq_ignore_ascii_case("dwg")));
            assert!(!app.save_warnings.conversion_losses.is_empty());
            // O cenário é dono deste desenho de rascunho. Responda à mesma mensagem
            // de UI que o Save mesmo assim; não defina flags allow/guard/expected.
            let task = app.update(app.conversion_loss_proceed_message());
            if let Some(stream) = iced_runtime::task::into_stream(task) {
                streams.push(stream);
            }
            continue;
        }
        panic!(
            "public Save stopped before writer; observable state: {}",
            save_state(app)
        );
    }
    panic!("public Save did not reach a writer after bounded message continuations");
}

// Só observação prospectiva: nunca usada para adotar uma linha de base nem conceder uma
// concessão (lease). Registra as identidades reais de descritor/caminho enquanto esta execução ainda é dona delas.
fn observed_native_authority(app: &OpenCADStudio) -> Value {
    use std::io::{Seek, SeekFrom};
    fn reader_state(mut file: std::fs::File) -> Value {
        let metadata = match file.metadata() {
            Ok(metadata) => metadata,
            Err(error) => return json!({"error":error.to_string()}),
        };
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            json!({"device":metadata.dev(),"inode":metadata.ino()})
        };
        #[cfg(not(unix))]
        let identity = json!({"numeric_identity":"not captured by this native probe"});
        let cursor = match file.stream_position() {
            Ok(cursor) => cursor,
            Err(error) => return json!({"identity":identity,"cursor_error":error.to_string()}),
        };
        let fingerprint = crate::io::edit_lock::FileFingerprint::capture_from(&mut file);
        let restore = file.seek(SeekFrom::Start(cursor));
        json!({"identity":identity,"length":metadata.len(),
            "fingerprint":format!("{fingerprint:?}"),"cursor_before":cursor,
            "cursor_restore":format!("{restore:?}")})
    }
    let i = app.active_tab;
    let tab = &app.tabs[i];
    let current = tab.current_path.as_ref().map(|path| match std::fs::File::open(path) {
        Ok(file) => reader_state(file), Err(error) => json!({"error":error.to_string()}),
    });
    let lease = tab.edit_lease.as_ref().map(|lease| {
        let reader = match lease.reader() {
            Ok(Some(file)) => reader_state(file),
            Ok(None) => json!({"drawing_descriptor":null}),
            Err(error) => json!({"error":error.to_string()}),
        };
        let owns = tab.current_path.as_ref().map(|path|
            format!("{:?}",lease.owns_lock_for_path(path)));
        json!({"sidecar":lease.lock_path(),"owns_path_origin":owns,
            "warning":lease.platform_warning(),"reader":reader})
    });
    json!({"tab":tab.id,"generation":tab.document_generation,"path":tab.current_path,
        "installed_expected":format!("{:?}",tab.disk_fingerprint),"current_path_reader":current,
        "lease":lease,"dirty":tab.dirty,"matches":app.content_matches_persisted(i)})
}

fn finish_held(app: &mut OpenCADStudio, completion: Message, ok: bool) {
    let Message::Save(SaveMsg::Finished(outcome)) = &completion else {
        panic!("save completion")
    };
    assert_eq!(outcome.result.is_ok(), ok, "{:?}", outcome.result);
    let next = app.update(completion);
    app.drive_headless_task(next).unwrap();
}

fn external_line_copy(f: &Fixture, y: f64, atomic: bool) -> (Vec<u8>, Vec<(f64, f64, f64, f64)>) {
    let mut document = crate::io::load_file(&f.path).unwrap();
    let handle = document
        .entities()
        .find_map(|entity| match entity {
            EntityType::Line(line) if line.start.y == 5.0 => Some(line.common.handle),
            _ => None,
        })
        .unwrap();
    let Some(EntityType::Line(line)) = document.get_entity_mut(handle) else {
        unreachable!()
    };
    line.start.y = y;
    line.end.y = y;
    if atomic {
        crate::io::save(&document, &f.path).unwrap();
    } else {
        let bytes = crate::io::save_to_bytes(&document, "dwg", document.version).unwrap();
        std::fs::write(&f.path, bytes).unwrap();
    }
    let bytes = std::fs::read(&f.path).unwrap();
    let geometry = lines(&crate::io::load_file(&f.path).unwrap());
    (bytes, geometry)
}

#[test]
fn reload_atomic_current_c_then_legitimate_save_d_uses_the_loaded_base() {
    with_header_fixture(|f| {
        save_file(&mut f.app);
        evidence("reload-legitimate-authority-b", &observed_native_authority(&f.app));
        let (bytes_c, c) = external_line_copy(f, 25.0, true);
        publication("reload-legitimate-observed-c-before-open", &f.path);
        evidence("reload-legitimate-authority-before-open-c", &observed_native_authority(&f.app));
        let opened = f
            .app
            .automation_op(&json!({"op":"open","path":f.path}).to_string());
        evidence("reload-legitimate-authority-after-open-c", &observed_native_authority(&f.app));
        assert_eq!(opened["ok"], true, "{opened}");
        assert_eq!(
            lines(&f.app.tabs[f.app.active_tab].scene.session.document),
            c
        );
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_c);
        draw(&mut f.app, 30);
        let d = lines(&f.app.tabs[f.app.active_tab].scene.session.document);
        let completion = hold_public_save(&mut f.app, "reload-legitimate", false);
        finish_held(&mut f.app, completion, true);
        assert_eq!(lines(&crate::io::load_file(&f.path).unwrap()), d);
        assert_eq!(
            lines(&f.app.tabs[f.app.active_tab].scene.session.document),
            d
        );
        publication("reload-legitimate-d", &f.path);
        check_saved(&f.app, true, "Save D after loaded current C");
    });
}

#[test]
fn external_cas_after_reload_preserves_external_e_and_unsaved_d() {
    with_header_fixture(|f| {
        save_file(&mut f.app);
        evidence("reload-cas-authority-b", &observed_native_authority(&f.app));
        let (_, c) = external_line_copy(f, 25.0, true);
        publication("reload-cas-observed-c-before-open", &f.path);
        evidence("reload-cas-authority-before-open-c", &observed_native_authority(&f.app));
        let opened = f
            .app
            .automation_op(&json!({"op":"open","path":f.path}).to_string());
        evidence("reload-cas-authority-after-open-c", &observed_native_authority(&f.app));
        assert_eq!(opened["ok"], true, "{opened}");
        assert_eq!(
            lines(&f.app.tabs[f.app.active_tab].scene.session.document),
            c
        );
        draw(&mut f.app, 30);
        let d = lines(&f.app.tabs[f.app.active_tab].scene.session.document);
        let mut external = crate::io::load_file(&f.path).unwrap();
        external
            .add_entity(EntityType::Line(Line::from_points(
                Vector3::new(0.0, 90.0, 0.0),
                Vector3::new(10.0, 90.0, 0.0),
            )))
            .unwrap();
        crate::io::save(&external, &f.path).unwrap();
        publication("reload-cas-observed-e-before-save", &f.path);
        evidence("reload-cas-authority-external-e", &observed_native_authority(&f.app));
        let bytes_e = std::fs::read(&f.path).unwrap();
        let e = lines(&crate::io::load_file(&f.path).unwrap());
        assert_ne!(d, e);
        let completion = hold_public_save(&mut f.app, "reload-cas", false);
        let Message::Save(SaveMsg::Finished(outcome)) = &completion else {
            unreachable!()
        };
        assert!(
            outcome
                .result
                .as_ref()
                .is_err_and(|error| error.externally_modified),
            "actual CAS refusal: {:?}",
            outcome.result
        );
        finish_held(&mut f.app, completion, false);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_e);
        assert_eq!(
            lines(&f.app.tabs[f.app.active_tab].scene.session.document),
            d
        );
        assert!(f.app.pending.pending_external_change.is_some());
        check_saved(&f.app, false, "unsaved D remains after CAS refusal");
        publication("reload-cas-external-e", &f.path);
    });
}

#[test]
fn old_writer_completion_after_new_keeps_the_new_generation_and_close_prompt() {
    with_header_fixture(|f| {
        let i = f.app.active_tab;
        let id = f.app.tabs[i].id;
        let generation = f.app.tabs[i].document_generation;
        let (completion, bytes_b) = hold_plain_real_save_b(f);
        assert_eq!(
            f.app.automation_op(&json!({"op":"new"}).to_string())["ok"],
            true
        );
        assert_eq!(f.app.tabs[i].id, id);
        assert_ne!(f.app.tabs[i].document_generation, generation);
        assert!(f.app.tabs[i].current_path.is_none());
        draw(&mut f.app, 70);
        let current = material(&f.app.tabs[i].document_for_save());
        finish_held(&mut f.app, completion, true);
        assert_eq!(material(&f.app.tabs[i].document_for_save()), current);
        assert!(f.app.tabs[i].current_path.is_none());
        check_saved(&f.app, false, "new generation C remains dirty");
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        let _ = f.app.update(Message::Tab(TabMsg::Close(id)));
        assert!(f.app.tabs.iter().any(|t| t.id == id));
        assert!(
            matches!(f.app.pending.pending_close,Some(crate::app::PendingClose::Tab(owner, _)) if owner==id)
        );
    });
}

#[test]
fn old_writer_completion_after_open_keeps_actual_loaded_c() {
    with_header_fixture(|f| {
        let i = f.app.active_tab;
        let generation = f.app.tabs[i].document_generation;
        let (completion, _) = hold_plain_real_save_b(f);
        let (bytes_c, c) = external_line_copy(f, 25.0, false);
        assert_eq!(
            f.app
                .automation_op(&json!({"op":"open","path":f.path}).to_string())["ok"],
            true
        );
        assert_ne!(f.app.tabs[i].document_generation, generation);
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), c);
        let fingerprint = f.app.tabs[i].disk_fingerprint.clone();
        finish_held(&mut f.app, completion, true);
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), c);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_c);
        assert_eq!(
            f.app.tabs[i].disk_fingerprint, fingerprint,
            "old completion cannot advance authority"
        );
        check_saved(&f.app, true, "loaded C remains confirmed current");
        publication("old-writer-loaded-c", &f.path);
    });
}

#[test]
fn old_writer_completion_after_template_keeps_the_unsaved_template_generation() {
    with_header_fixture(|f| {
        let i = f.app.active_tab;
        let generation = f.app.tabs[i].document_generation;
        let (completion, bytes_b) = hold_plain_real_save_b(f);
        let template = f._scratch.path().join("actual-template.dwt");
        let mut document = document::Document::new();
        document
            .add_entity(EntityType::Line(Line::from_points(
                Vector3::new(0.0, 80.0, 0.0),
                Vector3::new(10.0, 80.0, 0.0),
            )))
            .unwrap();
        std::fs::write(
            &template,
            crate::io::save_to_bytes(&document, "dwg", document.version).unwrap(),
        )
        .unwrap();
        assert_eq!(
            f.app
                .automation_op(&json!({"op":"new","template":template}).to_string())["ok"],
            true
        );
        assert_ne!(f.app.tabs[i].document_generation, generation);
        let current = material(&f.app.tabs[i].document_for_save());
        finish_held(&mut f.app, completion, true);
        assert_eq!(material(&f.app.tabs[i].document_for_save()), current);
        assert!(f.app.tabs[i].current_path.is_none());
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
        check_saved(&f.app, false, "template is unsaved after old writer");
    });
}

#[test]
fn writer_completion_follows_tab_identity_through_public_reorder() {
    with_header_fixture(|f| {
        let owner = f.app.tabs[f.app.active_tab].id;
        let (completion, bytes_b) = hold_plain_real_save_b(f);
        let task = f.app.update(Message::Tab(TabMsg::New));
        f.app.drive_headless_task(task).unwrap();
        let other = f.app.tabs[f.app.active_tab].id;
        assert_ne!(owner, other);
        draw(&mut f.app, 75);
        let current = current_material(&f.app);
        let from = f.app.tabs.iter().position(|t| t.id == owner).unwrap();
        let to = f.app.tabs.iter().position(|t| t.id == other).unwrap();
        let _ = f.app.update(Message::Tab(TabMsg::Reorder {
            from,
            to,
            after: true,
        }));
        finish_held(&mut f.app, completion, true);
        let other_index = f.app.tabs.iter().position(|t| t.id == other).unwrap();
        assert_eq!(f.app.tabs[f.app.active_tab].id, other);
        assert_eq!(current_material(&f.app), current);
        assert!(f.app.tabs[other_index].dirty);
        let owner_index = f.app.tabs.iter().position(|t| t.id == owner).unwrap();
        assert!(!f.app.tabs[owner_index].dirty);
        assert!(f.app.content_matches_persisted(owner_index));
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
    });
}

#[test]
fn closed_writer_owner_cannot_adopt_its_save_into_another_tab() {
    with_header_fixture(|f| {
        let owner = f.app.tabs[f.app.active_tab].id;
        let (completion, bytes_b) = hold_plain_real_save_b(f);
        let task = f.app.update(Message::Tab(TabMsg::New));
        f.app.drive_headless_task(task).unwrap();
        let other = f.app.tabs[f.app.active_tab].id;
        draw(&mut f.app, 75);
        let current = current_material(&f.app);
        let _ = f.app.update(Message::Tab(TabMsg::Close(owner)));
        assert!(
            matches!(f.app.pending.pending_close,Some(crate::app::PendingClose::Tab(id, _)) if id==owner)
        );
        let task = f
            .app
            .update(Message::UnsavedDialog(UnsavedDialogMsg::Discard));
        f.app.drive_headless_task(task).unwrap();
        assert!(!f.app.tabs.iter().any(|t| t.id == owner));
        finish_held(&mut f.app, completion, true);
        let i = f.app.tabs.iter().position(|t| t.id == other).unwrap();
        assert_eq!(f.app.tabs[f.app.active_tab].id, other);
        assert_eq!(current_material(&f.app), current);
        assert!(f.app.tabs[i].dirty);
        assert!(!f.app.content_matches_persisted(i));
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_b);
    });
}

#[test]
fn canceled_public_saveas_cannot_confirm_unsaved_b_or_forget_the_saved_a() {
    with_header_fixture(|f| {
        let i = f.app.active_tab;
        let bytes_a = std::fs::read(&f.path).unwrap();
        let b = lines(&f.app.tabs[i].scene.session.document);
        let _ = f.app.update(Message::Save(SaveMsg::As));
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::SaveDialog));
        let _ = f.app.update(Message::Save(SaveMsg::DialogCancel));
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), b);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_a);
        check_saved(&f.app, false, "cancel did not publish B");
        replay(&mut f.app, true);
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), f.a);
        check_saved(&f.app, true, "Undo after canceled save reaches real A");
        replay(&mut f.app, false);
        assert_eq!(lines(&f.app.tabs[i].scene.session.document), b);
        check_saved(&f.app, false, "Redo remains unsaved B");
    });
}

pub(super) fn own_recovery_folder(app: &mut OpenCADStudio, scratch: &std::path::Path) {
    let folder = scratch.join("recovery");
    std::fs::create_dir_all(&folder).unwrap();
    app.prefs.save_file_path = folder.to_string_lossy().into_owned();
    assert!(app.autosave_target(app.active_tab).starts_with(&folder));
}

fn hold_autosave_task(app: &mut OpenCADStudio, task: iced::Task<Message>, name: &str) -> Message {
    let mut streams = Vec::new();
    if let Some(stream) = iced_runtime::task::into_stream(task) {
        streams.push(stream);
    }
    while let Some(stream) = streams.last_mut() {
        match iced::futures::executor::block_on(stream.next()) {
            Some(iced_runtime::Action::Output(message)) => {
                if let Message::Save(SaveMsg::Finished(outcome)) = &message {
                    assert_eq!(outcome.purpose, crate::app::SavePurpose::Autosave);
                    assert!(
                        outcome.result.is_ok(),
                        "real recovery writer: {:?}",
                        outcome.result
                    );
                    assert!(app.file_jobs.autosave_jobs.contains(&outcome.job_id));
                    assert!(
                        app.tabs[app.active_tab]
                            .saved_content
                            .native_saves
                            .is_empty(),
                        "autosave did not capture a manual baseline"
                    );
                    evidence(name, &save_state(app));
                    return message;
                }
                if let Some(next) = iced_runtime::task::into_stream(app.update(message)) {
                    streams.push(next);
                }
            }
            Some(iced_runtime::Action::Widget(_))
            | Some(iced_runtime::Action::Tick)
            | Some(iced_runtime::Action::Reload)
            | Some(iced_runtime::Action::Window(iced_runtime::window::Action::GainFocus(_))) => {}
            Some(action) => panic!("real autosave needs GUI runtime: {action:?}"),
            None => {
                streams.pop();
            }
        }
    }
    evidence(name, &save_state(app));
    panic!("public BSAVE did not produce a recovery completion");
}

fn deferred_manual_across_installation(mode: &str, close_intent: bool) {
    with_header_fixture(|f| {
        own_recovery_folder(&mut f.app, f._scratch.path());
        let reference = prepare_block_edit_save_probe(f);
        let i = f.app.active_tab;
        let owner = f.app.tabs[i].id;
        let generation = f.app.tabs[i].document_generation;
        let file_a = material(&crate::io::load_file(&f.path).unwrap());
        let _ = f
            .app
            .dispatch_command(&format!("BEDIT_BEGIN:{}", reference.value()));
        assert!(f.app.tabs[i].active_block_edit.is_some());
        let task = f.app.dispatch_command("BSAVE");
        let autosave =
            hold_autosave_task(&mut f.app, task, &format!("deferred-{mode}-recovery-held"));
        let task = f.app.dispatch_command("BCLOSE");
        f.app.drive_headless_task(task).unwrap();
        assert!(f.app.tabs[i].active_block_edit.is_none());
        let requested_b = material(&f.app.tabs[i].document_for_save());
        let before_file = std::fs::read(&f.path).unwrap();
        if close_intent {
            let _ = f.app.update(Message::Tab(TabMsg::Close(owner)));
            assert!(
                matches!(f.app.pending.pending_close,Some(crate::app::PendingClose::Tab(id, _)) if id==owner)
            );
            let task = f.app.update(Message::UnsavedDialog(UnsavedDialogMsg::Save));
            f.app.drive_headless_task(task).unwrap();
        } else {
            let task = f.app.update(Message::Save(SaveMsg::File));
            f.app.drive_headless_task(task).unwrap();
        }
        assert!(
            f.app.file_jobs.saves_after_autosave.contains_key(&owner),
            "the manual intent is waiting before capture"
        );
        assert!(f.app.tabs[i].saved_content.native_saves.is_empty());
        assert_eq!(
            std::fs::read(&f.path).unwrap(),
            before_file,
            "manual request has not written yet"
        );
        evidence(
            &format!("deferred-{mode}-request-before-load"),
            &save_state(&f.app),
        );
        match mode {
            "new" => {
                assert_eq!(
                    f.app.automation_op(&json!({"op":"new"}).to_string())["ok"],
                    true
                );
                draw(&mut f.app, 81);
            }
            "open" | "template" => {
                let path = f._scratch.path().join(if mode == "open" {
                    "installed-c.dwg"
                } else {
                    "installed-c.dwt"
                });
                let mut document = document::Document::new();
                document
                    .add_entity(EntityType::Line(Line::from_points(
                        Vector3::new(0.0, 82.0, 0.0),
                        Vector3::new(10.0, 82.0, 0.0),
                    )))
                    .unwrap();
                std::fs::write(
                    &path,
                    crate::io::save_to_bytes(&document, "dwg", document.version).unwrap(),
                )
                .unwrap();
                let request = if mode == "open" {
                    json!({"op":"open","path":path})
                } else {
                    json!({"op":"new","template":path})
                };
                let result = f.app.automation_op(&request.to_string());
                assert_eq!(result["ok"], true, "{result}");
            }
            _ => unreachable!(),
        }
        assert_eq!(f.app.tabs[i].id, owner);
        assert_ne!(f.app.tabs[i].document_generation, generation);
        let c = material(&f.app.tabs[i].document_for_save());
        let path_c = f.app.tabs[i].current_path.clone();
        let dirty_c = f.app.tabs[i].dirty;
        assert_ne!(c, requested_b);
        assert_ne!(c, file_a);
        evidence(
            &format!("deferred-{mode}-installed-before-completion"),
            &save_state(&f.app),
        );
        let task = f.app.update(autosave);
        f.app.drive_headless_task(task).unwrap();
        evidence(
            &format!("deferred-{mode}-after-completions"),
            &save_state(&f.app),
        );
        let actual_file = material(&crate::io::load_file(&f.path).unwrap());
        evidence(
            &format!("deferred-{mode}-destination-material"),
            &json!({"requested_b":requested_b,"installed_c":c,"actual":actual_file,"actual_is_c":actual_file==c,"state":save_state(&f.app)}),
        );
        publication(&format!("deferred-{mode}-old-destination"), &f.path);
        // Um B adiado pode ser cancelado, ou um B capturado pode ser publicado. Ele
        // nunca pode publicar o C sem relação instalado numa nova geração.
        assert!(
            actual_file == file_a || actual_file == requested_b,
            "old destination must retain A or the requested B, never installed C"
        );
        let Some(current) = f.app.tabs.iter().position(|tab| tab.id == owner) else {
            panic!("old close intent must not close the new generation");
        };
        assert_eq!(f.app.tabs[current].current_path, path_c);
        assert_eq!(f.app.tabs[current].dirty, dirty_c);
        assert_eq!(material(&f.app.tabs[current].document_for_save()), c);
    });
}

#[test]
fn manual_waiting_for_autosave_before_capture_cannot_write_new_c_to_old_b() {
    deferred_manual_across_installation("new", false);
}
#[test]
fn old_close_save_waiting_before_capture_cannot_publish_or_close_opened_c() {
    deferred_manual_across_installation("open", true);
}
#[test]
fn manual_waiting_before_capture_cannot_publish_the_new_template_as_old_b() {
    deferred_manual_across_installation("template", false);
}

#[path = "saved_consent_candidate_tests.rs"]
mod consent_candidates;
