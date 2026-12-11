// Preparado por revisão independente. NÃO COMPILADO NEM EXECUTADO.
// Incluído em project::tests; os testes ECE originais continuam idênticos byte a byte acima do include!.

fn ir_snapshot() -> drawing::Snapshot {
    let (_dir, app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    drawing::read(&saved_document(session, 0))
}

fn ir_network_at(snapshot: &drawing::Snapshot, at: ocs_electrical::geom::P2) -> usize {
    let networks = snapshot.schematic.networks();
    let matching: Vec<_> = networks.iter().enumerate().filter(|(_, net)| {
        !net.pins.is_empty() && snapshot.schematic.numbered(net) && net.wires.iter().any(|w| {
            let wire = &snapshot.schematic.wires[*w];
            ocs_electrical::geom::on_segment(at, wire.a, wire.b, 0.05)
        })
    }).map(|(i, _)| i).collect();
    assert_eq!(matching.len(), 1, "fixture must identify exactly one eligible real network");
    matching[0]
}

fn ir_arrow(key: u64, kind: ocs_electrical::signals::SignalKind, code: &str) -> ocs_electrical::signals::Arrow {
    ocs_electrical::signals::Arrow { key, kind, code: code.into(), at: p(20.0, 0.0),
        desc: String::new(), xref: String::new(), wireno: String::new() }
}

#[test]
fn f16_independent_unpinned_fixed_number_is_reserved_before_real_host_publish() {
    let (_dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap().clone();
    let sheet = &session.manifest.sheets[0];
    let mut doc = saved_document(&session, 0);
    let at = p(1000.0, 1000.0);
    let mut wire = document::entities::Line::new();
    wire.start = document::types::Vector3::new(990.0, 1000.0, 0.0);
    wire.end = document::types::Vector3::new(1010.0, 1000.0, 0.0);
    let mut line = EntityType::Line(wire);
    line.common_mut().layer = "WIRES".into();
    drawing::set_record(&mut line, &ocs_electrical::record::Record::new("WIRE", &project::guid().unwrap().to_string()));
    doc.add_entity(line).unwrap();
    let values = std::collections::HashMap::from([("WIRENO".into(), "1".into())]);
    let mut marker = EntityType::Insert(drawing::make_insert(&doc, drawing::WIRENO_H, at, 1.0, "WIREFIXED", &values));
    drawing::set_record(&mut marker, &ocs_electrical::record::Record::new("WIRENO", &project::guid().unwrap().to_string()));
    doc.add_entity(marker).unwrap();
    run(session.repo.write(&sheet.path, &ocs_save::serialize_document(&doc, "dwg").unwrap(), None, false)).unwrap();
    let before = drawing::read(&saved_document(&session, 0));
    assert!(before.wire_numbers.iter().any(|m| m.fixed && m.at == at && m.text == "1"));
    assert!(before.schematic.networks().iter().any(|net| net.pins.is_empty()
        && before.schematic.numbered(net) && net.wires.iter().any(|w| before.schematic.wires[*w].fixed.as_deref() == Some("1"))),
        "this is a real numbered wire network, not an empty ladder rung or dangling marker");
    assert!(!before.schematic.networks()[ir_network_at(&before, p(20.0, 0.0))].pins.is_empty());
    let task = app.project_update_drawings(false, true, false, false, 1); drive(&mut app, task);
    assert!(app.palettes.electrical.project.error.is_none(), "{:?}", app.palettes.electrical.project.error);
    let after = drawing::read(&saved_document(app.palettes.electrical.project.session.as_ref().unwrap(), 0));
    assert!(after.wire_numbers.iter().any(|m| m.fixed && m.at == at && m.text == "1"));
    assert!(after.wire_numbers.iter().all(|m| m.fixed || m.text != "1"),
        "unrelated eligible network must not reuse an authored fixed number on an unpinned wire");
}

#[test]
fn f16_independent_destinations_without_source_do_not_become_same_potential() {
    use ocs_electrical::signals::SignalKind::Destination;
    let snapshots = [ir_snapshot(), ir_snapshot()];
    let arrows = [(0, ir_arrow(1, Destination, "S")), (1, ir_arrow(2, Destination, "S"))];
    assert!(ocs_electrical::signals::links(&arrows.iter().map(|(_, a)| a.clone()).collect::<Vec<_>>()).is_empty(),
        "engine contract: no source means no electrical link");
    let indices = [ir_network_at(&snapshots[0], p(20.0, 0.0)), ir_network_at(&snapshots[1], p(20.0, 0.0))];
    if let Ok(plan) = super::renumber::wires(&snapshots, &arrows, 1) {
        assert_ne!(plan.networks[&(0, indices[0])], plan.networks[&(1, indices[1])],
            "unresolved destinations may be refused or remain distinct; they cannot silently join unrelated networks");
    }
}

#[test]
fn f16_independent_signal_key_normalization_matches_engine_across_sheets() {
    use ocs_electrical::signals::SignalKind::{Source, Destination};
    let snapshots = [ir_snapshot(), ir_snapshot()];
    let arrows = [(0, ir_arrow(1, Source, " S ")), (1, ir_arrow(2, Destination, "s"))];
    let raw: Vec<_> = arrows.iter().map(|(_, a)| a.clone()).collect();
    assert!(ocs_electrical::signals::source_of(&raw, &raw[1]).is_some(), "engine trims/case-folds this signal pair");
    let indices = [ir_network_at(&snapshots[0], p(20.0, 0.0)), ir_network_at(&snapshots[1], p(20.0, 0.0))];
    let plan = super::renumber::wires(&snapshots, &arrows, 1).expect("valid normalized signal pair");
    assert_eq!(plan.networks[&(0, indices[0])], plan.networks[&(1, indices[1])],
        "project numbering must use the same signal identity as actual engine connectivity");
}

#[test]
fn f16_independent_valid_signal_chain_joins_transitively_control() {
    use ocs_electrical::signals::SignalKind::{Source, Destination};
    let snapshots = [ir_snapshot(), ir_snapshot(), ir_snapshot()];
    let arrows = [(0, ir_arrow(1, Source, "A")), (1, ir_arrow(2, Destination, "A")),
        (1, ir_arrow(3, Source, "B")), (2, ir_arrow(4, Destination, "B"))];
    let plan = super::renumber::wires(&snapshots, &arrows, 1).unwrap();
    let values: Vec<_> = snapshots.iter().enumerate().map(|(i, s)| plan.networks[&(i, ir_network_at(s, p(20.0, 0.0)))].clone()).collect();
    assert_eq!(values[0], values[1]); assert_eq!(values[1], values[2]);
}

#[test]
fn f16_independent_connected_conflicting_fixed_numbers_refuse_control() {
    use ocs_electrical::signals::SignalKind::{Source, Destination};
    let mut snapshots = [ir_snapshot(), ir_snapshot()];
    for (i, text) in ["1", "2"].into_iter().enumerate() {
        ir_network_at(&snapshots[i], p(20.0, 0.0));
        snapshots[i].wire_numbers.push(drawing::WireNumberRef { handle: document::Handle::new(999), at: p(20.0, 0.0), text: text.into(), fixed: true });
    }
    let arrows = [(0, ir_arrow(1, Source, "A")), (1, ir_arrow(2, Destination, "A"))];
    assert!(super::renumber::wires(&snapshots, &arrows, 1).is_err());
}
