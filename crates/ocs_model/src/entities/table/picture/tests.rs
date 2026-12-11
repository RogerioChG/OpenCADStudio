use super::*;
use document::types::Vector3;

fn text_style(doc: &mut Document, name: &str) -> Handle {
    let mut style = document::tables::TextStyle::new(name);
    style.handle = doc.allocate_handle();
    style.font_file = "txt".into();
    let handle = style.handle;
    doc.text_styles.add(style).unwrap();
    handle
}

fn cell_style(height: f64, handle: Handle) -> CellStyle {
    let mut style = CellStyle::new();
    style.property_flags = P::TEXT_HEIGHT | P::TEXT_STYLE;
    style.text_height = height;
    style.text_style_handle = Some(handle);
    style
}

fn authored(doc: &Document, handle: Handle) -> Table {
    let Some(EntityType::Table(table)) = doc.get_entity(handle) else {
        panic!("missing TABLE");
    };
    (**table).clone()
}

fn picture_texts(doc: &Document, handle: Handle) -> Vec<MText> {
    let table = authored(doc, handle);
    let record = doc.block_records.get(&table.block_name).unwrap();
    record
        .entity_handles
        .iter()
        .filter_map(|handle| match doc.get_entity(*handle) {
            Some(EntityType::MText(text)) => Some((**text).clone()),
            _ => None,
        })
        .collect()
}

fn assert_authoring_kept(actual: &Table, original: &Table) {
    let mut actual = actual.clone();
    actual.block_name = original.block_name.clone();
    actual.block_record_handle = original.block_record_handle;
    // Mudanças de referência derivadas invalidam só o cache bruto byte a byte.
    actual.common.raw_record = original.common.raw_record.clone();
    assert_eq!(&actual, original);
}

#[test]
fn picture_resolves_base_row_column_cell_and_content_without_flattening_authoring() {
    for level in 0..5 {
        let mut doc = Document::new();
        let styles: Vec<_> = (0..5)
            .map(|i| text_style(&mut doc, &format!("OCS_TEST_{i}")))
            .collect();
        let mut table = Table::new(Vector3::ZERO, 1, 1);
        table.set_uniform_row_height(20.0);
        table.set_uniform_column_width(50.0);
        table.set_cell_text(0, 0, "Part");
        table.base_style = Some(cell_style(2.5, styles[0]));
        if level >= 1 {
            table.rows[0].style = Some(cell_style(3.0, styles[1]));
        }
        if level >= 2 {
            table.columns[0].style = Some(cell_style(3.5, styles[2]));
        }
        if level >= 3 {
            table.rows[0].cells[0].style = Some(cell_style(4.0, styles[3]));
        }
        if level >= 4 {
            let content = &mut table.rows[0].cells[0].contents[0];
            content.format_override_flags |= (P::TEXT_HEIGHT | P::TEXT_STYLE).bits() as i32;
            content.text_height = 4.5;
            content.text_style_handle = Some(styles[4]);
        }
        let original = table.clone();
        let handle = doc.add_entity(EntityType::Table(Box::new(table))).unwrap();
        let original = {
            let mut original = original;
            original.common = authored(&doc, handle).common;
            original
        };
        assert!(refresh_table_picture(&mut doc, handle, true));
        let actual = authored(&doc, handle);
        assert!(actual.block_record_handle.is_none());
        assert_authoring_kept(&actual, &original);
        let texts = picture_texts(&doc, handle);
        assert_eq!(texts.len(), 1);
        assert_eq!(texts[0].height, [2.5, 3.0, 3.5, 4.0, 4.5][level]);
        assert_eq!(texts[0].style, format!("OCS_TEST_{level}"));
        assert!(is_generated_picture_text(&texts[0], &doc));
    }
}

#[test]
fn temporary_authoring_image_restored_on_failure_and_unwind() {
    let mut doc = Document::new();
    let style = text_style(&mut doc, "OCS_METRIC_TEST");
    let mut table = Table::new(Vector3::ZERO, 1, 1);
    table.set_cell_text(0, 0, "Original");
    table.base_style = Some(cell_style(2.5, style));
    let handle = doc.add_entity(EntityType::Table(Box::new(table))).unwrap();
    let original = doc.get_entity_arc(handle).unwrap();
    assert!(!rebuild_with(&mut doc, handle, true, |doc, handle| {
        if let Some(EntityType::Table(table)) = doc.get_entity_mut(handle) {
            table.description = "temporary".into();
        }
        false
    }));
    assert_eq!(doc.get_entity(handle), Some(original.as_ref()));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rebuild_with(&mut doc, handle, true, |_, _| {
            panic!("injected picture failure")
        });
    }));
    assert!(result.is_err());
    assert_eq!(doc.get_entity(handle), Some(original.as_ref()));
}

#[test]
fn picture_wrap_matches_direct_table_and_does_not_change_generic_mtext() {
    let mut doc = Document::new();
    let style = text_style(&mut doc, "OCS_WRAP_TEST");
    let mut table = Table::new(Vector3::ZERO, 1, 1);
    table.set_uniform_row_height(50.0);
    table.set_uniform_column_width(12.0);
    table.base_style = Some(cell_style(2.5, style));
    table.set_cell_text(0, 0, "Quantidade");
    let direct = super::super::tessellate_table(&table, &doc, false, [1.0; 4], 1.0, 1.0, false);
    let direct_runs: Vec<_> = direct
        .iter()
        .flat_map(|wire| wire.searchable_text.iter())
        .map(|run| {
            (
                run.text.clone(),
                run.font.clone(),
                run.height,
                [run.origin[0], run.origin[1]],
            )
        })
        .collect();
    let handle = doc.add_entity(EntityType::Table(Box::new(table))).unwrap();
    assert!(refresh_table_picture(&mut doc, handle, true));
    let generated = picture_texts(&doc, handle).remove(0);
    assert_eq!(generated.value, "Quantidade");
    let layout = crate::entities::mtext::layout_of(&generated, &doc, false);
    let picture_runs: Vec<_> = layout
        .strokes
        .iter()
        .filter_map(|stroke| {
            stroke.run.as_ref().map(|run| {
                (
                    run.text.clone(),
                    run.font.clone(),
                    run.height,
                    stroke.origin,
                )
            })
        })
        .collect();
    assert_eq!(direct_runs.len(), picture_runs.len());
    for (direct, picture) in direct_runs.iter().zip(&picture_runs) {
        assert_eq!(
            (&direct.0, &direct.1, direct.2),
            (&picture.0, &picture.1, picture.2)
        );
        assert!((direct.3[0] - picture.3[0]).abs() < 1e-5);
        assert!((direct.3[1] - picture.3[1]).abs() < 1e-5);
    }
    let mut generic = generated.clone();
    generic.common.extended_data.clear();
    assert!(!is_generated_picture_text(&generic, &doc));
    let generic_layout = crate::entities::mtext::layout_of(&generic, &doc, false);
    assert!(
        generic_layout.line_count < layout.line_count,
        "generic MTEXT must retain unbreakable-word policy"
    );
}

#[test]
fn real_cell_change_regenerates_picture_and_keeps_inline_content_and_styles() {
    let mut doc = Document::new();
    let style = text_style(&mut doc, "OCS_CHANGE_TEST");
    let mut table = Table::new(Vector3::ZERO, 1, 1);
    table.set_uniform_column_width(100.0);
    table.set_uniform_row_height(20.0);
    table.base_style = Some(cell_style(2.5, style));
    table.set_cell_text(0, 0, "Before");
    let handle = doc.add_entity(EntityType::Table(Box::new(table))).unwrap();
    assert!(refresh_table_picture(&mut doc, handle, true));
    if let Some(EntityType::Table(table)) = doc.get_entity_mut(handle) {
        table.set_cell_text(0, 0, "{\\H1.25x;Torque\\C1; M10}");
    }
    let original = authored(&doc, handle);
    assert!(refresh_table_picture(&mut doc, handle, true));
    assert_authoring_kept(&authored(&doc, handle), &original);
    let texts = picture_texts(&doc, handle);
    assert_eq!(texts[0].value, "{\\H1.25x;Torque\\C1; M10}");
    assert_eq!(texts[0].height, 2.5);
    assert_eq!(texts[0].style, "OCS_CHANGE_TEST");
}

#[test]
fn table_style_fallback_applies_only_when_authoring_chain_has_no_override() {
    let mut doc = Document::new();
    let fallback = text_style(&mut doc, "OCS_FALLBACK");
    let base = text_style(&mut doc, "OCS_BASE");
    let style_handle = doc.allocate_handle();
    let mut style = document::objects::TableStyle::new("OCS_PICTURE_TEST");
    style.handle = style_handle;
    style.title_row_style.text_height = 6.0;
    style.title_row_style.text_style_handle = Some(fallback);
    doc.objects.insert(
        style_handle,
        document::objects::ObjectType::TableStyle(Box::new(style)),
    );
    for base_override in [false, true] {
        let mut table = Table::new(Vector3::ZERO, 1, 1);
        table.table_style_handle = Some(style_handle);
        table.set_uniform_row_height(20.0);
        table.set_uniform_column_width(50.0);
        table.set_cell_text(0, 0, "Part");
        if base_override {
            table.base_style = Some(cell_style(2.5, base));
        }
        let handle = doc.add_entity(EntityType::Table(Box::new(table))).unwrap();
        assert!(refresh_table_picture(&mut doc, handle, true));
        let text = picture_texts(&doc, handle).remove(0);
        assert_eq!(text.height, if base_override { 2.5 } else { 6.0 });
        assert_eq!(
            text.style,
            if base_override {
                "OCS_BASE"
            } else {
                "OCS_FALLBACK"
            }
        );
    }
}

#[test]
fn copied_or_imported_author_mtext_does_not_opt_in_from_name_or_stale_tag() {
    let mut doc = Document::new();
    let mut table = Table::new(Vector3::ZERO, 1, 1);
    table.set_cell_text(0, 0, "Part");
    let handle = doc.add_entity(EntityType::Table(Box::new(table))).unwrap();
    assert!(refresh_table_picture(&mut doc, handle, true));
    let mut text = picture_texts(&doc, handle).remove(0);
    assert!(is_generated_picture_text(&text, &doc));
    // Uma entidade copiada tem outra identidade mesmo quando a tag de origem sobreviveu.
    text.common.handle = Handle::NULL;
    assert!(!is_generated_picture_text(&text, &doc));
    let mut ordinary = MText::new();
    ordinary.common.owner_handle = authored(&doc, handle)
        .block_record_handle
        .unwrap_or(Handle::NULL);
    assert!(!is_generated_picture_text(&ordinary, &doc));
}
