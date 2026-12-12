//! Operações do Gerenciador de projetos (revalidação F0/F1 de 11/12/2026): mensagem
//! de salvar por operação, Aplicar durante a verificação do índice, aviso de índice
//! só com mudança real, WDP exportado fora da pasta e modo de tag sequencial.
use super::*;

fn open_all(app: &mut OpenCADStudio) {
    let ids: Vec<_> = app.palettes.electrical.project.session.as_ref().unwrap().manifest.sheets.iter().map(|s| s.id.to_string()).collect();
    for id in ids {
        let epoch = app.palettes.electrical.project.epoch;
        let task = app.on_electrical_project(ProjectMsg::Open { epoch, id });
        drive(app, task);
    }
}

fn form_set(app: &mut OpenCADStudio, values: &[(&str, &str)]) {
    let form = app.palettes.electrical.project.state.form.as_mut().expect("open form");
    for (key, value) in values {
        form.fields.iter_mut().find(|f| f.key == *key).unwrap_or_else(|| panic!("missing field {key}")).value = (*value).into();
    }
}

fn submit(app: &mut OpenCADStudio) {
    let epoch = app.palettes.electrical.project.epoch;
    let task = app.on_electrical_project(ProjectMsg::Submit { epoch });
    drive(app, task);
}

fn observe(app: &mut OpenCADStudio) {
    let task = app.project_observe();
    drive(app, task);
}

const REBUILD: &str = "Project index requires rebuild";

#[test]
fn f1_save_first_message_names_the_operation_instead_of_packaging() {
    let (_dir, mut app) = fixture(2);
    open_all(&mut app);
    let i = app.active_tab;
    app.tabs[i].dirty = true;
    let cases: [(&str, fn(&mut OpenCADStudio) -> Task<Message>); 3] = [
        ("Save project drawings before updating signal references.", |app| app.project_references(true).unwrap()),
        ("Save project drawings before updating cross-references.", |app| app.project_references(false).unwrap()),
        ("Save project drawings before updating the project.", |app| {
            let task = app.project_command("AEPROJUPDATE", "");
            app.drive_headless_task(task).unwrap();
            app.project_submit()
        }),
    ];
    for (expected, run_it) in cases {
        app.palettes.electrical.project.error = None;
        let task = run_it(&mut app);
        drive(&mut app, task);
        let error = app.palettes.electrical.project.error.clone().expect("the panel explains why nothing ran");
        assert_eq!(error, expected);
        assert!(!error.contains("packag"));
        assert!(!app.palettes.electrical.project.busy);
    }
}

#[test]
fn f1_apply_runs_while_the_background_index_check_is_pending() {
    let (_dir, mut app) = fixture(2);
    let task = app.project_rebuild();
    drive(&mut app, task);
    assert!(app.palettes.electrical.project.source_key.is_some());
    let task = app.project_command("AEPROJUPDATE", "");
    drive(&mut app, task);
    form_set(&mut app, &[("tags", "0"), ("wires", "0"), ("ladders", "0"), ("xref", "1"), ("title", "0")]);
    // A verificação periódica das fontes começa logo antes do clique em Aplicar.
    app.palettes.electrical.project.source_poll = Some(iced::time::Instant::now() - std::time::Duration::from_secs(6));
    let epoch = app.palettes.electrical.project.epoch;
    let check = app.project_observe();
    assert!(!app.palettes.electrical.project.busy, "the index check must not occupy the panel");
    assert_eq!(app.palettes.electrical.project.epoch, epoch, "the index check must keep the form's widget state");
    let apply = app.on_electrical_project(ProjectMsg::Submit { epoch });
    assert!(app.palettes.electrical.project.busy, "Apply must start on the first click");
    drive(&mut app, check);
    drive(&mut app, apply);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
    assert!(app.palettes.electrical.project.status.starts_with("Project operation applied"), "{}", app.palettes.electrical.project.status);
    assert_eq!(app.palettes.electrical.project.checks, 0);
}

#[test]
fn f1_index_warning_only_after_a_real_drawing_change() {
    let (_dir, mut app) = fixture(2);
    open_all(&mut app);
    let task = app.project_rebuild();
    drive(&mut app, task);
    observe(&mut app);
    assert_eq!(index_state(&app), "fresh");
    assert_ne!(app.palettes.electrical.project.status, REBUILD);
    // Zoom, troca de aba ou abrir o painel: muda o estado da sessão, não o desenho.
    let i = app.active_tab;
    app.tabs[i].dirty = true;
    app.tabs[i].edit_revision += 1;
    observe(&mut app);
    app.tabs[i].dirty = false;
    observe(&mut app);
    assert_ne!(app.palettes.electrical.project.status, REBUILD);
    assert_eq!(index_state(&app), "fresh");
    // AEXREF publica desenhos e mantém o índice em dia.
    let task = app.project_references(false).unwrap();
    drive(&mut app, task);
    observe(&mut app);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
    assert_ne!(app.palettes.electrical.project.status, REBUILD);
    assert_eq!(index_state(&app), "fresh");
    // Uma edição real do desenho desatualiza o índice.
    let i = app.active_tab;
    app.electrical(i, Request::InsertComponent { symbol: "HPB11".into(), at: p(80.0, -20.0), values: vec![("TAG1".into(), "NOVO".into())] });
    // O passo de desfazer fecha no fim da mensagem, como no aplicativo.
    app.finish_all_pending_history();
    observe(&mut app);
    assert_eq!(app.palettes.electrical.project.status, REBUILD);
    assert_eq!(index_state(&app), "stale");
}

#[test]
fn f1_wdp_exported_outside_the_project_folder_imports_back() {
    let (dir, app) = fixture(2);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let elsewhere = tempfile::tempdir().unwrap();
    let import = |wdp: &std::path::Path| {
        let mut selection = wdp_import::acquire_native(wdp)?;
        let name = selection.name.clone();
        let prepared = run(wdp_import::prepare_wdp(&name, &selection.bytes, &mut selection.sources, None))?;
        let target = tempfile::tempdir().unwrap();
        let imported = run(wdp_import::import_new(Repository::new(target.path().join("importado.ocep").to_string_lossy().into_owned())?, prepared))?;
        Ok::<_, String>(imported.manifest.sheets.len())
    };
    // Fora da pasta do projeto (antes: "fonte WDP autorizada ausente") e dentro dela.
    for folder in [elsewhere.path(), dir.path()] {
        let wdp = folder.join("Teste F1.wdp");
        operations::export_wdp(&session, &wdp).unwrap();
        assert_eq!(import(&wdp), Ok(2), "{}", wdp.display());
    }
    // Caminhos com `..` também são lidos a partir do WDP.
    let project = std::fs::canonicalize(dir.path()).unwrap();
    let lines: Vec<String> = session.manifest.sheets.iter()
        .map(|sheet| format!("..\\{}\\{}", project.file_name().unwrap().to_string_lossy(), sheet.path.replace('/', "\\")))
        .collect();
    let wdp = elsewhere.path().join("Relativo.wdp");
    std::fs::write(&wdp, lines.join("\r\n")).unwrap();
    assert_eq!(import(&wdp), Ok(2));
}

/// Uma segunda bobina (pai) na folha `n`, gravada no desenho salvo.
fn add_coil(app: &mut OpenCADStudio, n: usize, tag: &str) {
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let i = app.active_tab;
    app.tabs[i].scene.session.document = saved_document(&session, n);
    app.electrical(i, Request::InsertComponent { symbol: "HCR1".into(), at: p(120.0, -20.0), values: vec![("TAG1".into(), tag.into())] });
    let bytes = ocs_save::serialize_document(&app.tabs[i].scene.session.document, "dwg").unwrap();
    run(session.repo.write(&session.manifest.sheets[n].path, &bytes, None, false)).unwrap();
}

fn parent_tags(app: &OpenCADStudio) -> Vec<String> {
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    (0..session.manifest.sheets.len()).flat_map(|n| {
        drawing::read(&saved_document(session, n)).schematic.components.into_iter()
            .filter(|c| c.role == ocs_electrical::symbols::Role::Parent).map(|c| c.tag).collect::<Vec<_>>()
    }).collect()
}

#[test]
fn f1_update_form_sequential_tag_mode_starts_at_900_on_every_sheet() {
    let (_dir, mut app) = fixture(2);
    {
        let session = app.palettes.electrical.project.session.as_mut().unwrap();
        let mut next = session.manifest.clone();
        next.defaults.insert("OCS_STANDARD".into(), "IEC".into());
        next.defaults.insert("TAGFMT".into(), "%F%N".into());
        run(session.save_manifest(next)).unwrap();
    }
    add_coil(&mut app, 1, "SEGUNDA");
    // As propriedades do projeto e do desenho também oferecem o modo de tag.
    let task = app.project_command("AEPROJECTPROPERTIES", "");
    drive(&mut app, task);
    let field = app.palettes.electrical.project.state.form.as_ref().unwrap().fields.iter().find(|f| f.key == "TAGMODE").cloned().unwrap();
    assert_eq!((field.value.as_str(), field.page), ("R", 1));
    assert_eq!(field.options, [("R".to_string(), "Line reference".to_string()), ("S".into(), "Sequential".into())]);
    let task = app.project_command("AESHEETPROPERTIES", "");
    drive(&mut app, task);
    assert!(app.palettes.electrical.project.state.form.as_ref().unwrap().fields.iter().any(|f| f.key == "TAGMODE" && f.options.len() == 3));
    // Atualizar projeto: modo sequencial, início 900, só as tags.
    let task = app.project_command("AEPROJUPDATE", "");
    drive(&mut app, task);
    assert_eq!(app.palettes.electrical.project.state.form.as_ref().unwrap().fields.iter().find(|f| f.key == "tagmode").unwrap().value, "R");
    form_set(&mut app, &[("tagmode", "S"), ("start", "900"), ("tags", "1"), ("wires", "0"), ("ladders", "0"), ("xref", "1"), ("title", "0")]);
    submit(&mut app);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
    assert_eq!(app.palettes.electrical.project.session.as_ref().unwrap().manifest.defaults.get("TAGMODE").map(String::as_str), Some("S"));
    assert_eq!(parent_tags(&app), ["K900", "K901"]);
    // Os contatos da folha 2 acompanham a bobina K900.
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    assert!(drawing::read(&saved_document(session, 1)).schematic.components.iter().any(|c| c.role == ocs_electrical::symbols::Role::Child && c.tag == "K900"));
    // O formulário volta com o modo do projeto e o último número inicial.
    let task = app.project_command("AEPROJUPDATE", "");
    drive(&mut app, task);
    let form = app.palettes.electrical.project.state.form.as_ref().unwrap();
    let value = |key: &str| form.fields.iter().find(|f| f.key == key).unwrap().value.clone();
    assert_eq!((value("tagmode"), value("start")), ("S".into(), "900".into()));
}
