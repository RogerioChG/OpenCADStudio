use super::*;
use iced::advanced::widget::{tree, Tree};
use iced_test::simulator::Simulator;

fn model(busy: bool) -> Model {
    Model {
        name: Some("ACTIVE PROJECT CONTENT".into()),
        busy,
        available_projects: vec![
            ("opfs/a/main.ocep".into(), "Painel ação".into()),
            ("opfs/b/main.OCEP".into(), "Painel ação".into()),
            ("opfs/c/broken.ocep".into(), "broken.ocep".into()),
        ],
        ..Default::default()
    }
}
fn state() -> State {
    State {
        choose_project: true,
        form: Some(Form {
            command: "AEPROJECTPROPERTIES".into(),
            title: "HIDDEN FORM TITLE".into(),
            fields: vec![Field {
                key: "name".into(),
                label: "Name".into(),
                value: "Unconfirmed draft".into(),
                page: 0,
                options: Vec::new(),
            }],
            tabs: vec![],
            page: 0,
        }),
        ..Default::default()
    }
}

#[test]
fn picker_precedes_active_project_and_form_and_selects_homonym_by_path_with_epoch() {
    let state = state();
    let mut ui = Simulator::with_size(
        iced::Settings::default(),
        (600.0, 700.0),
        view(42, &state, model(false), 480.0, Chrome::default()),
    );
    ui.find("Open stored project").expect("picker title");
    ui.find("Painel ação").expect("human Unicode title");
    ui.find("opfs/a/main.ocep").expect("first homonym path");
    ui.find("opfs/b/main.OCEP").expect("second homonym path");
    assert!(ui.find("ACTIVE PROJECT CONTENT").is_err());
    assert!(ui.find("HIDDEN FORM TITLE").is_err());
    assert!(ui.find("Unconfirmed draft").is_err());
    ui.click("opfs/b/main.OCEP").expect("second homonym");
    let messages: Vec<_> = ui.into_messages().collect();
    assert!(messages.iter().any(|message| matches!(message,
        Message::ElectricalProject(ProjectMsg::Recent { epoch: 42, path }) if path == "opfs/b/main.OCEP"
    )), "{messages:?}");
}

#[test]
fn picker_filters_unicode_names_and_paths_without_changing_stored_rows() {
    let mut state = state();
    for (query, shown, hidden) in [
        (" AÇÃO ", "opfs/a/main.ocep", "opfs/c/broken.ocep"),
        ("OPFS/B/", "opfs/b/main.OCEP", "opfs/a/main.ocep"),
    ] {
        state.filter = query.into();
        let mut ui = Simulator::with_size(
            iced::Settings::default(),
            (600.0, 700.0),
            view(19, &state, model(false), 480.0, Chrome::default()),
        );
        ui.find(shown).expect("matching row");
        assert!(ui.find(hidden).is_err(), "nonmatching row absent");
    }
    assert_eq!(model(false).available_projects.len(), 3);
    assert_eq!(
        state.form.as_ref().unwrap().fields[0].value,
        "Unconfirmed draft"
    );
}

#[test]
fn picker_empty_and_no_match_states_and_cancel_are_distinct() {
    let mut state = State {
        choose_project: true,
        ..Default::default()
    };
    let mut ui = Simulator::with_size(
        iced::Settings::default(),
        (600.0, 700.0),
        view(7, &state, Model::default(), 480.0, Chrome::default()),
    );
    ui.find("No stored projects. Create a project or import a project package.")
        .expect("empty storage guidance");
    ui.click("Cancel").expect("cancel picker");
    assert!(ui.into_messages().any(|message| matches!(
        message,
        Message::ElectricalProject(ProjectMsg::Cancel { epoch: 7 })
    )));
    state.filter = "absent query".into();
    let mut ui = Simulator::with_size(
        iced::Settings::default(),
        (600.0, 700.0),
        view(7, &state, model(false), 480.0, Chrome::default()),
    );
    ui.find("No projects match the filter.")
        .expect("no match guidance");
}

#[test]
fn busy_picker_disables_rows_filter_cancel_and_header_actions() {
    let state = state();
    let mut ui = Simulator::with_size(
        iced::Settings::default(),
        (600.0, 700.0),
        view(88, &state, model(true), 480.0, Chrome::default()),
    );
    for target in [
        "opfs/a/main.ocep",
        "Cancel",
        "New",
        "Open",
        "Filter projects",
    ] {
        ui.click(target).expect("visible disabled control");
    }
    ui.typewrite("x");
    let messages: Vec<_> = ui.into_messages().collect();
    assert!(
        messages.is_empty(),
        "busy picker emitted actions: {messages:?}"
    );
}

type InputState =
    iced::widget::text_input::State<<iced::Renderer as iced::advanced::text::Renderer>::Paragraph>;
fn input(tree: &mut Tree) -> &mut InputState {
    fn find(tree: &mut Tree) -> Option<&mut InputState> {
        if tree.tag == tree::Tag::of::<InputState>() {
            return Some(tree.state.downcast_mut::<InputState>());
        }
        tree.children.iter_mut().find_map(find)
    }
    find(tree).expect("visible input")
}
fn reconcile(tree: &mut Tree, state: &State) {
    let mut element = view(31, state, model(false), 480.0, Chrome::default());
    tree.diff(element.as_widget_mut());
}

#[test]
fn picker_and_form_keep_redraw_focus_but_do_not_share_focus_or_cursor() {
    let mut state = state();
    state.choose_project = false;
    let element = view(31, &state, model(false), 480.0, Chrome::default());
    let mut tree = Tree::new(element.as_widget());
    drop(element);
    reconcile(&mut tree, &state);
    input(&mut tree).focus();
    input(&mut tree).select_range(1, 3);
    state.choose_project = true;
    state.filter = "Painel".into();
    reconcile(&mut tree, &state);
    assert!(!input(&mut tree).is_focused(), "form focus entered picker");
    assert_eq!(input(&mut tree).cursor(), InputState::new().cursor());
    input(&mut tree).focus();
    input(&mut tree).select_range(1, 3);
    let cursor = input(&mut tree).cursor();
    reconcile(&mut tree, &state);
    assert!(
        input(&mut tree).is_focused(),
        "same picker redraw lost focus"
    );
    assert_eq!(input(&mut tree).cursor(), cursor);
    state.choose_project = false;
    reconcile(&mut tree, &state);
    assert!(!input(&mut tree).is_focused(), "picker focus entered form");
    assert_eq!(input(&mut tree).cursor(), InputState::new().cursor());
    assert_eq!(
        state.form.as_ref().unwrap().fields[0].value,
        "Unconfirmed draft"
    );
    assert_eq!(state.filter, "Painel");
}

/// Os recentes mostram o nome do projeto, com o caminho do arquivo embaixo; o
/// nome do arquivo só aparece quando o manifesto não pôde ser lido.
#[test]
fn recent_projects_show_the_project_name_and_the_file_path() {
    let model = Model {
        recent: vec![
            ("/dados/copia/copia.ocep".into(), "Teste F1 cópia".into()),
            ("/dados/sumiu/sumiu.ocep".into(), String::new()),
        ],
        ..Default::default()
    };
    let state = State::default();
    let mut ui = Simulator::with_size(
        iced::Settings::default(),
        (600.0, 700.0),
        view(7, &state, model, 480.0, Chrome::default()),
    );
    ui.find("Teste F1 cópia").expect("project name from the manifest");
    ui.find("/dados/copia/copia.ocep").expect("file path as secondary text");
    assert!(ui.find("copia").is_err(), "the file stem is not the project name");
    ui.find("sumiu").expect("file stem only when the manifest is unknown");
    ui.click("Teste F1 cópia").expect("recent row");
    let messages: Vec<_> = ui.into_messages().collect();
    assert!(messages.iter().any(|message| matches!(message,
        Message::ElectricalProject(ProjectMsg::Recent { epoch: 7, path }) if path == "/dados/copia/copia.ocep"
    )), "{messages:?}");
}
