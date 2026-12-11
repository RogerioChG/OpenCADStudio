//! O início numérico pertence à numeração sequencial; referências seguem a escada.
use super::*;

fn submit_numbering(app: &mut OpenCADStudio, start: u32, ladder_start: u32) {
    let epoch = app.palettes.electrical.project.epoch;
    let task = app.on_electrical_project(ProjectMsg::Command {
        epoch,
        name: "AEPROJUPDATE".into(),
    });
    drive(app, task);
    for (key, value) in [
        ("start", start.to_string()),
        ("tags", "1".into()),
        ("wires", "1".into()),
        ("ladders", "1".into()),
        ("ladder_start", ladder_start.to_string()),
        ("xref", "1".into()),
        ("title", "0".into()),
    ] {
        let index = app
            .palettes
            .electrical
            .project
            .state
            .form
            .as_ref()
            .unwrap()
            .fields
            .iter()
            .position(|f| f.key == key)
            .unwrap();
        let epoch = app.palettes.electrical.project.epoch;
        let task = app.on_electrical_project(ProjectMsg::Field {
            epoch,
            index,
            value,
        });
        drive(app, task);
    }
    let epoch = app.palettes.electrical.project.epoch;
    let task = app.on_electrical_project(ProjectMsg::Submit { epoch });
    drive(app, task);
    assert!(
        app.palettes.electrical.project.error.is_none(),
        "{:?}",
        app.palettes.electrical.project.error
    );
}

#[test]
fn f1_panel_start_900_changes_sequential_tags_and_every_saved_sheet() {
    let (_dir, mut app) = fixture(4);
    {
        let session = app.palettes.electrical.project.session.as_mut().unwrap();
        let mut next = session.manifest.clone();
        next.defaults.insert("TAGMODE".into(), "S".into());
        next.defaults.insert("WIREMODE".into(), "S".into());
        run(session.save_manifest(next)).unwrap();
    }
    submit_numbering(&mut app, 100, 100);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let before: Vec<_> = session
        .manifest
        .sheets
        .iter()
        .map(|sheet| run(session.repo.read(&sheet.path)).unwrap())
        .collect();
    submit_numbering(&mut app, 900, 100);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    for (n, sheet) in session.manifest.sheets.iter().enumerate() {
        assert_ne!(
            run(session.repo.read(&sheet.path)).unwrap(),
            before[n],
            "a folha {} deve mudar no disco",
            sheet.number
        );
        let snapshot = drawing::read(&saved_document(session, n));
        assert_eq!(snapshot.schematic.components[0].tag, "K900");
        assert!(!snapshot.wire_numbers.is_empty());
        assert!(snapshot
            .wire_numbers
            .iter()
            .all(|marker| marker.text.parse::<u32>().is_ok_and(|n| n >= 900)));
    }
}

#[test]
fn f1_panel_start_preserves_reference_mode_instead_of_overriding_ladder_reference() {
    let (_dir, mut app) = fixture(4);
    submit_numbering(&mut app, 1, 100);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let tags: Vec<_> = (0..4)
        .map(|n| {
            drawing::read(&saved_document(session, n))
                .schematic
                .components[0]
                .tag
                .clone()
        })
        .collect();
    submit_numbering(&mut app, 900, 100);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    for (n, tag) in tags.iter().enumerate() {
        let snapshot = drawing::read(&saved_document(session, n));
        assert_eq!(&snapshot.schematic.components[0].tag, tag);
        assert_eq!(
            snapshot.schematic.settings.tag_mode,
            ocs_electrical::settings::TagMode::LineRef
        );
    }
}

#[test]
fn f1_panel_reference_start_900_changes_reference_tags_and_saved_sheets() {
    let (_dir, mut app) = fixture(4);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let before: Vec<_> = session
        .manifest
        .sheets
        .iter()
        .map(|sheet| run(session.repo.read(&sheet.path)).unwrap())
        .collect();
    submit_numbering(&mut app, 900, 900);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    for (n, sheet) in session.manifest.sheets.iter().enumerate() {
        assert_ne!(run(session.repo.read(&sheet.path)).unwrap(), before[n]);
        let snapshot = drawing::read(&saved_document(session, n));
        assert_eq!(snapshot.schematic.components[0].tag, "K900");
        assert_eq!(snapshot.schematic.ladders[0].first_ref, 900 + n as u32 * 4);
        assert_eq!(
            snapshot.schematic.settings.tag_mode,
            ocs_electrical::settings::TagMode::LineRef
        );
    }
}
