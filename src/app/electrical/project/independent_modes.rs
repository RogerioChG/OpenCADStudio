// SÓ PREPARADO: sem compilação/execução. Incluído em project::tests.
// Contrato público do diálogo confirmado pelo coordenador: o início sobrepõe só a
// numeração sequencial; não pode mudar TAGMODE/WIREMODE. Os wrappers internos
// propositalmente NÃO são usados como a operação sob teste.

fn fm_add_parent(app: &mut OpenCADStudio, symbol: &str, at: ocs_electrical::geom::P2, old_tag: &str) {
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let i = app.active_tab;
    app.tabs[i].scene.session.document = saved_document(&session, 0);
    app.electrical(i, Request::InsertComponent { symbol: symbol.into(), at,
        values: vec![("TAG1".into(), old_tag.into())] });
    let doc = &app.tabs[i].scene.session.document;
    assert!(drawing::read(doc).schematic.components.iter().any(|c| c.tag == old_tag), "fixture insertion must succeed");
    let bytes = ocs_save::serialize_document(doc, "dwg").unwrap();
    run(session.repo.write(&session.manifest.sheets[0].path, &bytes, None, false)).unwrap();
}

fn fm_settings(app: &mut OpenCADStudio, defaults: &[(&str, &str)], overrides: &[(&str, &str)]) {
    let session = app.palettes.electrical.project.session.as_mut().unwrap();
    let mut next = session.manifest.clone();
    next.sheets[0].number = "7A".into(); next.sheets[0].drawing = "Å-07".into();
    for (key, value) in defaults { next.defaults.insert((*key).into(), (*value).into()); }
    for (key, value) in overrides { next.sheets[0].overrides.insert((*key).into(), (*value).into()); }
    run(session.save_manifest(next)).unwrap();
}

fn fm_effective_snapshot(app: &OpenCADStudio) -> (Document, drawing::Snapshot) {
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let doc = saved_document(session, 0);
    let mut snapshot = drawing::read(&doc);
    // O oráculo independente usa a herança atual do manifesto, NÃO o WD_M obsoleto.
    let values = session.manifest.effective(&session.manifest.sheets[0]);
    snapshot.schematic.settings = ocs_electrical::settings::Settings::from_pairs(values.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    (doc, snapshot)
}

fn fm_submit_ui(app: &mut OpenCADStudio, tags: bool, wires: bool, start: u32, ladder: Option<(u32, u32)>) {
    let task = app.project_command("AEPROJUPDATE", ""); drive(app, task);
    let form = app.palettes.electrical.project.state.form.as_mut().expect("real update form");
    assert_eq!(form.command, "AEPROJUPDATE");
    let mut set = |key: &str, value: String| {
        form.fields.iter_mut().find(|f| f.key == key).unwrap_or_else(|| panic!("missing UI field {key}")).value = value;
    };
    set("tags", u8::from(tags).to_string()); set("wires", u8::from(wires).to_string());
    set("xref", "0".into()); set("title", "0".into()); set("start", start.to_string());
    set("ladders", u8::from(ladder.is_some()).to_string());
    set("ladder_start", ladder.map_or(100, |l| l.0).to_string());
    set("ladder_increment", ladder.map_or(1, |l| l.1).to_string());
    let task = app.project_submit(); drive(app, task);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
}

fn fm_parent_tags(doc: &Document) -> BTreeMap<String, String> {
    let snapshot = drawing::read(doc);
    snapshot.schematic.components.iter().filter(|c| c.role == ocs_electrical::symbols::Role::Parent).map(|c| {
        let record = drawing::record_of(doc.get_entity(document::Handle::new(c.key)).unwrap()).unwrap();
        (record.guid().unwrap().to_string(), c.tag.clone())
    }).collect()
}

fn fm_expected_tags(doc: &Document, snapshot: &drawing::Snapshot, start: u32, reserved: &[String]) -> BTreeMap<String, String> {
    let settings = &snapshot.schematic.settings;
    let mut taken: std::collections::HashSet<_> = reserved.iter().map(|t| t.to_ascii_uppercase()).collect();
    let mut out = BTreeMap::new();
    for c in snapshot.schematic.components.iter().filter(|c| c.role == ocs_electrical::symbols::Role::Parent) {
        assert!(!snapshot.fixed_tags.get(&c.key).copied().unwrap_or(false), "these fixtures do not impose fixed-tag policy");
        // O motor começa as famílias sequenciais em 1. Representa a sobreposição de
        // início confirmada na interface reservando números menores SÓ DESTA família.
        // Os testes da alternativa sequencial (fallback) do modo R usam início 1, evitando substituir essa alternativa sem previsão no contrato.
        if settings.tag_mode == ocs_electrical::settings::TagMode::Sequential {
            for n in 1..start { taken.insert(settings.expand(&settings.tag_format, &c.family, &n.to_string()).to_ascii_uppercase()); }
        }
        let value = ocs_electrical::tags::allocate(settings, &c.family, snapshot.schematic.component_ref(c), &taken);
        taken.insert(value.to_ascii_uppercase());
        let record = drawing::record_of(doc.get_entity(document::Handle::new(c.key)).unwrap()).unwrap();
        assert!(out.insert(record.guid().unwrap().to_string(), value).is_none());
    }
    out
}

fn fm_assert_wire_numbers(app: &OpenCADStudio, expected: &drawing::Snapshot) -> Vec<String> {
    let networks = expected.schematic.networks();
    let numbers = expected.schematic.wire_numbers(&networks);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let actual = drawing::read(&saved_document(session, 0));
    let mut selected = vec![];
    for (index, net) in networks.iter().enumerate().filter(|(_, n)| !n.pins.is_empty() && expected.schematic.numbered(n)) {
        let want = numbers[index].as_ref().expect("eligible network has an engine number");
        let markers: Vec<_> = actual.wire_numbers.iter().filter(|m| net.wires.iter().any(|w| {
            let wire = &expected.schematic.wires[*w];
            ocs_electrical::geom::on_segment(m.at, wire.a, wire.b, 0.05)
        })).collect();
        assert!(!markers.is_empty(), "published CAD must contain the wire-number insert for network {index}");
        assert!(markers.iter().all(|m| &m.text == want), "network {index}: want {want}, got {:?}", markers.iter().map(|m| &m.text).collect::<Vec<_>>());
        selected.push(want.clone());
    }
    assert!(selected.len() >= 2, "fixture must exercise reference suffixes/increments on two real networks");
    selected
}

#[test]
fn f16_modes_ui_r_tags_use_resequenced_reference_suffix_and_effective_metadata() {
    let (_dir, mut app) = fixture(1);
    fm_add_parent(&mut app, "HCR1", p(120.0, 0.0), "OTHER-K");
    fm_settings(&mut app, &[("TAGMODE", "S"), ("TAGFMT", "%F%N")],
        &[("TAGMODE", "R"), ("TAGFMT", "%S-%D-%F%N"), ("TAG-RSUF", "A B")]);
    let (before, mut expected) = fm_effective_snapshot(&app);
    assert_eq!(expected.schematic.settings.tag_mode, ocs_electrical::settings::TagMode::LineRef);
    assert_eq!(expected.schematic.ladders.len(), 1);
    expected.schematic.ladders[0].first_ref = 500; expected.schematic.ladders[0].increment = 2;
    let tags = fm_expected_tags(&before, &expected, 900, &[]);
    assert_eq!(tags.len(), 2); assert!(tags.values().any(|t| t.ends_with("500"))); assert!(tags.values().any(|t| t.ends_with("500A")));
    assert!(tags.values().all(|t| t.starts_with("7A-Å-07-")));
    fm_submit_ui(&mut app, true, false, 900, Some((500, 2)));
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    assert_eq!(fm_parent_tags(&saved_document(session, 0)), tags, "start900 must not turn R into sequential mode");
}

#[test]
fn f16_modes_ui_s_tags_allocate_per_family_from_explicit_start() {
    let (_dir, mut app) = fixture(1);
    fm_add_parent(&mut app, "HPB11", p(120.0, -20.0), "OTHER-PB");
    fm_settings(&mut app, &[("TAGMODE", "S"), ("TAGFMT", "%F%N")], &[]);
    let (before, expected) = fm_effective_snapshot(&app);
    assert_eq!(expected.schematic.settings.tag_mode, ocs_electrical::settings::TagMode::Sequential);
    let families: std::collections::BTreeSet<_> = expected.schematic.components.iter().map(|c| c.family.clone()).collect();
    assert_eq!(families.len(), 2, "different family precondition");
    let reserved = expected.schematic.settings.expand(&expected.schematic.settings.tag_format,
        &expected.schematic.components[0].family, "7");
    // Reserva uma função real não posicionada pelo seu formulário público antes da atualização.
    let task = app.project_command("AEPLANFUNCTION", ""); drive(&mut app, task);
    let form = app.palettes.electrical.project.state.form.as_mut().unwrap();
    form.fields.iter_mut().find(|f| f.key == "tag").unwrap().value = reserved.clone();
    form.fields.iter_mut().find(|f| f.key == "symbol").unwrap().value = "HCR1".into();
    let task = app.project_submit(); drive(&mut app, task);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
    assert!(app.palettes.electrical.project.functions.iter().any(|f| f.properties.get("TAG1") == Some(&reserved)),
        "planned fixed reservation must exist before retag");
    let tags = fm_expected_tags(&before, &expected, 7, &[reserved.clone()]);
    assert_eq!(tags.len(), 2); assert!(!tags.values().any(|tag| tag == &reserved));
    assert!(tags.values().any(|tag| tag.ends_with('7'))); assert!(tags.values().any(|tag| tag.ends_with('8')));
    fm_submit_ui(&mut app, true, false, 7, None);
    assert_eq!(fm_parent_tags(&saved_document(app.palettes.electrical.project.session.as_ref().unwrap(), 0)), tags);
}

#[test]
fn f16_modes_ui_r_tag_off_ladder_uses_engine_fallback() {
    let (_dir, mut app) = fixture(1);
    fm_add_parent(&mut app, "HCR1", p(1000.0, 1000.0), "OFF-LADDER-K");
    fm_settings(&mut app, &[("TAGMODE", "R"), ("TAGFMT", "%F%N")], &[]);
    let (before, expected) = fm_effective_snapshot(&app);
    assert!(expected.schematic.components.iter().any(|c| expected.schematic.component_ref(c).is_none()));
    let tags = fm_expected_tags(&before, &expected, 1, &[]);
    assert!(tags.values().any(|t| t.ends_with("100"))); assert!(tags.values().any(|t| t.ends_with('1')));
    fm_submit_ui(&mut app, true, false, 1, None);
    assert_eq!(fm_parent_tags(&saved_document(app.palettes.electrical.project.session.as_ref().unwrap(), 0)), tags);
}

#[test]
fn f16_modes_ui_r_wires_honor_sheet_override_reference_and_suffixes() {
    let (_dir, mut app) = fixture(1);
    fm_settings(&mut app, &[("WIREMODE", "S"), ("WIREFMT", "%N")],
        &[("WIREMODE", "R"), ("WIREFMT", "%S-%N"), ("WIRE-RSUF", "A B")]);
    let (_, expected) = fm_effective_snapshot(&app);
    assert_eq!(expected.schematic.settings.wire_mode, ocs_electrical::settings::WireMode::LineRef);
    let nets = expected.schematic.networks(); let engine = expected.schematic.wire_numbers(&nets);
    assert!(engine.iter().flatten().any(|n| n == "7A-100")); assert!(engine.iter().flatten().any(|n| n == "7A-100A"));
    fm_submit_ui(&mut app, false, true, 900, None);
    fm_assert_wire_numbers(&app, &expected);
}

#[test]
fn f16_modes_ui_s_wires_use_start_override_and_effective_increment() {
    let (_dir, mut app) = fixture(1);
    fm_settings(&mut app, &[("WIREMODE", "R"), ("WIREFMT", "%N"), ("WINC", "1")],
        &[("WIREMODE", "S"), ("WINC", "3")]);
    let (_, mut expected) = fm_effective_snapshot(&app);
    assert_eq!(expected.schematic.settings.wire_mode, ocs_electrical::settings::WireMode::Sequential);
    assert_eq!(expected.schematic.settings.wire_increment, 3);
    expected.schematic.settings.wire_start = 7; // sobreposição pública confirmada na interface
    fm_submit_ui(&mut app, false, true, 7, None);
    let values = fm_assert_wire_numbers(&app, &expected);
    assert!(values.contains(&"7".into())); assert!(values.contains(&"10".into()));
}

#[test]
fn f16_modes_ui_r_wires_off_ladder_use_engine_fallback_without_mode_switch() {
    let (_dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let mut doc = saved_document(&session, 0);
    let handles: Vec<_> = doc.entities().filter(|e| drawing::record_of(e).is_some_and(|r| r.kind == "LADDER")).map(|e| e.common().handle).collect();
    assert!(!handles.is_empty()); for h in handles { doc.remove_entity(h); }
    run(session.repo.write(&session.manifest.sheets[0].path, &ocs_save::serialize_document(&doc, "dwg").unwrap(), None, false)).unwrap();
    fm_settings(&mut app, &[("WIREMODE", "R"), ("WIRE-START", "1"), ("WINC", "1")], &[]);
    let (_, expected) = fm_effective_snapshot(&app);
    assert!(expected.schematic.ladders.is_empty());
    assert!(expected.schematic.networks().iter().filter(|n| !n.pins.is_empty()).all(|n| expected.schematic.anchor(n).0.is_none()));
    fm_submit_ui(&mut app, false, true, 1, None);
    fm_assert_wire_numbers(&app, &expected);
}
