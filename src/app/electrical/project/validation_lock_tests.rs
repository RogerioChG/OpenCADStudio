//! Limpeza de travas nos encerramentos solicitados pelo usuário.
use super::*;

fn check_lock_cleanup(action: &str) {
    let (_dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let path = session.repo.manifest.clone();
    let name = session.manifest.name.clone();
    let sheet_path = drawings::source(session, &session.manifest.sheets[0]);
    let project_lock = std::path::PathBuf::from(format!("{path}.lock"));
    let result = app.automation_op(&json!({"op":"open","path":sheet_path}).to_string());
    assert_eq!(result["ok"], true, "{result}");
    let drawing_lock = app.tabs[app.active_tab]
        .edit_lease
        .as_ref()
        .unwrap()
        .lock_path()
        .to_owned();
    assert!(project_lock.exists());
    assert!(drawing_lock.exists());
    let task = match action {
        "close" => app.project_command("AECLOSEPROJECT", ""),
        "archive" => {
            let task = app.project_command("AEDELETEPROJECT", "");
            drive(&mut app, task);
            app.palettes
                .electrical
                .project
                .state
                .form
                .as_mut()
                .unwrap()
                .fields[0]
                .value = name;
            app.project_submit()
        }
        _ => app.exit_app(),
    };
    if action == "exit" {
        drop(task);
    } else {
        drive(&mut app, task);
    }
    assert!(
        app.palettes.electrical.project.error.is_none(),
        "{action}: {:?}",
        app.palettes.electrical.project.error
    );
    assert!(
        !project_lock.exists(),
        "{action}: a trava do projeto deve desaparecer"
    );
    if action == "exit" {
        assert!(
            !drawing_lock.exists(),
            "a saída normal também libera o desenho"
        );
    } else {
        // Fechar o projeto não fecha a folha que continua no editor.
        assert!(drawing_lock.exists());
    }
    drop(app);
    assert!(!drawing_lock.exists());
}

#[test]
fn f1_panel_close_removes_project_lock() {
    check_lock_cleanup("close");
}

#[test]
fn f1_panel_archive_removes_project_lock() {
    check_lock_cleanup("archive");
}

#[test]
fn f1_normal_exit_removes_project_and_drawing_locks() {
    check_lock_cleanup("exit");
}

#[test]
fn f0_drawing_lock_already_disappears_when_its_editor_is_dropped() {
    let (_dir, mut app) = fixture(1);
    let session = app.palettes.electrical.project.session.as_ref().unwrap();
    let path = drawings::source(session, &session.manifest.sheets[0]);
    let opened = app.automation_op(&json!({"op":"open","path":path}).to_string());
    assert_eq!(opened["ok"], true, "{opened}");
    let lock = app.tabs[app.active_tab]
        .edit_lease
        .as_ref()
        .unwrap()
        .lock_path()
        .to_owned();
    assert!(lock.exists());
    drop(app);
    assert!(!lock.exists());
}

#[test]
fn f1_exit_releases_the_session_retained_by_an_undelivered_completion() {
    let (_dir, mut app) = fixture(0);
    let path = format!("{}.lock", app.palettes.electrical.project.session.as_ref().unwrap().repo.manifest);
    let task = app.project_rebuild();
    let completion = OpenCADStudio::first_task_message(task);
    assert!(std::path::Path::new(&path).exists());
    drop(app.exit_app());
    assert!(!std::path::Path::new(&path).exists());
    drop(completion);
}
