use super::*;
use crate::mechanical::{self as mechanical, PartInput};
use crate::Session;
use document::entities::{Leader, Line};

fn drawing() -> (Session, String) {
    let mut session = Session::new();
    mechanical::apply_metric_profile(&mut session).unwrap();
    let handle = session
        .document
        .add_entity(EntityType::Line(Line::new()))
        .unwrap();
    let occurrence = mechanical::reference_part(
        &mut session,
        &[handle],
        PartInput {
            code: "A".into(),
            ..Default::default()
        },
    )
    .unwrap();
    (session, occurrence)
}

fn components(doc: &Document, text: Handle) -> (Handle, Handle) {
    (
        component(doc, text, 340).unwrap(),
        component(doc, text, 341).unwrap(),
    )
}

fn frame(session: &Session, text: Handle) -> (&Text, &Circle, &Leader) {
    let (circle, leader) = components(&session.document, text);
    let Some(EntityType::Text(text)) = session.document.get_entity(text) else {
        panic!()
    };
    let Some(EntityType::Circle(circle)) = session.document.get_entity(circle) else {
        panic!()
    };
    let Some(EntityType::Leader(leader)) = session.document.get_entity(leader) else {
        panic!()
    };
    (text, circle, leader)
}

fn assert_framed(session: &Session, handle: Handle, label: &str) {
    let (text, circle, _) = frame(session, handle);
    assert_eq!(text.value, label);
    assert_eq!(text.horizontal_alignment, HA::Center);
    assert_eq!(text.vertical_alignment, VA::Middle);
    assert_eq!(text.alignment_point, Some(text.insertion_point));
    let (min, max) = balloon_text_bounds(&session.document, text).unwrap();
    let margin = text.height * BALLOON_TEXT_MARGIN_FACTOR;
    println!("BALLOON label={label} style={} height={} width_factor={} rotation={} bounds={min:?}..{max:?} radius={} margin={margin} center={:?} anchor={:?}",
        text.style, text.height, text.width_factor, text.rotation, circle.radius, circle.center, text.insertion_point);
    for x in [min[0], max[0]] {
        for y in [min[1], max[1]] {
            assert!(
                (x - circle.center.x).hypot(y - circle.center.y) + margin <= circle.radius + 1e-6,
                "label {label} outside circle: bounds={min:?}..{max:?}, radius={}",
                circle.radius
            );
        }
    }
    // Geometria independente do modelo de exibição, não o Text::bounding_box nativo,
    // que ignora a justificação. Isto também confere o auxiliar contra todos os
    // vértices de traço/preenchimento, e não só os seus quatro cantos limite.
    use ocs_model::display::render_entity::RenderObject;
    use ocs_model::entities::traits::RenderConvertible;
    let rendered = text.to_render(&session.document).unwrap();
    let RenderObject::Text(runs) = rendered.object else {
        panic!()
    };
    let mut count = 0;
    for run in runs {
        for point in run.strokes.iter().flatten().chain(run.fill_tris.iter()) {
            let x = run.origin[0] + f64::from(point[0]);
            let y = run.origin[1] + f64::from(point[1]);
            assert!(
                (x - circle.center.x).hypot(y - circle.center.y) + margin <= circle.radius + 1e-6
            );
            count += 1;
        }
    }
    assert!(count > 0);
    assert_eq!(mechanical::bom(session).unwrap()[0].quantity, 1);
    assert!(mechanical::audit(session).unwrap().is_empty());
}

#[test]
fn new_and_existing_balloons_fit_one_two_five_and_max_u32_digits() {
    let (mut session, occurrence) = drawing();
    let mut handles = vec![];
    let mut circles = vec![];
    for number in [1, 12, 12345, u32::MAX] {
        mechanical::set_item_number(&mut session, &occurrence, Some(number)).unwrap();
        let handle =
            mechanical::create_balloon(&mut session, &occurrence, [0.; 3], [62., 30., 0.]).unwrap();
        circles.push(components(&session.document, handle));
        handles.push(handle);
        for (index, handle) in handles.iter().enumerate() {
            assert_framed(&session, *handle, &number.to_string());
            assert_eq!(components(&session.document, *handle), circles[index]);
            let (text, circle, _) = frame(&session, *handle);
            assert_eq!(text.insertion_point, circle.center);
        }
    }
}

#[test]
fn changed_font_style_width_height_rotation_and_mirror_are_measured_from_model() {
    let (mut session, occurrence) = drawing();
    let handle =
        mechanical::create_balloon(&mut session, &occurrence, [0.; 3], [20., 30., 0.]).unwrap();
    let mut style = document::tables::TextStyle::new("BALLOON_CUSTOM");
    style.handle = session.document.allocate_handle();
    style.font_file = "romand".into();
    style.width_factor = 1.8;
    session.document.text_styles.add(style).unwrap();
    let Some(EntityType::Text(text)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    text.style = "BALLOON_CUSTOM".into();
    text.height = 4.;
    text.width_factor = 0.;
    text.rotation = 0.35;
    text.oblique_angle = 0.18;
    text.generation_flags = 2;
    text.common.color = document::Color::from_index(3);
    let input = text.clone();
    mechanical::set_item_number(&mut session, &occurrence, Some(u32::MAX)).unwrap();
    assert_framed(&session, handle, &u32::MAX.to_string());
    let (text, _, _) = frame(&session, handle);
    assert_eq!(text.style, input.style);
    assert_eq!(text.height, input.height);
    assert_eq!(text.width_factor, input.width_factor);
    assert_eq!(text.rotation, input.rotation);
    assert_eq!(text.oblique_angle, input.oblique_angle);
    assert_eq!(text.generation_flags, input.generation_flags);
    assert_eq!(text.common.color, input.common.color);
}

#[test]
fn larger_or_smaller_sufficient_custom_radius_never_shrinks_or_resets_to_profile() {
    let (mut session, occurrence) = drawing();
    let handle =
        mechanical::create_balloon(&mut session, &occurrence, [0.; 3], [20., 30., 0.]).unwrap();
    let (circle_handle, _) = components(&session.document, handle);
    let Some(EntityType::Circle(circle)) = session.document.get_entity_mut(circle_handle) else {
        panic!()
    };
    circle.radius = 25.;
    circle.common.color = document::Color::from_index(5);
    let custom = circle.clone();
    mechanical::set_item_number(&mut session, &occurrence, Some(12345)).unwrap();
    mechanical::set_item_number(&mut session, &occurrence, Some(1)).unwrap();
    assert_framed(&session, handle, "1");
    assert_eq!(frame(&session, handle).1, &custom);
    // Um quadro do usuário justo mas suficiente, abaixo do padrão de criação, continua assim.
    let (text, circle, _) = frame(&session, handle);
    let (min, max) = balloon_text_bounds(&session.document, text).unwrap();
    let radius = [min[0], max[0]]
        .into_iter()
        .flat_map(|x| {
            [min[1], max[1]].map(move |y| (x - circle.center.x).hypot(y - circle.center.y))
        })
        .fold(0.0_f64, f64::max)
        + text.height * BALLOON_TEXT_MARGIN_FACTOR
        + 0.01;
    assert!(radius < text.height * 1.5);
    let Some(EntityType::Circle(circle)) = session.document.get_entity_mut(circle_handle) else {
        panic!()
    };
    circle.radius = radius;
    mechanical::update(&mut session).unwrap();
    assert_eq!(frame(&session, handle).1.radius, radius);
    assert_framed(&session, handle, "1");
}

#[test]
fn explicit_label_offset_circle_position_and_custom_leader_route_are_preserved() {
    let (mut session, occurrence) = drawing();
    let handle =
        mechanical::create_balloon(&mut session, &occurrence, [0.; 3], [20., 30., 0.]).unwrap();
    let (circle_handle, leader_handle) = components(&session.document, handle);
    let Some(EntityType::Circle(circle)) = session.document.get_entity_mut(circle_handle) else {
        panic!()
    };
    circle.center = Vector3::new(100., 200., 0.);
    circle.radius = 40.;
    let Some(EntityType::Text(text)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    text.insertion_point = Vector3::new(101., 202., 0.);
    text.alignment_point = Some(text.insertion_point);
    let Some(EntityType::Leader(leader)) = session.document.get_entity_mut(leader_handle) else {
        panic!()
    };
    leader.vertices = vec![
        Vector3::new(80., 180., 0.),
        Vector3::new(90., 190., 0.),
        Vector3::new(97., 198., 0.),
    ];
    let route = leader.clone();
    mechanical::set_item_number(&mut session, &occurrence, Some(12345)).unwrap();
    assert_framed(&session, handle, "12345");
    let (text, circle, leader) = frame(&session, handle);
    assert_eq!(text.insertion_point, Vector3::new(101., 202., 0.));
    assert_eq!(circle.center, Vector3::new(100., 200., 0.));
    assert_eq!(circle.radius, 40.);
    assert_eq!(leader, &route);
}

#[test]
fn legacy_left_baseline_is_repaired_and_default_leader_tracks_only_the_circle_border() {
    let (mut session, occurrence) = drawing();
    let handle =
        mechanical::create_balloon(&mut session, &occurrence, [0.; 3], [20., 30., 0.]).unwrap();
    let (_, leader_handle) = components(&session.document, handle);
    let Some(EntityType::Text(text)) = session.document.get_entity_mut(handle) else {
        panic!()
    };
    text.horizontal_alignment = HA::Left;
    text.vertical_alignment = VA::Baseline;
    text.alignment_point = None;
    let Some(EntityType::Leader(leader)) = session.document.get_entity_mut(leader_handle) else {
        panic!()
    };
    leader.vertices[1] = Vector3::new(20., 30., 0.);
    let anchor = leader.vertices[0];
    mechanical::set_item_number(&mut session, &occurrence, Some(u32::MAX)).unwrap();
    assert_framed(&session, handle, &u32::MAX.to_string());
    let (_, circle, leader) = frame(&session, handle);
    assert_eq!(leader.vertices[0], anchor);
    assert!(
        ((leader.vertices[1].x - circle.center.x).hypot(leader.vertices[1].y - circle.center.y)
            - circle.radius)
            .abs()
            < 1e-9
    );
    let before = session.document.clone();
    mechanical::update(&mut session).unwrap();
    assert!(
        session.document == before,
        "repeated update must be a semantic no-op"
    );
}

#[test]
fn late_invalid_component_or_text_geometry_leaves_live_document_and_recorder_intact() {
    for invalid_text in [false, true] {
        let (mut session, occurrence) = drawing();
        mechanical::create_balloon(&mut session, &occurrence, [0.; 3], [20., 30., 0.]).unwrap();
        let second =
            mechanical::create_balloon(&mut session, &occurrence, [0.; 3], [40., 30., 0.]).unwrap();
        if invalid_text {
            let Some(EntityType::Text(text)) = session.document.get_entity_mut(second) else {
                panic!()
            };
            text.height = 0.;
        } else {
            let (circle, _) = components(&session.document, second);
            session.document.remove_entity(circle);
        }
        let before = session.document.clone();
        let structure = session.document.snapshot_structure();
        let recorder = session.document.begin_entity_change_recording();
        assert!(mechanical::set_item_number(&mut session, &occurrence, Some(12345)).is_err());
        assert!(session.document == before);
        assert!(session.document.snapshot_structure() == structure);
        assert!(recorder.take_before_images().is_empty());
        session.document.end_entity_change_recording();
    }
}
