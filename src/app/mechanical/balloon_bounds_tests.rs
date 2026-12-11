//! Regressão no hospedeiro para o estouro de alinhamento/número de balão observado visualmente (P2).
//! Usa entrada de comando e as métricas de texto do renderizador, não um oráculo de tamanho do número.
use super::*;
use document::entities::{
    Circle, Text, TextHorizontalAlignment as HA, TextVerticalAlignment as VA,
};

#[derive(Debug, Clone, PartialEq)]
struct BalloonImage {
    text: Text,
    circle: Circle,
}

fn images(app: &OpenCADStudio) -> Vec<BalloonImage> {
    let doc = &app.tabs[app.active_tab].scene.session.document;
    let mechanical::LoadedDocument::Known(model) = mechanical::load_document(doc).unwrap() else {
        panic!("expected mechanical state");
    };
    model
        .balloons
        .iter()
        .map(|balloon| {
            let text_handle = Handle::new(balloon.entity_id);
            let Some(EntityType::Text(text)) = doc.get_entity(text_handle) else {
                panic!("missing balloon TEXT");
            };
            let circle_handle = doc
                .xrecord(text_handle, "OCS_MECHANICAL")
                .unwrap()
                .entries
                .iter()
                .find(|entry| entry.code == 340)
                .and_then(|entry| entry.value.as_handle())
                .expect("typed balloon Circle reference");
            let Some(EntityType::Circle(circle)) = doc.get_entity(circle_handle) else {
                panic!("missing balloon Circle");
            };
            BalloonImage {
                text: text.clone(),
                circle: circle.clone(),
            }
        })
        .collect()
}

fn assert_fitted(app: &OpenCADStudio, expected: u32) -> Vec<BalloonImage> {
    let result = images(app);
    let doc = &app.tabs[app.active_tab].scene.session.document;
    for image in &result {
        let (text, circle) = (&image.text, &image.circle);
        assert_eq!(text.value, expected.to_string());
        assert_eq!(text.horizontal_alignment, HA::Center);
        assert_eq!(text.vertical_alignment, VA::Middle);
        assert_eq!(text.insertion_point, circle.center);
        assert_eq!(text.alignment_point, Some(circle.center));
        assert!(circle.radius.is_finite() && circle.radius > 0.);

        // Mesma fonte/estilo, justificação e pipeline de rotação do TEXT renderizado.
        // A fixture de teste está no XY do SCG. O bounding_box genérico de TEXT do documento ignora
        // a justificação e de propósito não é usado como oráculo visual.
        let placement = ocs_model::entities::text::text_run_placement_at_scale(text, doc, 1.0);
        let ink = ocs_model::entities::text_support::text_local_bounds(
            &placement.font,
            &placement.value,
            placement.height,
            placement.width_factor,
            placement.oblique_angle,
        )
        .expect("number has measurable glyph ink");
        let (sin, cos) = f64::from(placement.rotation).sin_cos();
        let mut max_distance = 0_f64;
        for x in [ink.ink_min[0], ink.ink_max[0]] {
            for y in [ink.ink_min[1], ink.ink_max[1]] {
                let x = f64::from(x);
                let y = f64::from(y);
                let world_x = placement.origin[0] + cos * x - sin * y;
                let world_y = placement.origin[1] + sin * x + cos * y;
                assert!(
                    world_x.is_finite() && world_y.is_finite(),
                    "finite glyph bounds"
                );
                max_distance =
                    max_distance.max((world_x - circle.center.x).hypot(world_y - circle.center.y));
            }
        }
        assert!(
            max_distance <= circle.radius + 1e-5,
            "rendered ink bounds escape balloon {}: distance={max_distance}, radius={}",
            text.value,
            circle.radius
        );

        eprintln!(
            "balloon={} value={} radius={:.6} renderer_max_distance={:.6} align={:?}/{:?}",
            text.common.handle,
            text.value,
            circle.radius,
            max_distance,
            text.horizontal_alignment,
            text.vertical_alignment
        );
    }
    for kind in ["TEXT", "CIRCLE"] {
        let count = doc
            .entities()
            .filter(|entity| {
                entity.common().layer == "OCM_BALLOON"
                    && match (kind, entity) {
                        ("TEXT", EntityType::Text(_)) | ("CIRCLE", EntityType::Circle(_)) => true,
                        _ => false,
                    }
            })
            .count();
        assert_eq!(count, result.len(), "no orphan {kind} after history replay");
    }
    assert_eq!(rows(app).len(), 1);
    assert_eq!(
        rows(app)[0].quantity,
        1,
        "balloons must not add physical occurrences"
    );
    assert_eq!(rows(app)[0].item_number, expected);
    result
}

fn number(app: &mut OpenCADStudio, part: Handle, item: u32) {
    select(app, part);
    let _ = app.dispatch_command("OCMITEMNUMBER");
    text(app, &item.to_string());
    assert!(app.tabs[app.active_tab].active_cmd.is_none());
    assert_eq!(
        rows(app)[0].item_number,
        item,
        "real item number command must apply"
    );
}

fn update(app: &mut OpenCADStudio) {
    let _ = app.dispatch_command("OCMUPDATE");
    text(app, "APPLY");
    assert!(app.tabs[app.active_tab].active_cmd.is_none());
}

#[test]
fn mechanical_balloon_number_bounds_and_history() {
    let mut app = app();
    let _ = app.dispatch_command("OCMSETUP");
    text(&mut app, "METRIC");
    let part = line(&mut app, 0.);
    reference(&mut app, part, "BALLOON-P2");
    let source_geometry = app.tabs[app.active_tab]
        .scene
        .session
        .document
        .get_entity(part)
        .unwrap()
        .clone();
    for (index, item) in [1, 12, 12345].into_iter().enumerate() {
        let before = images(&app);
        let previous_number = rows(&app)[0].item_number;
        number(&mut app, part, item);
        let numbered = assert_fitted(&app, item);
        for (old, new) in before.iter().zip(&numbered) {
            assert!(
                new.circle.radius >= old.circle.radius,
                "update must not shrink a circle"
            );
        }
        app.undo_active_tab();
        assert_eq!(assert_fitted(&app, previous_number), before);
        app.redo_active_tab();
        assert_eq!(assert_fitted(&app, item), numbered);
        update(&mut app);
        assert_eq!(assert_fitted(&app, item), numbered);

        // Exercita tanto a criação quanto a regeneração para todo tamanho de número.
        select(&mut app, part);
        let _ = app.dispatch_command("OCMBALLOON");
        point(&mut app, 5., 0.);
        point(&mut app, 62. + 20. * index as f64, 35.);
        let created = assert_fitted(&app, item);
        assert_eq!(created.len(), index + 1);
        app.undo_active_tab();
        assert_eq!(assert_fitted(&app, item), numbered);
        app.redo_active_tab();
        assert_eq!(assert_fitted(&app, item), created);
    }

    // O círculo maior e a apresentação de texto do usuário sobrevivem à regeneração e a
    // desfazer/refazer. Mantém inalteradas a geometria de origem e a quantidade física.
    let i = app.active_tab;
    let first = images(&app).remove(0);
    app.push_undo_snapshot(i, "Balloon presentation override");
    let Some(EntityType::Text(t)) = app.tabs[i]
        .scene
        .session
        .document
        .get_entity_mut(first.text.common.handle)
    else {
        unreachable!()
    };
    t.height = 4.;
    t.width_factor = 1.4;
    t.rotation = 0.35;
    t.style = "Standard".into();
    t.common.color = document::Color::from_index(3);
    let Some(EntityType::Circle(c)) = app.tabs[i]
        .scene
        .session
        .document
        .get_entity_mut(first.circle.common.handle)
    else {
        unreachable!()
    };
    c.radius = 25.;
    c.common.color = document::Color::from_index(5);
    app.tabs[i].dirty = true;
    app.finish_pending_history(i);
    let custom = assert_fitted(&app, 12345);
    number(&mut app, part, 1);
    let shrunk_number = assert_fitted(&app, 1);
    let mut expected_text = custom[0].text.clone();
    expected_text.value = "1".into();
    assert_eq!(shrunk_number[0].text, expected_text);
    assert_eq!(shrunk_number[0].circle, custom[0].circle);
    update(&mut app);
    assert_eq!(assert_fitted(&app, 1), shrunk_number);
    app.undo_active_tab();
    assert_eq!(assert_fitted(&app, 12345), custom);
    app.redo_active_tab();
    assert_eq!(assert_fitted(&app, 1), shrunk_number);
    assert_eq!(
        app.tabs[i].scene.session.document.get_entity(part),
        Some(&source_geometry)
    );
}
