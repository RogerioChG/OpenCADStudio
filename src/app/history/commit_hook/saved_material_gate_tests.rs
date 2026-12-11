//! Controles de material e de sessão para a proposta isolada de token salvo.
//! Nenhum candidato aqui é corrigido antes da sua própria caracterização.
use super::*;
use serde_json::{json, Value};

// Canoniza os dois lados pelo mesmo codec DWG real. Compara todo o material de
// entidades/objetos/blocos/tabelas, incluindo atributos, objetos de ação,
// representações anônimas, identificadores e sinalizadores. Relógios do cabeçalho, prévias e
// a contabilidade do arquivo de origem ficam de fora; sondas específicas do cabeçalho são à parte.
fn material(doc: &document::Document) -> Value {
    let bytes = crate::io::save_to_bytes(doc, "dwg", doc.version).unwrap();
    let d = crate::io::load_bytes("material.dwg", bytes).unwrap();
    json!({"entities":d.entities().collect::<Vec<_>>(),"objects":d.objects,
        "block_records":d.block_records,"classes":d.classes,"layers":d.layers,
        "line_types":d.line_types,"text_styles":d.text_styles,"dim_styles":d.dim_styles,
        "app_ids":d.app_ids,"views":d.views,"vports":d.vports,"ucss":d.ucss,
        "file_dependencies":d.file_dependencies})
}
fn current_material(app: &OpenCADStudio) -> Value {
    material(&app.tabs[app.active_tab].document_for_save())
}
fn evidence(name: &str, value: &Value) {
    if let Some(root) = std::env::var_os("OCS_TOKEN_MATERIAL_EVIDENCE") {
        let root = std::path::PathBuf::from(root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join(format!("{name}.json")),
            serde_json::to_vec_pretty(value).unwrap(),
        )
        .unwrap();
    }
}
fn publication(name: &str, path: &std::path::Path) {
    if let Some(root) = std::env::var_os("OCS_TOKEN_MATERIAL_EVIDENCE") {
        let root = std::path::PathBuf::from(root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::copy(path, root.join(format!("{name}.dwg"))).unwrap();
    }
}

fn check_saved(app: &OpenCADStudio, expected: bool, at: &str) {
    let i = app.active_tab;
    assert_eq!(
        (app.tabs[i].dirty, app.content_matches_persisted(i)),
        (!expected, expected),
        "{at}"
    );
}
fn replay(app: &mut OpenCADStudio, undo: bool) {
    let msg = if undo {
        HistoryMsg::UndoMany(1)
    } else {
        HistoryMsg::RedoMany(1)
    };
    let _ = app.update(Message::History(msg));
}
fn author_attribute(app: &mut OpenCADStudio) {
    use crate::modules::draw::draw::attdef::{session, AttdefSession, AFLAG_LOCK};
    let remembered = {
        let mut live = session();
        let prior = AttdefSession {
            aflags: live.aflags,
            annotative: live.annotative,
            last: live.last.clone(),
            on_screen: live.on_screen,
            editor_value: live.editor_value.clone(),
        };
        *live = AttdefSession {
            aflags: AFLAG_LOCK,
            annotative: false,
            last: Vec::new(),
            on_screen: true,
            editor_value: None,
        };
        prior
    };
    let _ = app.dispatch_command("-ATTDEF");
    for text in ["", "MATERIAL_TAG", "prompt text", "", "", "0,5", "2", "0"] {
        type_line(app, text);
    }
    app.finish_all_pending_history();
    *session() = remembered;
}

fn image_session_roundtrip(prior_header_edit: bool) {
    use crate::io::xref_model::RefKind;
    use crate::ui::window::xref_manager::XrefPaletteOp;
    use document::objects::{ImageDefinition, ObjectType};
    with_header_fixture(|f| {
        let i = f.app.active_tab;
        let png = f._scratch.path().join("actual-image.png");
        image::RgbaImage::from_pixel(8, 8, image::Rgba([32, 64, 96, 255]))
            .save(&png)
            .unwrap();
        let path = png.to_string_lossy().into_owned();
        f.app.push_undo_snapshot(i, "IMAGE FIXTURE");
        let h = f.app.tabs[i].scene.session.document.allocate_handle();
        let mut definition = ImageDefinition::with_dimensions(path.as_str(), 8, 8);
        definition.handle = h;
        f.app.tabs[i]
            .scene
            .session
            .document
            .objects
            .insert(h, ObjectType::ImageDefinition(definition));
        let mut raster =
            document::entities::RasterImage::new(path.as_str(), Vector3::ZERO, 8.0, 8.0);
        raster.definition_handle = Some(h);
        f.app.tabs[i]
            .scene
            .session
            .document
            .add_entity(EntityType::RasterImage(raster))
            .unwrap();
        f.app.tabs[i].dirty = true;
        f.app.finish_all_pending_history();
        save_file(&mut f.app);
        // Abre a publicação real para remover o ruído de representação de autoria/leitura.
        let opened = f
            .app
            .automation_op(&json!({"op":"open","path":f.path}).to_string());
        assert_eq!(opened["ok"], true, "{opened}");
        let i = f.app.active_tab;
        let bytes = std::fs::read(&f.path).unwrap();
        let published = material(&crate::io::load_file(&f.path).unwrap());
        assert_eq!(
            current_material(&f.app),
            published,
            "fixture publication is material-equivalent"
        );
        check_saved(&f.app, true, "opened actual saved image");
        publication(
            if prior_header_edit {
                "image-dirty-published"
            } else {
                "image-clean-published"
            },
            &f.path,
        );
        evidence(
            if prior_header_edit {
                "image-dirty-before"
            } else {
                "image-clean-before"
            },
            &json!({"published":published,"resident":current_material(&f.app)}),
        );
        let saved_header = f.app.tabs[i].scene.session.document.header.isolines;
        if prior_header_edit {
            let _ = f.app.update(Message::Options(
                crate::ui::window::options::OptionsMsg::IsolinesChanged(saved_header + 1),
            ));
            assert_eq!(
                f.app.tabs[i].scene.session.document.header.isolines,
                saved_header + 1
            );
            assert_eq!(
                crate::io::load_file(&f.path).unwrap().header.isolines,
                saved_header
            );
            check_saved(
                &f.app,
                false,
                "real unsaved header preceding image session operation",
            );
        }
        f.app.refresh_xref_manager();
        let index = f
            .app
            .xref_ui
            .xref_manager
            .entries
            .iter()
            .position(|e| e.kind == RefKind::Image)
            .unwrap();
        let key = f.app.xref_ui.xref_manager.entries[index].key;
        let timestamp = std::time::UNIX_EPOCH + std::time::Duration::from_secs(10);
        f.app.tabs[i].xref_stat_cache.insert(key, timestamp);
        f.app.xref_ui.xref_manager.selected.insert(index);
        for op in [XrefPaletteOp::Unload, XrefPaletteOp::Reload] {
            let unloaded = matches!(op, XrefPaletteOp::Unload);
            f.app.xref_manager_op(op);
            f.app.finish_all_pending_history();
            assert_eq!(
                f.app.tabs[i].xref_unloaded.is_unloaded(key),
                unloaded,
                "real palette operation"
            );
            let stat = f.app.tabs[i].xref_stat_cache.get(&key);
            assert_eq!(
                current_material(&f.app),
                published,
                "operation changes no persisted material"
            );
            assert_eq!(std::fs::read(&f.path).unwrap(), bytes);
            check_saved(&f.app, !prior_header_edit, "post image session operation");
            evidence(
                &format!("image-{prior_header_edit}-unload-{unloaded}-post"),
                &json!({"published":published,"resident":current_material(&f.app),"dirty":f.app.tabs[i].dirty,"matches":f.app.content_matches_persisted(i)}),
            );
            replay(&mut f.app, true);
            assert_eq!(f.app.tabs[i].xref_unloaded.is_unloaded(key), !unloaded);
            assert_eq!(current_material(&f.app), published);
            check_saved(&f.app, !prior_header_edit, "Undo image session");
            evidence(
                &format!("image-{prior_header_edit}-unload-{unloaded}-undo"),
                &json!({"published":published,"resident":current_material(&f.app),"dirty":f.app.tabs[i].dirty,"matches":f.app.content_matches_persisted(i)}),
            );
            replay(&mut f.app, false);
            assert_eq!(f.app.tabs[i].xref_unloaded.is_unloaded(key), unloaded);
            assert_eq!(f.app.tabs[i].xref_stat_cache.get(&key), stat);
            assert_eq!(current_material(&f.app), published);
            check_saved(&f.app, !prior_header_edit, "Redo image session");
            evidence(
                &format!("image-{prior_header_edit}-unload-{unloaded}-redo"),
                &json!({"published":published,"resident":current_material(&f.app),"dirty":f.app.tabs[i].dirty,"matches":f.app.content_matches_persisted(i)}),
            );
            assert_eq!(std::fs::read(&f.path).unwrap(), bytes);
        }
    });
}

#[test]
fn saved_image_unload_reload_and_replay_preserve_the_clean_content_baseline() {
    image_session_roundtrip(false);
}
#[test]
fn image_session_replay_preserves_a_real_unsaved_header_edit() {
    image_session_roundtrip(true);
}

#[test]
fn bsaveas_then_native_save_then_bclose_preserves_complete_published_material_and_cleanliness() {
    with_header_fixture(|f| {
        let reference = prepare_block_edit_save_probe(f);
        let i = f.app.active_tab;
        let _ = f
            .app
            .dispatch_command(&format!("BEDIT_BEGIN:{}", reference.value()));
        assert!(f.app.tabs[i].active_block_edit.is_some());
        author_attribute(&mut f.app);
        f.app.observe_block_edit_material(i, "before-copy");
        let _ = f.app.dispatch_command("BSAVEAS:MATERIAL_COPY");
        f.app.observe_block_edit_material(i, "after-copy-checkpoint");
        assert_eq!(
            f.app.tabs[i]
                .active_block_edit_session()
                .unwrap()
                .block_name,
            "MATERIAL_COPY"
        );
        assert!(
            f.app.tabs[i]
                .scene
                .session
                .document
                .block_records
                .get("MATERIAL_COPY")
                .unwrap()
                .flags
                .has_attributes
        );
        f.app.observe_block_edit_material(i, "before-native-save");
        save_file(&mut f.app);
        f.app.observe_block_edit_material(i, "after-native-save");
        if let Some(root) = std::env::var_os("OCS_TOKEN_MATERIAL_EVIDENCE") {
            std::fs::write(std::path::PathBuf::from(root).join("bsaveas-published-readback.debug"),
                format!("{:#?}", crate::io::load_file(&f.path).unwrap())).unwrap();
        }
        let published = material(&crate::io::load_file(&f.path).unwrap());
        let before = current_material(&f.app);
        publication("bsaveas-published", &f.path);
        evidence(
            "bsaveas-before-close",
            &json!({"published":published,"resident":before}),
        );
        assert_eq!(
            before, published,
            "all block preparation preceded the real writer"
        );
        let bytes = std::fs::read(&f.path).unwrap();
        f.app.observe_block_edit_material(i, "before-close");
        let _ = f.app.dispatch_command("BCLOSE");
        f.app.observe_block_edit_material(i, "after-close");
        assert!(f.app.tabs[i].active_block_edit.is_none());
        let after = current_material(&f.app);
        evidence(
            "bsaveas-after-close",
            &json!({"published":published,"resident":after,"dirty":f.app.tabs[i].dirty,"matches":f.app.content_matches_persisted(i)}),
        );
        assert_eq!(
            after, published,
            "BCLOSE without edits preserves full saved material"
        );
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes);
        check_saved(&f.app, true, "BSAVEAS content saved before BCLOSE");
    });
}

// Esta visão não passa por um codec: ela evita aceitar uma
// publicação só porque o codec omitiu os mesmos dados de autoria duas vezes.
fn dynamic_semantics(doc: &document::Document, definition: Handle, reference: Handle) -> Value {
    use crate::scene::block_actions as actions;
    let parameters=actions::all_parameters(doc,definition).into_iter().map(|p|json!({
        "handle":p.handle.value(),"id":p.id,"grip":p.grip.value(),"grip_location":p.grip_location.map(|v|v.to_array()),
        "name":p.name,"base":p.base.to_array(),"end":p.end.to_array(),"linear":p.linear,"point":p.point,"xy":p.xy,
        "polar":p.polar,"rotation":p.rotation,"flip":p.flip,"reference":p.reference.to_array()})).collect::<Vec<_>>();
    let actions=actions::actions(doc,definition).into_iter().map(|(handle,action,kind,node)| {
        let native=match doc.objects.get(&handle) {Some(document::objects::ObjectType::DynamicBlock(object))=>json!(&object.data),_=>Value::Null};
        json!({"handle":handle.value(),"action":action,"kind":format!("{kind:?}"),"node":node,"native":native})
    }).collect::<Vec<_>>();
    let mut attributes=doc.entities().filter_map(|entity|match entity {
        EntityType::AttributeDefinition(attribute)=>{
            let mut payload=serde_json::to_value(attribute).unwrap();
            // Os campos de autoria tipados são comparados diretamente; as propriedades
            // comuns de exibição decodificadas também são cobertas pela visão completa do material.
            payload.as_object_mut().unwrap().remove("common");
            Some(json!({"handle":attribute.common.handle.value(),"owner":attribute.common.owner_handle.value(),"layer":attribute.common.layer,"payload":payload}))
        },_=>None}).collect::<Vec<_>>();
    attributes.sort_by_key(|value| value["handle"].as_u64().unwrap());
    let EntityType::Insert(insert) = doc
        .get_entity(reference)
        .expect("actual evaluated reference")
    else {
        panic!("insert")
    };
    let record = doc
        .block_records
        .get(&insert.block_name)
        .expect("actual anonymous representation");
    json!({"parameters":parameters,"actions":actions,"attributes":attributes,
        "definition":doc.dynamic_definition_for_insert(reference).map(|h|h.value()),
        "representation":{"name":record.name,"flags":record.flags,"members":record.entity_handles,"end":record.block_end_handle}})
}
fn require_dynamic_material(value: &Value, definition: Handle) {
    assert!(
        !value["parameters"].as_array().unwrap().is_empty(),
        "publication retains parameters"
    );
    assert!(
        !value["actions"].as_array().unwrap().is_empty(),
        "publication retains actions"
    );
    assert!(
        !value["attributes"].as_array().unwrap().is_empty(),
        "publication retains attributes"
    );
    assert_eq!(
        value["definition"],
        json!(definition.value()),
        "publication retains the dynamic-definition association"
    );
    assert_ne!(value["representation"]["name"], json!("SAVE_TOKEN_PROBE"));
    assert!(
        !value["representation"]["members"]
            .as_array()
            .unwrap()
            .is_empty(),
        "publication retains anonymous representation members"
    );
}

#[test]
fn dynamic_bsave_cannot_bind_an_unpublished_material_image_to_the_old_saved_token() {
    use crate::scene::block_actions::{self as actions, Kind};
    with_header_fixture(|f| {
        lifecycle::own_recovery_folder(&mut f.app, f._scratch.path());
        let reference = prepare_block_edit_save_probe(f);
        let i = f.app.active_tab;
        let _ = f
            .app
            .dispatch_command(&format!("BEDIT_BEGIN:{}", reference.value()));
        let def = f.app.tabs[i].active_block_edit_session().unwrap().br_handle;
        author_attribute(&mut f.app);
        let _ = f.app.run_command_line("BPARAMETER LINEAR 0,0 10,0 5,2");
        let parameter =
            actions::parameters(&f.app.tabs[i].scene.session.document, def, Kind::Move)[0].clone();
        let targets = f.app.tabs[i]
            .scene
            .session
            .document
            .block_records
            .get("SAVE_TOKEN_PROBE")
            .unwrap()
            .entity_handles
            .clone();
        actions::create(
            &mut f.app.tabs[i].scene.session.document,
            def,
            Kind::Move,
            parameter.handle,
            &targets,
            glam::DVec3::ZERO,
        )
        .unwrap();
        let recovery = f.app.autosave_target(i);
        let task = f.app.dispatch_command("BSAVE");
        f.app.drive_headless_task(task).unwrap();
        assert!(
            !f.app
                .file_jobs
                .active_save_jobs
                .contains_key(&f.app.tabs[i].id),
            "setup BSAVE recovery Task completed"
        );
        assert!(recovery.starts_with(f._scratch.path()) && recovery.is_file());
        check_saved(
            &f.app,
            false,
            "recovery autosave cannot confirm the manual drawing",
        );
        publication("dynamic-setup-recovery", &recovery);
        let task = f.app.dispatch_command("BCLOSE");
        f.app.drive_headless_task(task).unwrap();
        f.app.tabs[i]
            .scene
            .session
            .selection_set
            .selected
            .insert(reference);
        f.app.refresh_properties();
        let grip = f.app.tabs[i]
            .selected_grips
            .iter()
            .find(|g| crate::app::block_actions::is_test_grip(g.id))
            .unwrap()
            .id;
        assert!(f.app.start_test_action_grip(reference, grip));
        type_line(&mut f.app, "12,0");
        let EntityType::Insert(insert) = f.app.tabs[i]
            .scene
            .session
            .document
            .get_entity(reference)
            .unwrap()
        else {
            panic!("insert")
        };
        assert_ne!(
            insert.block_name, "SAVE_TOKEN_PROBE",
            "evaluated anonymous representation really exists"
        );
        let _ = f
            .app
            .dispatch_command(&format!("BEDIT_BEGIN:{}", reference.value()));
        assert_eq!(
            f.app.tabs[i].active_block_edit_session().unwrap().br_handle,
            def
        );
        draw(&mut f.app, 65);
        eprintln!(
            "dynamic before final boundary: pending={}, live={}, active_cmd={:?}",
            f.app.tabs[i].history.pending.is_some(),
            f.app.tabs[i].history.commit_hook.has_unfinalized_live(),
            f.app.tabs[i].active_cmd.as_deref().map(|c| c.name())
        );
        f.app.finish_all_pending_history();
        eprintln!(
            "dynamic after final boundary: pending={}, live={}, active_cmd={:?}",
            f.app.tabs[i].history.pending.is_some(),
            f.app.tabs[i].history.commit_hook.has_unfinalized_live(),
            f.app.tabs[i].active_cmd.as_deref().map(|c| c.name())
        );
        assert!(
            f.app.tabs[i].active_cmd.is_none(),
            "publication must start after a real command boundary"
        );
        assert!(
            f.app.tabs[i].history.pending.is_none(),
            "publication must capture a completed pending scope"
        );
        assert!(
            !f.app.tabs[i].history.commit_hook.has_unfinalized_live(),
            "publication must capture finalized live content"
        );
        f.b = lines(&f.app.tabs[i].scene.session.document);
        assert!(
            f.b.iter().any(|line| line.1 == 65.0 && line.3 == 65.0),
            "real LINE edit exists before public publication"
        );
        assert!(
            !f.app
                .file_jobs
                .active_save_jobs
                .contains_key(&f.app.tabs[i].id),
            "no earlier Task was discarded"
        );
        let semantic_before = dynamic_semantics(&f.app.tabs[i].document_for_save(), def, reference);
        require_dynamic_material(&semantic_before, def);
        let completion = lifecycle::hold_public_save(&mut f.app, "dynamic-public", true);
        let Message::Save(SaveMsg::Finished(outcome)) = &completion else {
            unreachable!()
        };
        assert!(
            outcome.result.is_ok(),
            "actual public writer: {:?}",
            outcome.result
        );
        let published_bytes = std::fs::read(&f.path).unwrap();
        publication("dynamic-bsave-published", &f.path);
        let published_document = crate::io::load_file(&f.path).unwrap();
        let semantic_published = dynamic_semantics(&published_document, def, reference);
        require_dynamic_material(&semantic_published, def);
        evidence(
            "dynamic-native-semantics",
            &json!({"before":semantic_before,"published":semantic_published}),
        );
        assert_eq!(semantic_before,semantic_published,"published parameters/actions/attributes/representation cannot disappear behind codec normalization");
        let captured = f.app.tabs[i]
            .saved_content
            .native_saves
            .get(&outcome.job_id)
            .unwrap()
            .clone();
        eprintln!("dynamic real publication capture: {captured:?}");
        let _ = f.app.update(completion);
        assert_eq!(std::fs::read(&f.path).unwrap(), published_bytes);
        check_saved(
            &f.app,
            true,
            "dynamic native publication completed at a stable boundary",
        );
        let published = material(&crate::io::load_file(&f.path).unwrap());
        let before = current_material(&f.app);
        evidence(
            "dynamic-bsave-before",
            &json!({"published":published,"resident":before}),
        );
        assert_eq!(
            before, published,
            "native writer published complete editable B before BSAVE preparation"
        );
        let bytes = std::fs::read(&f.path).unwrap();
        let task = f.app.dispatch_command("BSAVE");
        f.app.drive_headless_task(task).unwrap();
        assert!(
            !f.app
                .file_jobs
                .active_save_jobs
                .contains_key(&f.app.tabs[i].id),
            "final BSAVE recovery Task completed"
        );
        let task = f.app.dispatch_command("BCLOSE");
        f.app.drive_headless_task(task).unwrap();
        assert!(f.app.tabs[i].active_block_edit.is_none());
        let after = current_material(&f.app);
        let equal = after == published;
        evidence(
            "dynamic-bsave-after",
            &json!({"published":published,"resident":after,"equal":equal,"dirty":f.app.tabs[i].dirty,"matches":f.app.content_matches_persisted(i)}),
        );
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes);
        check_saved(
            &f.app,
            equal,
            "BSAVE material image versus actual publication",
        );
    });
}

#[test]
fn unknown_lineage_keeps_session_visibility_transparent_after_real_live_update() {
    with_header_fixture(|f| {
        let i = f.app.active_tab;
        f.app.push_undo_snapshot(i, "LIVE SOURCE");
        let live = f.app.tabs[i]
            .scene
            .add_entity(EntityType::Line(Line::from_points(
                Vector3::new(0.0, 50.0, 0.0),
                Vector3::new(10.0, 50.0, 0.0),
            )));
        f.app.tabs[i].dirty = true;
        f.app.finish_pending_history(i);
        f.app.defer_live_entity_history_after(i, live);
        let before = f.app.tabs[i]
            .scene
            .session
            .visibility
            .object_isolation
            .clone();
        let hidden = line_handles(&f.app)[0];
        f.app.tabs[i]
            .scene
            .session
            .visibility
            .object_isolation
            .hidden
            .insert(hidden);
        f.app
            .push_object_visibility_history(i, "SESSION VISIBILITY", before, Vec::new());
        let old = f.app.tabs[i].scene.session.document.header.isolines;
        let _ = f.app.update(Message::Options(
            crate::ui::window::options::OptionsMsg::IsolinesChanged(old + 1),
        ));
        let mut changed = f.app.tabs[i]
            .scene
            .session
            .document
            .get_entity(live)
            .unwrap()
            .clone();
        let EntityType::Line(line) = &mut changed else {
            unreachable!()
        };
        line.end.x = 15.0;
        let _ = f.app.apply_cmd_result(crate::command::CmdResult::Edit(
            crate::command::result::DocumentEdit::UpdateLiveEntity {
                handle: live,
                entity: changed,
                finish: false,
            },
        ));
        let _ = f.app.apply_cmd_result(crate::command::CmdResult::Edit(
            crate::command::result::DocumentEdit::FinalizeLiveEntity(live),
        ));
        f.app.finish_all_pending_history();
        assert_eq!(
            f.app.tabs[i].scene.session.document.header.isolines,
            old + 1
        );
        assert!(
            matches!(
                f.app.tabs[i].history.undo_stack.last(),
                Some(crate::app::tab_document::HistorySnapshot::ObjectVisibility(
                    _
                ))
            ),
            "V remains the actual replay target after invalidation"
        );
        save_file(&mut f.app);
        let published = material(&crate::io::load_file(&f.path).unwrap());
        let bytes = std::fs::read(&f.path).unwrap();
        publication("unknown-session-published", &f.path);
        evidence(
            "unknown-session-before",
            &json!({"published":published,"resident":current_material(&f.app)}),
        );
        replay(&mut f.app, true);
        let undo = (f.app.tabs[i].dirty, f.app.content_matches_persisted(i));
        assert!(!f.app.tabs[i]
            .scene
            .session
            .visibility
            .object_isolation
            .hidden
            .contains(&hidden));
        assert_eq!(current_material(&f.app), published);
        assert_eq!(
            f.app.tabs[i].scene.session.document.header.isolines,
            old + 1
        );
        replay(&mut f.app, false);
        let redo = (f.app.tabs[i].dirty, f.app.content_matches_persisted(i));
        evidence(
            "unknown-session-after",
            &json!({"published":published,"resident":current_material(&f.app),"undo":undo,"redo":redo}),
        );
        assert!(f.app.tabs[i]
            .scene
            .session
            .visibility
            .object_isolation
            .hidden
            .contains(&hidden));
        assert_eq!(current_material(&f.app), published);
        assert_eq!(std::fs::read(&f.path).unwrap(), bytes);
        assert_eq!(
            (undo, redo),
            ((false, true), (false, true)),
            "unknown lineage must not erase the real session-only type"
        );
    });
}

fn request(app: &mut OpenCADStudio, mut req: Value) -> Value {
    let state = app.control_state();
    req["protocol"] = json!(1);
    req["document_id"] = state["document_id"].clone();
    req["revision"] = state["revision"].clone();
    req["client_id"] = json!("saved-token-material");
    static NEXT_REQUEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let request = NEXT_REQUEST.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    req["request_id"] = json!(format!("material-xref-path-{request}"));
    let (response, task) = app.control_request(req.clone());
    app.drive_headless_task(task).unwrap();
    if matches!(response["status"].as_str(), Some("accepted" | "running")) {
        app.control_request(json!({"op":"operation","request_id":req["request_id"]}))
            .0
    } else {
        response
    }
}
fn resolved_reference(host: &std::path::Path, stored: &str) -> std::path::PathBuf {
    let value = std::path::Path::new(stored);
    let value = if value.is_absolute() {
        value.to_owned()
    } else {
        host.parent().unwrap().join(value)
    };
    value
        .canonicalize()
        .expect("reference destination actually exists")
}

#[test]
fn file_saveas_rebase_and_xref_path_replay_cannot_certify_a_different_reference_as_saved() {
    use crate::app::{SaveContinuation, SavePurpose};
    with_header_fixture(|f| {
        let old = f._scratch.path().join("old");
        let new = f._scratch.path().join("new");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        let mut source = document::Document::new();
        source
            .add_entity(EntityType::Line(Line::from_points(
                Vector3::ZERO,
                Vector3::new(4.0, 7.0, 0.0),
            )))
            .unwrap();
        let source_bytes = crate::io::save_to_bytes(&source, "dwg", source.version).unwrap();
        for name in ["ref-a.dwg", "ref-b.dwg"] {
            std::fs::write(old.join(name), &source_bytes).unwrap();
        }
        // Um destino-sombra torna observável a mudança do destino resolvido,
        // em vez de depender só de um status de arquivo ausente após uma reaplicação incorreta do histórico.
        let mut shadow = source.clone();
        shadow
            .add_entity(EntityType::Line(Line::from_points(
                Vector3::ZERO,
                Vector3::new(99.0, 99.0, 0.0),
            )))
            .unwrap();
        std::fs::write(
            new.join("ref-b.dwg"),
            crate::io::save_to_bytes(&shadow, "dwg", shadow.version).unwrap(),
        )
        .unwrap();
        let i = f.app.active_tab;
        f.app.push_undo_snapshot(i, "XREF FIXTURE");
        let mut block = document::tables::BlockRecord::new("MATERIAL_XREF");
        block.handle = f.app.tabs[i].scene.session.document.allocate_handle();
        block.block_entity_handle = f.app.tabs[i].scene.session.document.allocate_handle();
        block.block_end_handle = f.app.tabs[i].scene.session.document.allocate_handle();
        block.flags.is_xref = true;
        block.xref_path = old.join("ref-a.dwg").to_string_lossy().into_owned();
        let key = block.handle;
        f.app.tabs[i]
            .scene
            .session
            .document
            .block_records
            .add(block)
            .unwrap();
        f.app.tabs[i]
            .scene
            .session
            .document
            .add_entity(EntityType::Insert(document::entities::Insert::new(
                "MATERIAL_XREF",
                Vector3::ZERO,
            )))
            .unwrap();
        f.app.tabs[i].dirty = true;
        f.app.finish_all_pending_history();
        let host = old.join("host.dwg");
        f.app.prepare_native_save(i).expect("native save preparation succeeds");
        let task = f.app.queue_native_save(
            i,
            host.clone(),
            f.app.tabs[i].scene.session.document.version,
            SavePurpose::SaveAs,
            SaveContinuation::None,
            true,
            true,
        );
        f.app.drive_headless_task(task).unwrap();
        assert_eq!(f.app.tabs[i].current_path.as_ref(), Some(&host));
        let response = request(
            &mut f.app,
            json!({"op":"xref_set_path","id":format!("{:X}",key.value()),"path":"ref-a.dwg"}),
        );
        assert_eq!(
            response["ok"], true,
            "establish real relative A under old host: {response}"
        );
        f.app.finish_all_pending_history();
        save_file(&mut f.app);
        // Dá ao instantâneo inicial um caminho relativo real sob a sua base real.
        let old_path = f.app.tabs[i]
            .scene
            .session
            .document
            .block_records
            .get("MATERIAL_XREF")
            .unwrap()
            .xref_path
            .clone();
        assert_eq!(
            resolved_reference(&host, &old_path),
            old.join("ref-a.dwg").canonicalize().unwrap()
        );
        let response = request(
            &mut f.app,
            json!({"op":"xref_set_path","id":format!("{:X}",key.value()),"path":"ref-b.dwg"}),
        );
        assert_eq!(response["ok"], true, "real XREF-PATH control: {response}");
        f.app.finish_all_pending_history();
        assert_eq!(
            f.app.tabs[i]
                .scene
                .session
                .document
                .block_records
                .get("MATERIAL_XREF")
                .unwrap()
                .xref_path,
            "ref-b.dwg"
        );
        let destination = new.join("host.dwg");
        f.app.prepare_native_save(i).expect("native save preparation succeeds");
        let task = f.app.queue_native_save(
            i,
            destination.clone(),
            f.app.tabs[i].scene.session.document.version,
            SavePurpose::SaveAs,
            SaveContinuation::None,
            true,
            true,
        );
        f.app.drive_headless_task(task).unwrap();
        assert_eq!(f.app.tabs[i].current_path.as_ref(), Some(&destination));
        let saved = crate::io::load_file(&destination).unwrap();
        let stored = saved
            .block_records
            .get("MATERIAL_XREF")
            .unwrap()
            .xref_path
            .clone();
        let target = resolved_reference(&destination, &stored);
        assert_eq!(
            target,
            old.join("ref-b.dwg").canonicalize().unwrap(),
            "SaveAs really rebased C to the original target"
        );
        let published = material(&saved);
        assert_eq!(current_material(&f.app), published);
        let bytes = std::fs::read(&destination).unwrap();
        publication("file-saveas-xref-published", &destination);
        replay(&mut f.app, true);
        replay(&mut f.app, false);
        let resident = f.app.tabs[i]
            .scene
            .session
            .document
            .block_records
            .get("MATERIAL_XREF")
            .unwrap()
            .xref_path
            .clone();
        let resolved = resolved_reference(&destination, &resident);
        let after = current_material(&f.app);
        let equal = after == published && resolved == target;
        evidence(
            "file-saveas-xref-replay",
            &json!({"published":published,"resident":after,"saved_path":stored,"resident_path":resident,"base":destination,"saved_target":target,"resident_target":resolved,"dirty":f.app.tabs[i].dirty,"matches":f.app.content_matches_persisted(i)}),
        );
        assert_eq!(std::fs::read(&destination).unwrap(), bytes);
        check_saved(
            &f.app,
            equal,
            "SaveAs XREF replay material/base/target versus actual C",
        );
    });
}

#[path = "saved_lifecycle_gate_tests.rs"]
mod lifecycle;
