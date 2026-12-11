//! Quatro sondagens de candidatos delimitadas. Só produtores públicos; nenhuma correção de produção.
use super::*;
use crate::ui::messages::ExternalChangeMsg;

fn native_pending(value: Option<&crate::app::PendingConversionSave>) -> Value {
    value.map(|pending|match pending {
        crate::app::PendingConversionSave::Native(p)=>json!({"tab":p.tab_id,"generation":p.document_generation,"source_path":p.source_path,"path":p.path,"version":format!("{:?}",p.version),"allow_loss":p.allow_conversion_loss,"request_id":p.request_id,"callback_id":p.callback_id,"close_request_id":p.close_request_id})
    }).unwrap_or(Value::Null)
}
fn observe(app: &OpenCADStudio, name: &str) {
    evidence(
        name,
        &json!({"state":save_state(app),
        "conversion":native_pending(app.pending.pending_conversion_save.as_ref()),
        "alpha":native_pending(app.pending.pending_ifccad_alpha_save.as_ref()),"material":current_material(app)}),
    );
}
fn drive_observed(app: &mut OpenCADStudio, message: Message, name: &str) {
    observe(app, &format!("{name}-before"));
    let header =
        serde_json::to_value(&app.tabs[app.active_tab].scene.session.document.header).unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let task = app.update(message);
        app.drive_headless_task(task).unwrap();
    }));
    observe(app, &format!("{name}-after"));
    if let Err(payload) = result {
        evidence(
            &format!("{name}-panic-material"),
            &json!({"header_before":header,
            "header_after":app.tabs[app.active_tab].scene.session.document.header}),
        );
        std::panic::resume_unwind(payload);
    }
}
fn request_save_as(app: &mut OpenCADStudio, path: &std::path::Path, format: &str, name: &str) {
    drive_observed(app, Message::Save(SaveMsg::As), &format!("{name}-open"));
    assert_eq!(
        app.active_modal,
        Some(crate::app::ModalKind::SaveDialog),
        "real Save-As modal"
    );
    drive_observed(
        app,
        Message::Save(SaveMsg::DialogFormatChanged(format.into())),
        &format!("{name}-format"),
    );
    // Este é o callback público do seletor nativo de destino. O caminho
    // é a escolha do próprio teste; o teste não constrói nenhum salvamento pendente.
    drive_observed(
        app,
        Message::Save(SaveMsg::DialogPathPicked(Some(path.to_owned()))),
        &format!("{name}-picked"),
    );
}
fn custom_properties(app: &mut OpenCADStudio) {
    let i = app.active_tab;
    app.push_undo_snapshot(i, "CANDIDATE PROPERTIES FIXTURE");
    app.tabs[i]
        .scene
        .session
        .document
        .summary_info
        .custom_properties = vec![("OwnProperty".into(), "own scratch material".into())];
    app.tabs[i].dirty = true;
    app.finish_all_pending_history();
}

#[test]
fn alpha_b_cannot_consume_or_approve_conversion_a_from_another_tab() {
    with_header_fixture(|f| {
        custom_properties(&mut f.app);
        let a = f.app.tabs[f.app.active_tab].id;
        let task = f.app.update(Message::Tab(TabMsg::New));
        f.app.drive_headless_task(task).unwrap();
        draw(&mut f.app, 60);
        let b = f.app.tabs[f.app.active_tab].id;
        let b_revision = f.app.tabs[f.app.active_tab].edit_revision;
        let a_index = f.app.tabs.iter().position(|t| t.id == a).unwrap();
        let task = f.app.update(Message::Tab(TabMsg::Switch(a_index)));
        f.app.drive_headless_task(task).unwrap();
        // Mesmo contexto de fixture de GUI nativa dos testes de consentimento IFCCAD existentes;
        // nenhum pendente é fabricado e nenhuma janela/guarda é desativada.
        f.app.windows.main_window = Some(iced::window::Id::unique());
        let target_a = f._scratch.path().join("conversion-a.dwg");
        let target_b = f._scratch.path().join("alpha-b.ifccad");
        request_save_as(&mut f.app, &target_a, "DWG 2000", "overlap-a");
        assert_eq!(
            f.app.active_modal,
            Some(crate::app::ModalKind::ConversionLoss)
        );
        let owned_a = native_pending(f.app.pending.pending_conversion_save.as_ref());
        assert_eq!(owned_a["tab"], json!(a));
        let losses_a = f.app.save_warnings.conversion_losses.clone();
        assert!(!losses_a.is_empty());
        let (reply, task) = f
            .app
            .control_request(json!({"protocol":1,"op":"save","path":target_b,
            "document_id":b,"revision":b_revision,"active_only":false,
            "client_id":"own-consent-probe","request_id":"alpha-b-public"}));
        f.app.drive_headless_task(task).unwrap();
        observe(&f.app, "overlap-after-public-b");
        let alpha_b = native_pending(f.app.pending.pending_ifccad_alpha_save.as_ref());
        if alpha_b["tab"] != json!(b) {
            // Uma recusa que preserva A é uma fronteira pública, não um teste de
            // aceitar alfa sobreposto. Registra o ramo não executado.
            evidence(
                "overlap-public-boundary",
                &json!({"reply":reply,"alpha":alpha_b,"branch":"alphaB not reached; no overlap acceptance executed"}),
            );
            assert_eq!(
                native_pending(f.app.pending.pending_conversion_save.as_ref()),
                owned_a,
                "public refusal must retain A's request"
            );
            assert_eq!(f.app.save_warnings.conversion_losses, losses_a);
            assert!(!target_a.exists() && !target_b.exists());
            return;
        }
        assert_eq!(
            f.app.active_modal,
            Some(crate::app::ModalKind::IfccadAlphaWarning)
        );
        assert_eq!(
            native_pending(f.app.pending.pending_conversion_save.as_ref()),
            owned_a
        );
        let reply = f.app.ifccad_alpha_proceed_message();
        drive_observed(
            &mut f.app,
            reply,
            "overlap-accept-b",
        );
        assert!(
            !target_a.exists(),
            "alpha B cannot publish unapproved lossy A"
        );
        assert_eq!(
            native_pending(f.app.pending.pending_conversion_save.as_ref()),
            owned_a,
            "A's owned request is retained"
        );
        assert_eq!(
            f.app.save_warnings.conversion_losses, losses_a,
            "A's loss consent is not consumed by B"
        );
        let a_index = f.app.tabs.iter().position(|t| t.id == a).unwrap();
        assert!(!f.app.tabs[a_index].ifccad_alpha_acknowledged);
    });
}

#[test]
fn stale_consent_after_new_or_open_keeps_c_and_cleans_only_its_old_modal() {
    let mut observations = Vec::new();
    for (kind, installation) in [
        ("conversion", "new"),
        ("alpha", "open"),
        ("conversion", "open"),
        ("alpha", "new"),
    ] {
        with_header_fixture(|f| {
            custom_properties(&mut f.app);
            f.app.windows.main_window = Some(iced::window::Id::unique());
            let i = f.app.active_tab;
            let owner = f.app.tabs[i].id;
            let generation = f.app.tabs[i].document_generation;
            let destination = f._scratch.path().join(if kind == "alpha" {
                "stale.ifccad"
            } else {
                "stale.dwg"
            });
            let label = format!("stale-{kind}-{installation}");
            request_save_as(
                &mut f.app,
                &destination,
                if kind == "alpha" {
                    "IFCCAD"
                } else {
                    "DWG 2000"
                },
                &label,
            );
            let expected = if kind == "alpha" {
                crate::app::ModalKind::IfccadAlphaWarning
            } else {
                crate::app::ModalKind::ConversionLoss
            };
            assert_eq!(f.app.active_modal, Some(expected), "real requested consent");
            assert!(
                f.app.pending.pending_conversion_save.is_some()
                    || f.app.pending.pending_ifccad_alpha_save.is_some()
            );
            let retained_reply = if kind == "alpha" { f.app.ifccad_alpha_proceed_message() }
                else { f.app.conversion_loss_proceed_message() };
            if installation == "new" {
                assert_eq!(
                    f.app.automation_op(&json!({"op":"new"}).to_string())["ok"],
                    true
                );
                // O novo C fica vazio de propósito: nenhum evento de teclado é enviado
                // pelo modal antigo antes do seu Proceed obsoleto explícito.
            } else {
                let path = f._scratch.path().join("loaded-c.dwg");
                let mut document = document::Document::new();
                document
                    .add_entity(EntityType::Line(Line::from_points(
                        Vector3::new(0.0, 85.0, 0.0),
                        Vector3::new(10.0, 85.0, 0.0),
                    )))
                    .unwrap();
                std::fs::write(
                    &path,
                    crate::io::save_to_bytes(&document, "dwg", document.version).unwrap(),
                )
                .unwrap();
                assert_eq!(
                    f.app
                        .automation_op(&json!({"op":"open","path":path}).to_string())["ok"],
                    true
                );
            }
            assert_eq!(f.app.tabs[i].id, owner);
            assert_ne!(f.app.tabs[i].document_generation, generation);
            let c = material(&f.app.tabs[i].document_for_save());
            let path_c = f.app.tabs[i].current_path.clone();
            let dirty_c = f.app.tabs[i].dirty;
            drive_observed(
                &mut f.app,
                retained_reply,
                &format!("{label}-stale-proceed"),
            );
            let orphan = f.app.active_modal == Some(expected)
                && f.app.pending.pending_conversion_save.is_none()
                && f.app.pending.pending_ifccad_alpha_save.is_none();
            assert!(!destination.exists(), "stale consent cannot publish C");
            assert_eq!(material(&f.app.tabs[i].document_for_save()), c);
            assert_eq!(f.app.tabs[i].current_path, path_c);
            assert_eq!(f.app.tabs[i].dirty, dirty_c);
            // Sempre exercita o Cancel legítimo antes do oráculo de limpeza, para que
            // a segurança dos dados e a observação do modal órfão continuem distinguíveis.
            drive_observed(&mut f.app, Message::CloseModal, &format!("{label}-cancel"));
            assert_eq!(material(&f.app.tabs[i].document_for_save()), c);
            assert_eq!(f.app.tabs[i].current_path, path_c);
            assert_eq!(f.app.tabs[i].dirty, dirty_c);
            assert_eq!(
                f.app.active_modal, None,
                "legitimate Cancel closes the old modal"
            );
            observations.push(json!({"kind":kind,"installation":installation,"orphan_after_proceed":orphan,"modal_after_cancel":format!("{:?}",f.app.active_modal)}));
        });
    }
    evidence("stale-consent-observations", &json!(observations));
    assert!(
        observations
            .iter()
            .all(|r| r["orphan_after_proceed"] == false),
        "stale consent must not leave a modal without its request: {observations:?}"
    );
}

#[test]
fn real_file_in_use_then_new_c_cannot_be_requalified_by_the_old_retry() {
    with_header_fixture(|f| {
        let blocked = f._scratch.path().join("foreign-owned-b.dwg");
        std::fs::copy(&f.path, &blocked).unwrap();
        f.app.windows.main_window = Some(iced::window::Id::unique());
        let foreign = crate::io::edit_lock::EditLease::acquire(&blocked)
            .expect("a real independent lease on scratch B");
        let old_bytes = std::fs::read(&blocked).unwrap();
        let generation = f.app.tabs[f.app.active_tab].document_generation;
        request_save_as(&mut f.app, &blocked, "DWG 2018", "file-in-use-b");
        assert_eq!(
            f.app.active_modal,
            Some(crate::app::ModalKind::FileInUse),
            "real lease conflict precondition"
        );
        assert_eq!(
            f.app.pending.pending_save_failure.as_ref().unwrap().path,
            blocked
        );
        assert_eq!(std::fs::read(&blocked).unwrap(), old_bytes);
        let retained_error_reply = Message::Save(SaveMsg::FileInUseRetry(f.app.native_save_callback_id(crate::app::ModalKind::FileInUse)));
        assert_eq!(
            f.app.automation_op(&json!({"op":"new"}).to_string())["ok"],
            true
        );
        // Mantém o C novo e vazio genuíno; não envia Enter pelo modal antigo.
        let i = f.app.active_tab;
        assert_ne!(f.app.tabs[i].document_generation, generation);
        let c = material(&f.app.tabs[i].document_for_save());
        let path_c = f.app.tabs[i].current_path.clone();
        let dirty_c = f.app.tabs[i].dirty;
        publication("file-in-use-target-before-stale-retry", &blocked);
        drop(foreign); // Libera o bloqueador real, nunca um sinalizador de guarda do app.
        drive_observed(
            &mut f.app,
            retained_error_reply,
            "old-file-in-use-retry",
        );
        publication("file-in-use-old-destination", &blocked);
        assert_eq!(
            std::fs::read(&blocked).unwrap(),
            old_bytes,
            "old retry cannot write installed C to B"
        );
        assert_eq!(material(&f.app.tabs[i].document_for_save()), c);
        assert_eq!(f.app.tabs[i].current_path, path_c);
        assert_eq!(f.app.tabs[i].dirty, dirty_c);
    });
}

#[test]
fn real_cas_refusal_then_new_c_cannot_authorize_the_old_overwrite() {
    with_header_fixture(|f| {
        f.app.windows.main_window = Some(iced::window::Id::unique());
        let mut external = crate::io::load_file(&f.path).unwrap();
        external
            .add_entity(EntityType::Line(Line::from_points(
                Vector3::new(0.0, 87.0, 0.0),
                Vector3::new(10.0, 87.0, 0.0),
            )))
            .unwrap();
        crate::io::save(&external, &f.path).unwrap();
        let bytes_e = std::fs::read(&f.path).unwrap();
        let completion = hold_public_save(&mut f.app, "old-cas-real-failure", false);
        let Message::Save(SaveMsg::Finished(outcome)) = &completion else {
            unreachable!()
        };
        assert!(outcome
            .result
            .as_ref()
            .is_err_and(|error| error.externally_modified));
        finish_held(&mut f.app, completion, false);
        assert_eq!(
            f.app.active_modal,
            Some(crate::app::ModalKind::ExternalChange)
        );
        assert!(f.app.pending.pending_external_change.is_some());
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes_e);
        let generation = f.app.tabs[f.app.active_tab].document_generation;
        let retained_error_reply = Message::ExternalChange(ExternalChangeMsg::Overwrite(f.app.native_save_callback_id(crate::app::ModalKind::ExternalChange)));
        assert_eq!(
            f.app.automation_op(&json!({"op":"new"}).to_string())["ok"],
            true
        );
        // Mantém o C novo e vazio genuíno; nenhuma confirmação acidental do modal.
        let i = f.app.active_tab;
        assert_ne!(f.app.tabs[i].document_generation, generation);
        let c = material(&f.app.tabs[i].document_for_save());
        let path_c = f.app.tabs[i].current_path.clone();
        let dirty_c = f.app.tabs[i].dirty;
        publication("cas-external-before-stale-overwrite", &f.path);
        drive_observed(
            &mut f.app,
            retained_error_reply,
            "old-cas-overwrite",
        );
        publication("old-cas-external-destination", &f.path);
        assert_eq!(
            std::fs::read(&f.path).unwrap(),
            bytes_e,
            "old overwrite cannot publish C over external E"
        );
        assert_eq!(material(&f.app.tabs[i].document_for_save()), c);
        assert_eq!(f.app.tabs[i].current_path, path_c);
        assert_eq!(f.app.tabs[i].dirty, dirty_c);
    });
}


#[test]
fn stale_alpha_callback_keeps_a_newer_other_tab_conversion_modal() {
    with_header_fixture(|f| {
        let a = f.app.tabs[f.app.active_tab].id;
        let task = f.app.update(Message::Tab(TabMsg::New));
        f.app.drive_headless_task(task).unwrap();
        draw(&mut f.app, 110);
        custom_properties(&mut f.app);
        let b = f.app.tabs[f.app.active_tab].id;
        let b_revision = f.app.tabs[f.app.active_tab].edit_revision;
        let a_index = f.app.tabs.iter().position(|t| t.id == a).unwrap();
        let task = f.app.update(Message::Tab(TabMsg::Switch(a_index)));
        f.app.drive_headless_task(task).unwrap();
        f.app.windows.main_window = Some(iced::window::Id::unique());
        let destination_a = f._scratch.path().join("obsolete-alpha-a.ifccad");
        let destination_b = f._scratch.path().join("new-conversion-b.ifccad");
        request_save_as(&mut f.app, &destination_a, "IFCCAD", "modal-owner-a");
        let retained_alpha_a = f.app.ifccad_alpha_proceed_message();
        let alpha_a = native_pending(f.app.pending.pending_ifccad_alpha_save.as_ref());
        assert_eq!(alpha_a["tab"], json!(a), "public producer must reach alpha's separate slot");
        assert_eq!(f.app.automation_op(&json!({"op":"new"}).to_string())["ok"], true);
        let c = current_material(&f.app);
        let path_c = f.app.tabs[f.app.active_tab].current_path.clone();
        let dirty_c = f.app.tabs[f.app.active_tab].dirty;
        let (reply, task) = f.app.control_request(json!({"protocol":1,"op":"save",
            "path":destination_b,"document_id":b,"revision":b_revision,"active_only":false,
            "client_id":"own-stale-modal-probe","request_id":"new-conversion-b"}));
        f.app.drive_headless_task(task).unwrap();
        let conversion_b = native_pending(f.app.pending.pending_conversion_save.as_ref());
        observe(&f.app, "modal-owner-after-new-b");
        if conversion_b["tab"] != json!(b) {
            evidence("modal-owner-public-boundary", &json!({"reply":reply,
                "conversion":conversion_b,"branch":"newer B modal not reached; stale callback negative not executed"}));
            assert_eq!(native_pending(f.app.pending.pending_ifccad_alpha_save.as_ref()), alpha_a);
            assert!(!destination_a.exists() && !destination_b.exists());
            return;
        }
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::IfccadAlphaWarning));
        let losses_b = f.app.save_warnings.conversion_losses.clone();
        assert!(!losses_b.is_empty(), "real B conversion losses");
        drive_observed(&mut f.app,
            retained_alpha_a, "modal-owner-stale-a-callback");
        assert!(f.app.pending.pending_ifccad_alpha_save.is_none(), "only stale A removed");
        assert_eq!(native_pending(f.app.pending.pending_conversion_save.as_ref()), conversion_b);
        assert_eq!(f.app.save_warnings.conversion_losses, losses_b);
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::IfccadAlphaWarning), "B still owns this modal kind");
        assert_eq!(current_material(&f.app), c);
        assert_eq!(f.app.tabs[f.app.active_tab].current_path, path_c);
        assert_eq!(f.app.tabs[f.app.active_tab].dirty, dirty_c);
        assert!(!destination_a.exists() && !destination_b.exists());
        evidence("modal-owner-negative-reached", &json!({"reply":reply,"old_a":alpha_a,
            "new_b":conversion_b,"losses_preserved":losses_b,"branch":"stale A callback with B modal reached"}));
        drive_observed(&mut f.app, Message::CloseModal, "modal-owner-b-cancel");
    });
}


#[test]
fn retained_conversion_proceed_cannot_approve_a_new_generation_in_the_same_slot() {
    with_header_fixture(|f| {
        let source_a = f._scratch.path().join("same-slot-source-a.dwg");
        let source_c = f._scratch.path().join("same-slot-source-c.dwg");
        for (path, name, y) in [(&source_a, "A", 130.0), (&source_c, "C", 150.0)] {
            let mut doc = document::Document::new();
            doc.summary_info.custom_properties = vec![("OwnDocument".into(), name.into())];
            doc.add_entity(EntityType::Line(Line::from_points(
                Vector3::new(0.0, y, 0.0), Vector3::new(10.0, y, 0.0)))).unwrap();
            std::fs::write(path, crate::io::save_to_bytes(&doc, "dwg", doc.version).unwrap()).unwrap();
        }
        assert_eq!(f.app.automation_op(&json!({"op":"open","path":source_a}).to_string())["ok"], true);
        let tab = f.app.tabs[f.app.active_tab].id;
        let generation_a = f.app.tabs[f.app.active_tab].document_generation;
        let destination_a = f._scratch.path().join("same-slot-old-choice-a.dwg");
        let destination_c = f._scratch.path().join("same-slot-new-choice-c.dwg");
        request_save_as(&mut f.app, &destination_a, "DWG 2000", "same-slot-first-a");
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::ConversionLoss));
        let pending_a = native_pending(f.app.pending.pending_conversion_save.as_ref());
        assert_eq!(pending_a["tab"], json!(tab));
        assert_eq!(pending_a["generation"], json!(generation_a));
        assert!(!f.app.save_warnings.conversion_losses.is_empty());
        // Esta é a mensagem pública do botão para A, deliberadamente retida em vez
        // de despachada. Um Back legítimo abre espaço para a próxima caixa de diálogo;
        // nenhum pendente, job, concessão ou sinalizador de autoridade é fabricado ou apagado.
        let retained_proceed_a = f.app.conversion_loss_proceed_message();
        observe(&f.app, "same-slot-retained-first-message");
        let back_a = f.app.conversion_loss_back_message();
        drive_observed(&mut f.app, back_a, "same-slot-first-back");
        assert_eq!(f.app.active_modal, None);
        assert!(f.app.pending.pending_conversion_save.is_none());
        assert!(!destination_a.exists());
        assert_eq!(f.app.automation_op(&json!({"op":"open","path":source_c}).to_string())["ok"], true);
        assert_eq!(f.app.tabs[f.app.active_tab].id, tab);
        let generation_c = f.app.tabs[f.app.active_tab].document_generation;
        assert_ne!(generation_c, generation_a);
        let source_bytes_c = std::fs::read(&source_c).unwrap();
        request_save_as(&mut f.app, &destination_c, "DWG 2000", "same-slot-second-c");
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::ConversionLoss));
        let pending_c = native_pending(f.app.pending.pending_conversion_save.as_ref());
        assert_eq!(pending_c["tab"], json!(tab));
        assert_eq!(pending_c["generation"], json!(generation_c));
        assert_eq!(pending_c["path"], json!(destination_c));
        let losses_c = f.app.save_warnings.conversion_losses.clone();
        assert!(!losses_c.is_empty());
        assert!(!destination_c.exists());
        let material_c = current_material(&f.app);
        let summary_c = f.app.tabs[f.app.active_tab].scene.session.document.summary_info.clone();
        let path_c = f.app.tabs[f.app.active_tab].current_path.clone();
        let dirty_c = f.app.tabs[f.app.active_tab].dirty;
        evidence("same-slot-before-old-proceed", &json!({"old_request":pending_a,
            "new_request":pending_c,"state":save_state(&f.app),"losses":losses_c,
            "summary":summary_c,"material":material_c,"branch":"second consent reached in the SAME slot"}));
        drive_observed(&mut f.app, retained_proceed_a, "same-slot-deliver-old-proceed");
        if destination_c.exists() { publication("same-slot-new-destination-after-old-proceed", &destination_c); }
        evidence("same-slot-after-old-proceed", &json!({"old_request":pending_a,
            "new_request_before":pending_c,"new_request_after":native_pending(f.app.pending.pending_conversion_save.as_ref()),
            "state":save_state(&f.app),"losses":f.app.save_warnings.conversion_losses,
            "destination_a_exists":destination_a.exists(),"destination_c_exists":destination_c.exists(),
            "source_c_unchanged":std::fs::read(&source_c).unwrap()==source_bytes_c,
            "material":current_material(&f.app),"summary":f.app.tabs[f.app.active_tab].scene.session.document.summary_info}));
        assert_eq!(native_pending(f.app.pending.pending_conversion_save.as_ref()), pending_c,
            "A's retained callback cannot consume C's newer consent in the same slot");
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::ConversionLoss));
        assert_eq!(f.app.save_warnings.conversion_losses, losses_c);
        assert!(!destination_a.exists() && !destination_c.exists(), "old consent cannot publish another request");
        assert_eq!(std::fs::read(&source_c).unwrap(), source_bytes_c);
        assert_eq!(current_material(&f.app), material_c);
        assert_eq!(f.app.tabs[f.app.active_tab].scene.session.document.summary_info, summary_c);
        assert_eq!(f.app.tabs[f.app.active_tab].current_path, path_c);
        assert_eq!(f.app.tabs[f.app.active_tab].dirty, dirty_c);
    });
}


#[test]
fn retained_retry_and_cancel_cannot_consume_a_new_file_in_use_request_in_the_same_slot() {
    with_header_fixture(|f| {
        f.app.windows.main_window = Some(iced::window::Id::unique());
        let target_b = f._scratch.path().join("same-error-old-b.dwg");
        let target_c = f._scratch.path().join("same-error-new-c.dwg");
        let input = std::fs::read(&f.path).unwrap();
        std::fs::write(&target_b, &input).unwrap();
        std::fs::write(&target_c, &input).unwrap();
        let lock_b = crate::io::edit_lock::EditLease::acquire(&target_b).unwrap();
        let lock_c = crate::io::edit_lock::EditLease::acquire(&target_c).unwrap();
        request_save_as(&mut f.app, &target_b, "DWG 2018", "same-error-first");
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::FileInUse));
        let old = f.app.native_save_callback_id(crate::app::ModalKind::FileInUse);
        assert_ne!(old, 0);
        let retry = Message::Save(SaveMsg::FileInUseRetry(old));
        let cancel = Message::Save(SaveMsg::FileInUseCancel(old));
        drive_observed(&mut f.app, cancel.clone(), "same-error-cancel-first");
        assert!(f.app.pending.pending_save_failure.is_none());
        assert_eq!(f.app.automation_op(&json!({"op":"new"}).to_string())["ok"], true);
        let tab = f.app.tabs[f.app.active_tab].id;
        let generation = f.app.tabs[f.app.active_tab].document_generation;
        request_save_as(&mut f.app, &target_c, "DWG 2018", "same-error-second");
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::FileInUse));
        let request = f.app.pending.pending_save_failure.as_ref().unwrap().request.clone();
        assert_eq!(request.tab_id, tab);
        assert_eq!(request.document_generation, generation);
        assert_eq!(request.path, target_c);
        assert_ne!(request.callback_id, old);
        let material = current_material(&f.app);
        let path = f.app.tabs[f.app.active_tab].current_path.clone();
        let dirty = f.app.tabs[f.app.active_tab].dirty;
        drop(lock_b);
        drive_observed(&mut f.app, retry, "same-error-deliver-old-retry");
        drive_observed(&mut f.app, cancel, "same-error-deliver-old-cancel");
        let retained = &f.app.pending.pending_save_failure.as_ref().unwrap().request;
        assert_eq!(retained.request_id, request.request_id);
        assert_eq!(retained.callback_id, request.callback_id);
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::FileInUse));
        assert_eq!(current_material(&f.app), material);
        assert_eq!(f.app.tabs[f.app.active_tab].current_path, path);
        assert_eq!(f.app.tabs[f.app.active_tab].dirty, dirty);
        assert_eq!(std::fs::read(&target_b).unwrap(), input);
        assert_eq!(std::fs::read(&target_c).unwrap(), input);
        evidence("same-error-bound-callback-reached", &json!({
            "old_callback":old,"new_callback":request.callback_id,"new_request":request.request_id,
            "tab":tab,"generation":generation,"target":target_c,"old_events_delivered":true}));
        drop(lock_c);
    });
}

#[test]
fn retained_overwrite_and_cancel_cannot_consume_a_new_cas_request_in_the_same_slot() {
    with_header_fixture(|f| {
        f.app.windows.main_window = Some(iced::window::Id::unique());
        let old_path = f.path.clone();
        let mut external = crate::io::load_file(&old_path).unwrap();
        external.add_entity(EntityType::Line(Line::from_points(
            Vector3::new(0.0, 240.0, 0.0), Vector3::new(10.0, 240.0, 0.0)))).unwrap();
        let old_external = crate::io::save_to_bytes(&external, "dwg", external.version).unwrap();
        std::fs::write(&old_path, &old_external).unwrap();
        let completion = hold_public_save(&mut f.app, "same-cas-first", true);
        assert!(matches!(&completion, Message::Save(SaveMsg::Finished(o)) if o.result.as_ref().is_err_and(|e|e.externally_modified)));
        finish_held(&mut f.app, completion, false);
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::ExternalChange));
        let old = f.app.native_save_callback_id(crate::app::ModalKind::ExternalChange);
        assert_ne!(old, 0);
        let overwrite = Message::ExternalChange(ExternalChangeMsg::Overwrite(old));
        let cancel = Message::ExternalChange(ExternalChangeMsg::Cancel(old));
        drive_observed(&mut f.app, cancel.clone(), "same-cas-cancel-first");
        assert!(f.app.pending.pending_external_change.is_none());
        let c_path = f._scratch.path().join("same-cas-source-c.dwg");
        let mut c_document = document::Document::new();
        c_document.add_entity(EntityType::Line(Line::from_points(
            Vector3::new(0.0, 260.0, 0.0), Vector3::new(10.0, 260.0, 0.0)))).unwrap();
        std::fs::write(&c_path, crate::io::save_to_bytes(&c_document, "dwg", c_document.version).unwrap()).unwrap();
        assert_eq!(f.app.automation_op(&json!({"op":"open","path":c_path}).to_string())["ok"], true);
        let generation = f.app.tabs[f.app.active_tab].document_generation;
        c_document.add_entity(EntityType::Line(Line::from_points(
            Vector3::new(0.0, 280.0, 0.0), Vector3::new(10.0, 280.0, 0.0)))).unwrap();
        let c_external = crate::io::save_to_bytes(&c_document, "dwg", c_document.version).unwrap();
        std::fs::write(&c_path, &c_external).unwrap();
        let completion = hold_public_save(&mut f.app, "same-cas-second", true);
        assert!(matches!(&completion, Message::Save(SaveMsg::Finished(o)) if o.result.as_ref().is_err_and(|e|e.externally_modified)));
        finish_held(&mut f.app, completion, false);
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::ExternalChange));
        let request = f.app.pending.pending_external_change.as_ref().unwrap().request.clone();
        assert_eq!(request.document_generation, generation);
        assert_eq!(request.path, c_path);
        assert_ne!(request.callback_id, old);
        let material = current_material(&f.app);
        let path = f.app.tabs[f.app.active_tab].current_path.clone();
        let dirty = f.app.tabs[f.app.active_tab].dirty;
        drive_observed(&mut f.app, overwrite, "same-cas-deliver-old-overwrite");
        drive_observed(&mut f.app, cancel, "same-cas-deliver-old-cancel");
        let retained = &f.app.pending.pending_external_change.as_ref().unwrap().request;
        assert_eq!(retained.request_id, request.request_id);
        assert_eq!(retained.callback_id, request.callback_id);
        assert_eq!(f.app.active_modal, Some(crate::app::ModalKind::ExternalChange));
        assert_eq!(current_material(&f.app), material);
        assert_eq!(f.app.tabs[f.app.active_tab].current_path, path);
        assert_eq!(f.app.tabs[f.app.active_tab].dirty, dirty);
        assert_eq!(std::fs::read(&old_path).unwrap(), old_external);
        assert_eq!(std::fs::read(&c_path).unwrap(), c_external);
        evidence("same-cas-bound-callback-reached", &json!({
            "old_callback":old,"new_callback":request.callback_id,"new_request":request.request_id,
            "generation":generation,"target":c_path,"old_events_delivered":true}));
    });
}
