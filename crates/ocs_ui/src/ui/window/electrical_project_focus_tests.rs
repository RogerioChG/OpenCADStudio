use super::*;
use iced::advanced::widget::{tree, Tree};

type InputState =
    iced::widget::text_input::State<<iced::Renderer as iced::advanced::text::Renderer>::Paragraph>;

fn input(tree: &mut Tree) -> &mut InputState {
    fn find(tree: &mut Tree) -> Option<&mut InputState> {
        if tree.tag == tree::Tag::of::<InputState>() {
            return Some(tree.state.downcast_mut::<InputState>());
        }
        tree.children.iter_mut().find_map(find)
    }
    find(tree).expect("visible form input")
}

fn fixture() -> State {
    State {
        form: Some(Form {
            command: "AEPROJECTPROPERTIES".into(),
            title: "Properties".into(),
            tabs: vec!["First page".into(), "Second page".into()],
            fields: vec![
                Field {
                    key: "first".into(),
                    label: "First".into(),
                    value: "edited A".into(),
                    page: 0,
                    options: Vec::new(),
                },
                Field {
                    key: "second".into(),
                    label: "Second".into(),
                    value: "edited B".into(),
                    page: 1,
                    options: Vec::new(),
                },
            ],
            page: 0,
        }),
        ..Default::default()
    }
}

fn reconcile(tree: &mut Tree, state: &State) {
    let mut view = view(17, state, Model::default(), 420.0, Chrome::default());
    tree.diff(view.as_widget_mut());
}

#[test]
fn project_form_keeps_redraw_focus_but_does_not_transfer_focus_or_cursor_between_pages() {
    let mut state = fixture();
    let view = view(17, &state, Model::default(), 420.0, Chrome::default());
    let mut tree = Tree::new(view.as_widget());
    drop(view);
    reconcile(&mut tree, &state);
    let mut crossed = Vec::new();
    for (page, next) in [(0, 1), (1, 0)] {
        input(&mut tree).focus();
        input(&mut tree).select_range(1, 3);
        let cursor = input(&mut tree).cursor();
        reconcile(&mut tree, &state);
        assert!(input(&mut tree).is_focused(), "redraw page {page}");
        assert_eq!(
            input(&mut tree).cursor(),
            cursor,
            "redraw retains selection"
        );
        state.form.as_mut().unwrap().page = next;
        reconcile(&mut tree, &state);
        if input(&mut tree).is_focused() || input(&mut tree).cursor() != InputState::new().cursor()
        {
            crossed.push((page, next));
        }
    }
    let fields = &state.form.as_ref().unwrap().fields;
    assert_eq!(fields[0].value, "edited A");
    assert_eq!(fields[1].value, "edited B");
    assert!(
        crossed.is_empty(),
        "form focus/cursor crossed pages: {crossed:?}"
    );
}

#[test]
fn project_form_constructs_and_lays_out_both_pages_with_the_simulator() {
    use iced_test::simulator::Simulator;
    let mut state = fixture();
    for (page, value, hidden) in [(0, "edited A", "edited B"), (1, "edited B", "edited A")] {
        state.form.as_mut().unwrap().page = page;
        let mut ui = Simulator::with_size(
            iced::Settings::default(),
            (500.0, 600.0),
            view(17, &state, Model::default(), 420.0, Chrome::default()),
        );
        ui.find(value).expect("active page field is laid out");
        assert!(
            ui.find(hidden).is_err(),
            "hidden page is absent from layout"
        );
        ui.click(value).expect("focus active input");
        ui.typewrite("x");
        let messages: Vec<_> = ui.into_messages().collect();
        assert!(messages.iter().any(|message| matches!(message,
            Message::ElectricalProject(ProjectMsg::Field { epoch: 17, index, .. }) if *index == page
        )), "{messages:?}");
    }
}
