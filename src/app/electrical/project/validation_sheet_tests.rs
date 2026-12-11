//! Criação de pastas pelo mesmo formulário usado no gerenciador.
use super::*;

#[test]
fn f1_new_sheet_panel_creates_an_unknown_folder_and_reuses_it() {
    let (_dir, mut app) = fixture(0);
    for number in ["1", "2"] {
        let epoch = app.palettes.electrical.project.epoch;
        let task = app.on_electrical_project(ProjectMsg::Command {
            epoch,
            name: "AENEWSHEET".into(),
        });
        drive(&mut app, task);
        for (key, value) in [("number", number), ("folder", "Comando/Subpainel")] {
            let form = app.palettes.electrical.project.state.form.as_ref().unwrap();
            let index = form
                .fields
                .iter()
                .position(|field| field.key == key)
                .unwrap();
            let epoch = app.palettes.electrical.project.epoch;
            let task = app.on_electrical_project(ProjectMsg::Field {
                epoch,
                index,
                value: value.into(),
            });
            drive(&mut app, task);
        }
        let epoch = app.palettes.electrical.project.epoch;
        let task = app.on_electrical_project(ProjectMsg::Submit { epoch });
        drive(&mut app, task);
        assert!(
            app.palettes.electrical.project.error.is_none(),
            "{:?}",
            app.palettes.electrical.project.error
        );
    }
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    assert_eq!(session.manifest.folders, ["Comando/Subpainel"]);
    assert_eq!(session.manifest.sheets.len(), 2);
    for sheet in &session.manifest.sheets {
        assert_eq!(sheet.folder, "Comando/Subpainel");
        assert!(session.repo.root().join(&sheet.path).is_file());
    }
    let saved = Manifest::parse(&run(session.repo.read(session.repo.filename().unwrap())).unwrap())
        .unwrap();
    assert_eq!(saved, session.manifest);
}
