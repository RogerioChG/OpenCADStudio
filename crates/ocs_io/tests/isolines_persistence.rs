//! Sondas de integração de IO propostas; não executadas na prova só de codec.
#![cfg(not(target_arch = "wasm32"))]
use ocs_io::io::{load_bytes, load_file, save, save_to_bytes};
use document::{Document, DxfVersion};

#[test]
fn io_reads_literal_isolines_without_invoking_its_writer() {
    for value in [4, 8] {
        let input = format!("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1027\n9\n$ISOLINES\n70\n{value}\n0\nENDSEC\n0\nEOF\n");
        let doc = load_bytes("literal.dxf", input.into_bytes()).expect("load explicit DXF field");
        assert_eq!(doc.header.isolines, value);
    }
}

#[test]
fn io_byte_save_preserves_isolines_for_dxf_and_dwg() {
    for ext in ["dxf", "dwg"] {
        for value in [4, 8] {
            let mut doc = Document::with_version(DxfVersion::AC1027);
            doc.header.isolines = value;
            let bytes = save_to_bytes(&doc, ext, doc.version).expect("serialize via app preparation");
            let loaded = load_bytes(&format!("roundtrip.{ext}"), bytes).expect("reopen serialized bytes");
            assert_eq!(loaded.header.isolines, value, "{ext} {value}");
            assert_eq!(doc.header.isolines, value, "source is not mutated");
        }
    }
}

struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("ocs-isolines-{}-{serial}", std::process::id()));
        std::fs::create_dir(&path).expect("create exclusively owned scratch fixture");
        Self(path)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

#[test]
fn io_native_atomic_save_preserves_isolines_for_dxf_and_dwg() {
    let scratch = Scratch::new();
    for ext in ["dxf", "dwg"] {
        for value in [4, 8] {
            let mut doc = Document::with_version(DxfVersion::AC1027);
            doc.header.isolines = value;
            let path = scratch.0.join(format!("value-{value}.{ext}"));
            save(&doc, &path).expect("save via native atomic writer path");
            let loaded = load_file(&path).expect("reopen native file");
            assert_eq!(loaded.header.isolines, value, "{ext} {value}");
            assert_eq!(doc.header.isolines, value, "source is not mutated");
        }
    }
}
