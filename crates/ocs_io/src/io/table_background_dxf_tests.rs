//! Gravação/leitura real de arquivo nativo das cores de fundo modernas de TABLEFORMAT.
use super::*;
use document::entities::table::{CellStyle, CellStylePropertyFlags};
use document::entities::Table;
use document::types::{Color, Vector3};

const VERSIONS: [document::DxfVersion; 2] = [
    document::DxfVersion::AC1024,
    document::DxfVersion::AC1032,
];

fn style(color: Color, enabled: bool) -> CellStyle {
    let mut style = CellStyle::new();
    style.property_flags = CellStylePropertyFlags::BACKGROUND_COLOR;
    style.background_color = color;
    style.fill_enabled = enabled;
    style
}

fn roundtrip(case: &str, version: document::DxfVersion, value: Option<CellStyle>)
    -> (Option<CellStyle>, Vec<Vec<(i32, String)>>)
{
    let scratch = tempfile::tempdir().unwrap();
    let path = scratch.path().join("background.dxf");
    let mut doc = Document::new();
    let mut table = Table::new(Vector3::ZERO, 1, 1);
    assert!(table.set_cell_text(0, 0, "background"));
    table.rows[0].cells[0].style = value;
    let handle = doc.add_entity(EntityType::Table(Box::new(table))).unwrap();
    save_as_version(&doc, &path, version).expect("real native DXF write");
    let bytes = std::fs::read(&path).unwrap();
    let loaded = load_file(&path).expect("real DXF readback");
    if let Some(root) = std::env::var_os("OCS_TOKEN_MATERIAL_EVIDENCE") {
        let root = std::path::PathBuf::from(root).join(format!("{case}-{version:?}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("published.dxf"), &bytes).unwrap();
        std::fs::write(root.join("source.debug"), format!("{doc:#?}")).unwrap();
        std::fs::write(root.join("readback.debug"), format!("{loaded:#?}")).unwrap();
    }
    let Some(EntityType::Table(table)) = loaded.get_entity(handle) else {
        panic!("the same TABLE handle must be decoded");
    };
    let result = table.rows[0].cells[0].style.clone();
    let text = String::from_utf8(bytes).expect("ASCII DXF fixture");
    let lines: Vec<_> = text.lines().collect();
    assert_eq!(lines.len() % 2, 0);
    let mut formats = Vec::new();
    let mut current = None;
    for pair in lines.chunks_exact(2) {
        let code: i32 = pair[0].trim().parse().unwrap();
        let value = pair[1].trim().to_string();
        if code == 1 && value == "TABLEFORMAT_BEGIN" {
            assert!(current.is_none());
            current = Some(Vec::new());
        } else if code == 309 && value == "TABLEFORMAT_END" {
            formats.push(current.take().expect("TABLEFORMAT start"));
        } else if let Some(format) = current.as_mut() {
            format.push((code, value));
        }
    }
    assert!(!formats.is_empty(), "fixture reaches modern TABLEFORMAT producer");
    (result, formats)
}

fn background_format(formats: &[Vec<(i32, String)>], index: &str) -> bool {
    formats.iter().any(|format| {
        format.iter().find(|(code, _)| *code == 62)
            .is_some_and(|(_, value)| value == index)
    })
}

#[test]
fn modern_table_rgb_background_survives_native_dxf_exactly() {
    for version in VERSIONS {
        let (loaded, formats) = roundtrip("rgb", version,
            Some(style(Color::Rgb { r: 10, g: 20, b: 30 }, true)));
        let loaded = loaded.expect("authored background override");
        assert_eq!(loaded.background_color, Color::Rgb { r: 10, g: 20, b: 30 });
        assert!(loaded.fill_enabled);
        assert!(background_format(&formats, "168"), "ACI compatibility fallback");
        assert!(formats.iter().any(|format| format.iter().any(|(code, value)|
            *code == 420 && value.parse::<i32>().ok() == Some(0x0A141E))),
            "RGB must exist in physical TABLEFORMAT bytes, not only a private model");
    }
}

#[test]
fn modern_table_index_background_stays_an_index() {
    for version in VERSIONS {
        let (loaded, formats) = roundtrip("index", version, Some(style(Color::Index(168), true)));
        let loaded = loaded.expect("authored indexed background");
        assert_eq!(loaded.background_color, Color::Index(168));
        assert!(loaded.fill_enabled);
        assert!(background_format(&formats, "168"));
        assert!(formats.iter().all(|format| format.iter().all(|(code, _)| *code != 420)),
            "indexed background must not gain invented RGB");
    }
}

#[test]
fn modern_table_absent_cell_override_does_not_create_fill() {
    for version in VERSIONS {
        let (loaded, formats) = roundtrip("absent", version, None);
        assert!(loaded.is_none(), "absent cell override stays absent");
        assert!(formats.iter().all(|format| format.iter().all(|(code, _)| *code != 420)));
    }
}

#[test]
fn modern_table_disabled_background_sentinels_stay_disabled() {
    for version in VERSIONS {
        for color in [Color::ByBlock, Color::None] {
            let (loaded, formats) = roundtrip(&format!("disabled-{color:?}"), version,
                Some(style(color, false)));
            let loaded = loaded.expect("explicit disabled background override");
            assert_eq!(loaded.background_color, color);
            assert!(!loaded.fill_enabled);
            assert!(formats.iter().all(|format| format.iter().all(|(code, _)| *code != 420)));
        }
    }
}
