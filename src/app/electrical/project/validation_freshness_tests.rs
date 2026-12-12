//! Regressão das operações reais do painel após publicar alterações próprias.
use super::*;

fn command(app: &mut OpenCADStudio, name: &str) {
    let epoch = app.palettes.electrical.project.epoch;
    let task = app.on_electrical_project(ProjectMsg::Command {
        epoch,
        name: name.into(),
    });
    drive(app, task);
    assert!(
        app.palettes.electrical.project.error.is_none(),
        "{name}: {:?}",
        app.palettes.electrical.project.error
    );
}

fn poll(app: &mut OpenCADStudio) {
    for _ in 0..2 {
        app.palettes.electrical.project.source_poll =
            Some(iced::time::Instant::now() - std::time::Duration::from_secs(6));
        let task = app.project_observe();
        drive(app, task);
        assert!(
            app.palettes.electrical.project.error.is_none(),
            "{:?}",
            app.palettes.electrical.project.error
        );
    }
}

#[test]
fn f1_panel_own_updates_do_not_become_external_source_changes() {
    let (_dir, mut app) = fixture(4);
    let sheets = app
        .palettes
        .electrical
        .project
        .session
        .as_ref()
        .unwrap()
        .manifest
        .sheets
        .clone();
    for sheet in sheets {
        let epoch = app.palettes.electrical.project.epoch;
        let task = app.on_electrical_project(ProjectMsg::Open {
            epoch,
            id: sheet.id.to_string(),
        });
        drive(&mut app, task);
    }
    command(&mut app, "AESAVEPROJECT");
    poll(&mut app);
    for _ in 0..3 {
        let task = app.project_references(false).unwrap();
        drive(&mut app, task);
        assert!(
            app.palettes.electrical.project.error.is_none(),
            "{:?}",
            app.palettes.electrical.project.error
        );
        poll(&mut app);
        command(&mut app, "AEREBUILDINDEX");
        poll(&mut app);
    }
    command(&mut app, "AESAVEPROJECT");
    poll(&mut app);
    command(&mut app, "AEPLANFUNCTION");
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
        .position(|field| field.key == "tag")
        .unwrap();
    let epoch = app.palettes.electrical.project.epoch;
    let task = app.on_electrical_project(ProjectMsg::Field {
        epoch,
        index,
        value: "K-RESERVA".into(),
    });
    drive(&mut app, task);
    let epoch = app.palettes.electrical.project.epoch;
    let task = app.on_electrical_project(ProjectMsg::Submit { epoch });
    drive(&mut app, task);
    poll(&mut app);
    let id = app.palettes.electrical.project.functions[0]
        .guid
        .to_string();
    let epoch = app.palettes.electrical.project.epoch;
    let task = app.on_electrical_project(ProjectMsg::Planned { epoch, id });
    drive(&mut app, task);
    command(&mut app, "AEREBUILDINDEX");
    command(&mut app, "AEPLACEFUNCTION");
    let epoch = app.palettes.electrical.project.epoch;
    let task = app.on_electrical_project(ProjectMsg::Submit { epoch });
    drive(&mut app, task);
    poll(&mut app);
    assert!(matches!(
        app.palettes.electrical.project.functions[0].placement,
        db::Placement::Placed { .. }
    ));
}
