//! A importação como projeto novo não assume a identidade do backup de origem.
use super::*;

#[test]
fn f1_package_import_uses_a_new_project_identity_and_destination_name() {
    let (_dir, mut app) = fixture(2);
    let task = app.project_command("AEPLANFUNCTION", "");
    drive(&mut app, task);
    for field in &mut app
        .palettes
        .electrical
        .project
        .state
        .form
        .as_mut()
        .unwrap()
        .fields
    {
        if field.key == "tag" {
            field.value = "K-RESERVA".into();
        }
    }
    let task = app.project_submit();
    drive(&mut app, task);
    let source = app.palettes.electrical.project.session.as_ref().unwrap();
    let original_manifest = run(source.repo.read(source.repo.filename().unwrap())).unwrap();
    let (bytes, _) = run(copy::capture(source, "")).unwrap();
    let destination = tempfile::tempdir().unwrap();
    let repo = Repository::new(
        destination
            .path()
            .join("Painel restaurado.ocep")
            .to_string_lossy()
            .into_owned(),
    )
    .unwrap();
    let restored = run(copy::restore_as_new(repo, &bytes)).unwrap();
    assert_ne!(restored.manifest.id, source.manifest.id);
    assert_ne!(restored.manifest.logical, source.manifest.logical);
    assert_ne!(restored.manifest.index, source.manifest.index);
    assert_eq!(restored.manifest.name, "Painel restaurado");
    assert_eq!(
        run(restored
            .repo
            .logical(&restored.manifest, json!({"op":"project_id"})))
        .unwrap(),
        json!(restored.manifest.id)
    );
    assert_eq!(restored.manifest.sheets, source.manifest.sheets);
    assert_eq!(
        run(restored
            .repo
            .logical(&restored.manifest, json!({"op":"functions"})))
        .unwrap(),
        run(source
            .repo
            .logical(&source.manifest, json!({"op":"functions"})))
        .unwrap()
    );
    assert_eq!(restored.tasks, source.tasks);
    for sheet in &source.manifest.sheets {
        assert_eq!(
            run(restored.repo.read(&sheet.path)).unwrap(),
            run(source.repo.read(&sheet.path)).unwrap()
        );
    }
    assert_eq!(
        run(source.repo.read(source.repo.filename().unwrap())).unwrap(),
        original_manifest
    );
}
