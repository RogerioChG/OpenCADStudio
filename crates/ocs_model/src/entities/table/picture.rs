//! Canonical authoring inputs for a derived TABLE picture.
//!
//! The native picture builder does not resolve the full table style chain.
//! Give it an ephemeral TABLE image with resolved text attributes, then restore
//! the authoring image. Never flatten these values into the persisted cells.

use std::sync::Arc;

use document::entities::table::{CellStyle, CellStylePropertyFlags as P};
use document::entities::{MText, Table};
use document::{Document, EntityType, Handle};

use super::{
    cell_content_alignment, cell_text_height, cell_text_style_or_standard,
    resolved_header_suppressed, resolved_title_suppressed, side_margin,
    style_for_property,
};

mod placement;
mod effective;
#[cfg(any(test, feature = "test-hooks"))]
pub use placement::table_placement_diagnostic;
pub use placement::{stage_table_placement, preserved_cell_anchor, resolved_table_placements, prepare_copied_table, register_table_placement_target, TablePlacementError};

const GENERATED_TEXT_APP: &str = "OCS_TABLE_PICTURE_TEXT";

/// Only texts stamped by this adapter opt into TABLE's word-wrap policy.
/// Imported or user-authored MTEXT, including texts in anonymous blocks, keep
/// their normal policy. Block names are never used as a provenance heuristic.
pub fn is_generated_picture_text(text: &MText, document: &Document) -> bool {
    let Some(record) = text.common.extended_data.get_record(GENERATED_TEXT_APP) else {
        return false;
    };
    let Some(document::xdata::XDataValue::Handle(source)) = record.values.first() else {
        return false;
    };
    let Some(EntityType::Table(table)) = document.get_entity(*source) else {
        return false;
    };
    let Some(owner) = document
        .block_records
        .iter()
        .find(|record| record.handle == text.common.owner_handle)
    else {
        return false;
    };
    owner.entity_handles.contains(&text.common.handle)
        && (table.block_record_handle == Some(owner.handle) || table.block_name == owner.name)
}

fn picture_fill_color(color: document::Color) -> document::Color {
    match color {
        document::Color::ByLayer | document::Color::ByBlock => document::Color::ByBlock,
        color => color,
    }
}

// Mirrors the direct TABLE fill selection, including named cell/column/row
// styles before the legacy role fallback. A disabled selected override wins;
// absence of BACKGROUND_COLOR is different from an explicit disabled fill.
fn effective_background(
    table: &Table,
    table_style: Option<&document::objects::TableStyle>,
    row_index: usize,
    column: usize,
) -> (bool, document::Color) {
    let row = &table.rows[row_index];
    let cell = &row.cells[column];
    if let Some(style) = style_for_property(table, row, column, cell, P::BACKGROUND_COLOR) {
        return (style.fill_enabled, style.background_color);
    }
    let title = resolved_title_suppressed(table, table_style);
    let header = resolved_header_suppressed(table, table_style);
    let role = super::row_role_kind(table, title, header, row_index);
    let kind = match role {
        0 => document::objects::TITLE_CELL_STYLE,
        1 => document::objects::HEADER_CELL_STYLE,
        _ => document::objects::DATA_CELL_STYLE,
    };
    let row_projection = table_style.and_then(|style| {
        (row.style_id != 0).then(|| style.cell_style_by_id(row.style_id)).flatten()
            .or_else(|| style.cell_style(kind))
            .map(|named| named.cell_style.to_row_style())
    });
    let cell_projection = table_style.and_then(|style| {
        let id = if cell.style_id != 0 { cell.style_id }
            else { table.columns.get(column).map_or(0, |column| column.style_id) };
        (id != 0).then(|| style.cell_style_by_id(id)).flatten()
            .map(|named| named.cell_style.to_row_style())
    });
    let legacy_role = table_style.map(|style| match role {
        0 => &style.title_row_style,
        1 => &style.header_row_style,
        _ => &style.data_row_style,
    });
    cell_projection.as_ref().or(row_projection.as_ref()).or(legacy_role)
        .map_or((false, document::Color::ByLayer), |style| (style.fill_enabled, style.fill_color))
}

fn prepared_source(table: &Table, document: &Document) -> Table {
    let mut prepared = table.clone();
    let anchor_shifts = super::fitted_text_anchor_shifts(table, document);
    let table_style = super::effective_table_style(table, document);
    // The native builder does not resolve an omitted TABLESTYLE reference.
    // Bind only the temporary image to the already-existing effective style.
    if table.table_style_handle.is_none() { prepared.table_style_handle = table_style.map(|style| style.handle); }
    for (ri, row) in table.rows.iter().enumerate() {
        for (ci, cell) in row.cells.iter().enumerate() {
            let projected_role = effective::row_style(table, document, ri, ci);
            let role = projected_role.as_ref();
            let (horizontal_margin, vertical_margin) = effective::margins(table, document, ri);
            // Normalize legacy flag encoding only in this temporary copy,
            // before installing effective content overrides. Otherwise the
            // native builder's binary_layout() could overwrite them again.
            let mut staged = cell.binary_layout().into_owned();
            let alignment = cell_content_alignment(
                table,
                row,
                ci,
                cell,
                cell.contents.first(),
                role.map(|s| s.alignment as i32),
            );
            let staged_style = staged.style.get_or_insert_with(CellStyle::new);
            let (fill_enabled, fill_color) = effective_background(table, table_style, ri, ci);
            staged_style.property_flags |= P::BACKGROUND_COLOR;
            staged_style.fill_enabled = fill_enabled;
            // Direct TABLE fills resolve both inheritance modes against the
            // TABLE's entity colour. Its picture INSERT copies that common
            // context, whereas layer-0 ByLayer would take only its layer colour.
            // ByBlock preserves the direct meaning even for an explicitly
            // coloured TABLE on a differently coloured layer. Authoring stays
            // untouched: this is only the temporary native-builder image.
            staged_style.background_color = picture_fill_color(fill_color);
            staged_style.property_flags |= P::ALIGNMENT;
            staged_style.alignment = alignment;
            for (property, fallback) in [
                (P::MARGIN_LEFT, horizontal_margin),
                (P::MARGIN_RIGHT, horizontal_margin),
                (P::MARGIN_TOP, vertical_margin),
                (P::MARGIN_BOTTOM, vertical_margin),
            ] {
                let height = cell
                    .contents
                    .first()
                    .and_then(|content| {
                        cell_text_height(table, row, ci, cell, content, role.map(|s| s.text_height))
                    })
                    .unwrap_or(0.18);
                let margin = style_for_property(table, row, ci, cell, property)
                    .map(|style| match property {
                        P::MARGIN_LEFT => style.margin_left,
                        P::MARGIN_RIGHT => style.margin_right,
                        P::MARGIN_TOP => style.margin_top,
                        _ => style.margin_bottom,
                    })
                    .unwrap_or_else(|| side_margin(fallback, height));
                staged_style.property_flags |= property;
                match property {
                    P::MARGIN_LEFT => staged_style.margin_left = margin,
                    P::MARGIN_RIGHT => staged_style.margin_right = margin,
                    P::MARGIN_TOP => staged_style.margin_top = margin,
                    _ => staged_style.margin_bottom = margin,
                }
            }
            // Native MTEXT and direct cells share the atlas-aware fallback
            // anchor; only this temporary image receives the derived offset.
            if let Some(shift)=anchor_shifts.get(&(ri,ci)) {
                let vertical=(alignment-1).div_euclid(3);
                if vertical==0 {staged_style.margin_top+=shift;}
                if vertical==2 {staged_style.margin_bottom-=shift;}
            }
            for (source, target) in cell.contents.iter().zip(&mut staged.contents) {
                target.text_height = cell_text_height(
                    table,
                    row,
                    ci,
                    cell,
                    source,
                    role.map(|style| style.text_height),
                )
                .unwrap_or(0.18);
                target.format_override_flags |= P::TEXT_HEIGHT.bits() as i32;
                if let Some(handle) = cell_text_style_or_standard(
                    document,
                    table,
                    row,
                    ci,
                    cell,
                    Some(source),
                    role,
                    false,
                ) {
                    target.text_style_handle = Some(handle);
                    target.text_style_name = document
                        .text_styles
                        .iter()
                        .find(|style| style.handle == handle)
                        .map(|style| style.name.clone())
                        .unwrap_or_default();
                    target.format_override_flags |= P::TEXT_STYLE.bits() as i32;
                }
                target.color = if !matches!(
                    source.color,
                    document::Color::ByLayer | document::Color::ByBlock
                ) {
                    source.color
                } else if let Some(style) =
                    style_for_property(table, row, ci, cell, P::CONTENT_COLOR)
                {
                    style.content_color
                } else {
                    role.map_or(document::Color::ByBlock, |style| style.text_color)
                };
                target.format_override_flags |= P::CONTENT_COLOR.bits() as i32;
            }
            prepared.rows[ri].cells[ci] = staged;
        }
    }
    prepared
}

/// Restores the exact authoring image on every exit, including unwinding.
/// Only a successfully rebuilt picture may contribute new derived references.
struct AuthoringImage<'a> {
    document: &'a mut Document,
    handle: Handle,
    original: Arc<EntityType>,
    picture: Option<(String, Option<Handle>)>,
}

impl Drop for AuthoringImage<'_> {
    fn drop(&mut self) {
        let restored = match (&self.picture, self.original.as_ref()) {
            (Some((name, handle)), EntityType::Table(original)) => {
                let mut table = (**original).clone();
                if table.block_name != *name || table.block_record_handle != *handle {
                    table.common.raw_record = None;
                }
                table.block_name = name.clone();
                table.block_record_handle = *handle;
                Arc::new(EntityType::Table(Box::new(table)))
            }
            _ => self.original.clone(),
        };
        let _ = self.document.replace_entity_arc(self.handle, restored);
    }
}

fn rebuild_with(
    document: &mut Document,
    handle: Handle,
    preserve_cells: bool,
    rebuild: impl FnOnce(&mut Document, Handle) -> bool,
) -> bool {
    let Some(original) = document.get_entity_arc(handle) else {
        return false;
    };
    let EntityType::Table(table) = original.as_ref() else {
        return false;
    };
    let prepared = prepared_source(table, document);
    let mut authoring = AuthoringImage {
        document,
        handle,
        original,
        picture: None,
    };
    if authoring
        .document
        .replace_entity_arc(handle, Arc::new(EntityType::Table(Box::new(prepared))))
        .is_none()
    {
        return false;
    }
    let changed = rebuild(authoring.document, handle);
    if changed {
        if let Some(EntityType::Table(table)) = authoring.document.get_entity(handle) {
            authoring.picture = Some((
                table.block_name.clone(),
                if preserve_cells {
                    None
                } else {
                    table.block_record_handle
                },
            ));
        }
    }
    changed
}

// Additional compatibility predicate, never a provenance certificate. Called
// alongside the integral known proof: old 7766 proofs can truthfully describe
// their own members while missing an inherited fill that 7766 never generated.
fn picture_background_matches(document: &Document, handle: Handle) -> bool {
    use document::types::Vector3;
    let Some(EntityType::Table(table)) = document.get_entity(handle) else { return false; };
    let Some(block) = placement::picture_record(document, table) else { return false; };
    let style = super::effective_table_style(table, document);
    let xs: Vec<_> = std::iter::once(0.).chain(table.columns.iter().scan(0., |sum,c| {*sum+=c.width;Some(*sum)})).collect();
    let ys: Vec<_> = std::iter::once(0.).chain(table.rows.iter().scan(0., |sum,r| {*sum+=r.height;Some(*sum)})).collect();
    let has_spans = !table.merged_ranges.is_empty() || table.rows.iter()
        .flat_map(|r| &r.cells).any(|c| c.merge_width > 1 || c.merge_height > 1);
    let mut expected = Vec::new();
    for (row,r) in table.rows.iter().enumerate() { for col in 0..r.cells.len() {
        let span = if has_spans { super::merged_owner_and_span(table,row,col) }
            else { Some((row,col,row,col)) };
        let Some((_,_,last_row,last_col)) = span else { continue; };
        let (enabled,color) = effective_background(table,style,row,col);
        if !enabled { continue; }
        let (Some(&x0),Some(&x1),Some(&y0),Some(&y1)) = (xs.get(col),xs.get(last_col+1),ys.get(row),ys.get(last_row+1)) else { return false; };
        expected.push(([Vector3::new(x0,-y0,0.),Vector3::new(x1,-y0,0.),Vector3::new(x0,-y1,0.),Vector3::new(x1,-y1,0.)],picture_fill_color(color)));
    }}
    let actual: Vec<_> = block.entity_handles.iter().filter_map(|h| match document.get_entity(*h) {
        Some(EntityType::Solid(s)) => Some(([s.first_corner,s.second_corner,s.third_corner,s.fourth_corner],s.common.color)), _ => None,
    }).collect();
    actual == expected
}

/// A caller must own an unpublished candidate or an already open complete
/// entity+structure history capture. Neither this enum nor preserve_cells
/// authenticates that obligation. Routine refresh never uses these intents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapturedTableIntent { GenerateAuthored, RenewKnownEffects, RepairKnownBackground }
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapturedTableChange { Unchanged, Rebuilt, ProofRenewed, NotApplicable(String) }
impl CapturedTableChange {
    pub fn changed(&self) -> bool {matches!(self,Self::Rebuilt|Self::ProofRenewed)}
}

/// Compatibility path for existing TABLE authoring callers. Fresh generation
/// and a genuinely changed authoring recipe retain their existing writers.
/// Same-recipe owned pictures (including stale font effects or missing legacy
/// BG) and unproved members return before RAII/native/GEN/NOD/allocator writes.
pub fn refresh_table_picture(document:&mut Document,handle:Handle,preserve_cells:bool)->bool {
    if invalid_explicit_style(document,handle) || placement::uses_legacy_projection(document,handle) { return false; }
    let mut context=placement::context_for(document,handle);
    let state=placement::capture_state(document,handle,context.as_mut());
    match state {
        Ok(placement::CaptureState::Known{same_recipe:true,..})
        | Ok(placement::CaptureState::Known{member_effects_current:false,..})
        | Ok(placement::CaptureState::Unavailable(_)) | Err(_) => false,
        _ => regenerate_picture(document,handle,preserve_cells,context,false,false)
            .map(|change|change.changed()).unwrap_or(false),
    }
}

/// Fallible writing API for the captured/unpublished candidate only. All
/// mechanical callers validate the finished candidate BEFORE live commit.
pub fn refresh_table_picture_in_candidate(
    document:&mut Document,handle:Handle,preserve_cells:bool,intent:CapturedTableIntent,
)->Result<CapturedTableChange,TablePlacementError> {
    use CapturedTableChange as Change;
    use CapturedTableIntent as Intent;
    if invalid_explicit_style(document,handle) {
        return Err(TablePlacementError(format!("TABLE {handle}: explicit TABLESTYLE is invalid; candidate unchanged")));
    }
    if placement::migrate_projection_in_candidate(document,handle)? {
        let context=placement::context_for(document,handle);
        // A3-to4 changes interpretation identity. Force the native public
        // builder under capture, never infer exact parity from its rounded
        // refresh keys/None and never just rehash the old picture as4.
        return regenerate_picture(document,handle,preserve_cells,context,true,true);
    }
    let mut context=placement::context_for(document,handle);
    let state=placement::capture_state(document,handle,context.as_mut())?;
    match state {
        placement::CaptureState::Unavailable(reason)=>return Ok(Change::NotApplicable(reason)),
        placement::CaptureState::Known{same_recipe,current,member_effects_current}=>{
            let background=picture_background_matches(document,handle);
            if same_recipe && current && background {return Ok(Change::Unchanged);}
            if intent==Intent::RenewKnownEffects {
                if !same_recipe || !background {return Ok(Change::NotApplicable("generation recipe or background changed".into()));}
                return Ok(if placement::renew_unchanged_picture_proof(document,handle,context.as_mut()) {
                    Change::ProofRenewed
                } else {Change::Unchanged});
            }
            if intent==Intent::RepairKnownBackground && !same_recipe && member_effects_current {
                return Ok(Change::NotApplicable("authoring recipe changed; generate authored representation first".into()));
            }
            if same_recipe && !background && intent!=Intent::RepairKnownBackground {
                return Ok(Change::NotApplicable("legacy background requires explicit captured repair".into()));
            }
            if same_recipe && background {
                return Ok(if placement::renew_unchanged_picture_proof(document,handle,context.as_mut()) {
                    Change::ProofRenewed
                } else {Change::Unchanged});
            }
        }
        placement::CaptureState::Fresh|placement::CaptureState::Unregistered=>{
            if intent!=Intent::GenerateAuthored {
                return Ok(Change::NotApplicable("no previous integral picture proof".into()));
            }
        }
    }
    regenerate_picture(document,handle,preserve_cells,context,true,false)
}

fn regenerate_picture(
    document:&mut Document,handle:Handle,preserve_cells:bool,
    mut context:Option<placement::Context>,validate_output:bool,force:bool,
)->Result<CapturedTableChange,TablePlacementError> {
    use CapturedTableChange as Change;
    if !rebuild_with(document,handle,preserve_cells,|doc,h| {
        if force {doc.build_table_block(h,Vec::new()).is_some()} else {doc.refresh_table_block(h)}
    }) {
        // A native None is not an integral equivalence or a repair certificate.
        // No proof renewal is allowed in this generation-only fallback.
        if validate_output && !picture_background_matches(document,handle) {
            return Err(TablePlacementError(format!("TABLE {handle}: native builder did not repair background; candidate discarded")));
        }
        return Ok(Change::Unchanged);
    }
    let picture=match document.get_entity(handle) {
        Some(EntityType::Table(t))=>document.block_records.get(&t.block_name).map(|b|b.entity_handles.clone()).unwrap_or_default(),
        _=>Vec::new(),
    };
    if picture.iter().any(|h|matches!(document.get_entity(*h),Some(EntityType::MText(_)))) {
        if !document.app_ids.contains(GENERATED_TEXT_APP) {
            let mut app=document::tables::AppId::new(GENERATED_TEXT_APP);
            app.handle=document.allocate_handle();let _=document.app_ids.add(app);
        }
        for member in picture {
            if let Some(EntityType::MText(text))=document.get_entity_mut(member) {
                let mut tag=document::xdata::ExtendedDataRecord::new(GENERATED_TEXT_APP);
                tag.add_value(document::xdata::XDataValue::Handle(handle));
                text.common.extended_data.add_record(tag);
            }
        }
    }
    placement::apply_registered(document,handle,context.as_mut());
    placement::stamp_picture_proof(document,handle,context.as_mut());
    if validate_output {
        if !picture_background_matches(document,handle) {
            return Err(TablePlacementError(format!("TABLE {handle}: generated background differs from effective inputs; candidate discarded")));
        }
        if context.is_some() && !placement::picture_reusable_with(document,handle,context.as_mut()) {
            return Err(TablePlacementError(format!("TABLE {handle}: generated picture proof is incomplete; candidate discarded")));
        }
    }
    Ok(Change::Rebuilt)
}

#[cfg(test)]
mod tests;

fn invalid_explicit_style(doc:&Document,h:Handle)->bool {
    matches!(doc.get_entity(h),Some(EntityType::Table(t)) if t.table_style_handle.is_some() && super::effective_table_style(t,doc).is_none())
}

pub(super) fn resolved_row_style(table:&Table,doc:&Document,row:usize,col:usize)->Option<document::objects::RowCellStyle> {
    effective::row_style(table,doc,row,col)
}
pub(super) fn resolved_row_margins(table:&Table,doc:&Document,row:usize)->(f64,f64) {
    effective::margins(table,doc,row)
}
