//! Framing uses the model's resolved TEXT placement and glyph geometry, the
//! same geometry used for display. No renderer, UI, IO or character-count fit.
use super::{marker_matches, storage, Balloon, MechanicalError};
use document::entities::{
    Circle, Text, TextHorizontalAlignment as HA, TextVerticalAlignment as VA,
};
use document::types::Vector3;
use document::{Document, EntityType, Handle};

/// Radial clearance beyond the farthest corner of the label's ink bounds.
pub const BALLOON_TEXT_MARGIN_FACTOR: f64 = 0.25;

fn finite(point: Vector3) -> bool {
    [point.x, point.y, point.z].iter().all(|v| v.is_finite())
}

fn xy_normal(normal: Vector3) -> bool {
    finite(normal) && normal.x.abs() < 1e-12 && normal.y.abs() < 1e-12 && normal.z > 0.0
}

/// Actual model glyph bounds in drawing XY coordinates, including resolved
/// font, justification, width, oblique, rotation and mirrored style flags.
/// Mechanical framing currently supports TEXT/circles parallel to drawing XY.
pub fn balloon_text_bounds(
    doc: &Document,
    text: &Text,
) -> Result<([f64; 2], [f64; 2]), MechanicalError> {
    if !finite(text.insertion_point)
        || text.alignment_point.is_some_and(|p| !finite(p))
        || !xy_normal(text.normal)
        || !text.height.is_finite()
        || text.height <= 0.0
        || !text.width_factor.is_finite()
        || !text.rotation.is_finite()
        || !text.oblique_angle.is_finite()
    {
        return Err(MechanicalError::message(
            "Balloon label needs finite dimensions and an XY text plane",
        ));
    }
    let placement = ocs_model::entities::text::text_run_placement_at_scale(text, doc, 1.0);
    if !placement.height.is_finite() || !placement.origin.iter().all(|v| v.is_finite()) {
        return Err(MechanicalError::message(
            "Balloon text placement exceeds the supported numeric range",
        ));
    }
    let value = ocs_model::entities::text::acad_text_encode(&placement.value);
    let (strokes, triangles) = ocs_model::text::lff::tessellate_text_ex(
        [0.0, 0.0],
        placement.height,
        placement.rotation,
        placement.width_factor,
        placement.oblique_angle,
        &placement.font,
        &value,
    );
    let mut min = [f64::INFINITY; 2];
    let mut max = [f64::NEG_INFINITY; 2];
    for point in strokes.iter().flatten().chain(triangles.iter()) {
        for axis in 0..2 {
            let coordinate = placement.origin[axis] + f64::from(point[axis]);
            if !coordinate.is_finite() {
                return Err(MechanicalError::message(
                    "Balloon glyph bounds are not finite",
                ));
            }
            min[axis] = min[axis].min(coordinate);
            max[axis] = max[axis].max(coordinate);
        }
    }
    if !min.iter().chain(max.iter()).all(|v| v.is_finite()) {
        return Err(MechanicalError::message(
            "Balloon label has no measurable glyph geometry",
        ));
    }
    Ok((min, max))
}

/// Keep the effective user anchor, including a deliberately offset label.
/// Legacy Left/Baseline balloons keep their insertion point when repaired.
fn center_text(text: &mut Text) {
    let anchor = match (text.horizontal_alignment, text.vertical_alignment) {
        (HA::Aligned | HA::Fit, _) | (HA::Left, VA::Baseline) => text.insertion_point,
        _ => text.alignment_point.unwrap_or(text.insertion_point),
    };
    text.horizontal_alignment = HA::Center;
    text.vertical_alignment = VA::Middle;
    text.insertion_point = anchor;
    text.alignment_point = Some(anchor);
}

pub(super) fn fit_label(
    doc: &Document,
    text: &mut Text,
    circle: &mut Circle,
) -> Result<(), MechanicalError> {
    if !finite(circle.center)
        || !xy_normal(circle.normal)
        || !circle.radius.is_finite()
        || circle.radius <= 0.0
    {
        return Err(MechanicalError::message(
            "Balloon circle needs a positive finite radius and an XY plane",
        ));
    }
    center_text(text);
    if (text.insertion_point.z - circle.center.z).abs() > 1e-9 {
        return Err(MechanicalError::message(
            "Balloon text and circle must share an elevation",
        ));
    }
    let (min, max) = balloon_text_bounds(doc, text)?;
    let mut required = 0.0_f64;
    for x in [min[0], max[0]] {
        for y in [min[1], max[1]] {
            required = required.max((x - circle.center.x).hypot(y - circle.center.y));
        }
    }
    required += text.height * BALLOON_TEXT_MARGIN_FACTOR;
    if !required.is_finite() {
        return Err(MechanicalError::message(
            "Balloon frame exceeds the supported numeric range",
        ));
    }
    // Grow only. A larger user radius and a useful smaller custom frame are
    // both retained when they already have the required label clearance.
    circle.radius = circle.radius.max(required);
    Ok(())
}

pub(super) fn border_point(previous: Vector3, circle: &Circle) -> Result<Vector3, MechanicalError> {
    let dx = previous.x - circle.center.x;
    let dy = previous.y - circle.center.y;
    let distance = dx.hypot(dy);
    let point = if distance <= 1e-12 {
        circle.center
    } else {
        Vector3::new(
            circle.center.x + dx / distance * circle.radius,
            circle.center.y + dy / distance * circle.radius,
            circle.center.z,
        )
    };
    if !finite(point) {
        return Err(MechanicalError::message(
            "Balloon leader endpoint is not finite",
        ));
    }
    Ok(point)
}

fn component(doc: &Document, text: Handle, code: i32) -> Result<Handle, MechanicalError> {
    let record = doc
        .xrecord(text, storage::DICTIONARY)
        .ok_or_else(|| MechanicalError::message("Balloon component inventory is missing"))?;
    let mut entries = record.entries.iter().filter(|entry| entry.code == code);
    let handle = entries
        .next()
        .and_then(|entry| entry.value.as_handle())
        .ok_or_else(|| MechanicalError::message("Balloon component inventory is invalid"))?;
    if entries.next().is_some() {
        return Err(MechanicalError::message(
            "Balloon component inventory is duplicated",
        ));
    }
    Ok(handle)
}

pub(super) fn refresh(doc: &mut Document, balloon: &Balloon) -> Result<(), MechanicalError> {
    let handle = Handle::new(balloon.entity_id);
    let circle_handle = component(doc, handle, 340)?;
    let leader_handle = component(doc, handle, 341)?;
    if !marker_matches(doc, handle, "balloon", balloon.id.0)
        || !marker_matches(doc, circle_handle, "balloon_component", balloon.id.0)
        || !marker_matches(doc, leader_handle, "balloon_component", balloon.id.0)
    {
        return Err(MechanicalError::message(
            "Balloon component markers differ from their inventory",
        ));
    }
    let Some(EntityType::Text(text)) = doc.get_entity(handle) else {
        return Err(MechanicalError::message(
            "Balloon text is missing or has an incompatible CAD type",
        ));
    };
    let Some(EntityType::Circle(circle)) = doc.get_entity(circle_handle) else {
        return Err(MechanicalError::message(
            "Balloon circle is missing or has an incompatible CAD type",
        ));
    };
    let Some(EntityType::Leader(leader)) = doc.get_entity(leader_handle) else {
        return Err(MechanicalError::message(
            "Balloon leader is missing or has an incompatible CAD type",
        ));
    };
    let (mut text, mut circle, mut leader) = (text.clone(), circle.clone(), leader.clone());
    if leader.annotation_handle != handle
        || leader.vertices.len() < 2
        || !leader.vertices.iter().copied().all(finite)
    {
        return Err(MechanicalError::message(
            "Balloon leader is detached or has invalid geometry",
        ));
    }
    let previous_circle = circle.clone();
    text.value = balloon.item_number.to_string();
    fit_label(doc, &mut text, &mut circle)?;
    let last = leader.vertices.len() - 1;
    let previous = leader.vertices[last - 1];
    let old_end = leader.vertices[last];
    let border = border_point(previous, &previous_circle)?;
    let distance = |a: Vector3, b: Vector3| (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z);
    let tolerance = 1e-8 * previous_circle.radius.max(1.0);
    if distance(old_end, previous_circle.center) <= tolerance
        || distance(old_end, border) <= tolerance
    {
        // Default/new and legacy center-ended leaders follow the frame. Any
        // other endpoint/route is an explicit layout adjustment and stays put.
        leader.vertices[last] = border_point(previous, &circle)?;
    }
    for (handle, mut replacement) in [
        (handle, EntityType::Text(text)),
        (circle_handle, EntityType::Circle(circle)),
        (leader_handle, EntityType::Leader(leader)),
    ] {
        if doc.get_entity(handle) == Some(&replacement) {
            continue;
        }
        // Clones can carry native source bytes. Never reinstall stale bytes
        // after changing text/geometry; leave untouched entities' cache alone.
        replacement.common_mut().raw_record = None;
        *doc.get_entity_mut(handle)
            .expect("validated balloon component") = replacement;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
