use super::*;
use document::{Dwg, EntityType, Format};

fn drawing(units: i16) -> Document {
    let mut doc = Document::with_version(DxfVersion::AC1014);
    doc.header.insertion_units = units;
    doc.header.measurement = 1;
    doc.add_entity(EntityType::Line(document::entities::Line::new()))
        .unwrap();
    doc
}

#[test]
fn two_native_r14_rewrites_retain_explicit_units_without_mutating_the_source() {
    for units in [0, 1, 4, 6, 21, 24] {
        let mut doc = drawing(units);
        let entity = doc.entities().next().unwrap().common().handle;
        let mut saved_handle = None;
        for pass in 1..=2 {
            // Força trabalho real do codificador em vez da passagem direta de entidades nativas.
            for entity in doc.entities_mut() {
                entity.common_mut().raw_record = None;
            }
            let before = doc.clone();
            let bytes = crate::serialize_document(&doc, "dwg").unwrap();
            assert!(doc == before, "serialization changed the live drawing");
            assert_eq!(&bytes[..6], b"AC1014");
            doc = Dwg.read(&bytes).unwrap().0;
            // O codec bruto não tem campo INSUNITS no R14. A restauração exige
            // o registro próprio explícito, não um padrão métrico.
            assert_eq!(doc.header.insertion_units, 0);
            restore_legacy_dwg_units(&mut doc).unwrap();
            assert_eq!(doc.header.insertion_units, units);
            assert_eq!(doc.header.measurement, 1);
            assert!(doc.get_entity(entity).is_some());
            let (handle, stored) = record(&doc).unwrap().unwrap();
            assert_eq!(stored, units);
            if let Some(saved) = saved_handle {
                assert_eq!(handle, saved);
            }
            saved_handle = Some(handle);
            println!("R14 INSUNITS={units} pass={pass} magic=AC1014 explicit-record=exact entity-handle=preserved");
        }
    }
}

#[test]
fn profile_or_measurement_never_infers_units_for_foreign_r14() {
    let mut doc = drawing(4);
    let bytes = Dwg.write(&doc).unwrap().0; // arquivo estrangeiro/bruto não adaptado
    doc = Dwg.read(&bytes).unwrap().0;
    assert_eq!(doc.header.measurement, 1);
    restore_legacy_dwg_units(&mut doc).unwrap();
    assert_eq!(doc.header.insertion_units, 0);
    assert!(record(&doc).unwrap().is_none());
}

#[test]
fn preparation_is_idempotent_and_updates_the_same_record_after_unit_edit() {
    let mut doc = drawing(4);
    prepare_legacy_dwg_units(&mut doc).unwrap();
    let first = doc.clone();
    let (handle, _) = record(&doc).unwrap().unwrap();
    prepare_legacy_dwg_units(&mut doc).unwrap();
    assert!(doc == first);
    doc.header.insertion_units = 1;
    prepare_legacy_dwg_units(&mut doc).unwrap();
    assert_eq!(record(&doc).unwrap(), Some((handle, 1)));
    assert_eq!(doc.objects.len(), first.objects.len());
}

#[test]
fn native_newer_header_precedes_stale_legacy_record() {
    let mut doc = drawing(4);
    prepare_legacy_dwg_units(&mut doc).unwrap();
    doc.version = DxfVersion::AC1015;
    doc.header.insertion_units = 1;
    let before = doc.clone();
    prepare_legacy_dwg_units(&mut doc).unwrap();
    restore_legacy_dwg_units(&mut doc).unwrap();
    assert!(doc == before);
    let bytes = crate::serialize_document(&doc, "dwg").unwrap();
    let mut reopened = Dwg.read(&bytes).unwrap().0;
    restore_legacy_dwg_units(&mut reopened).unwrap();
    assert_eq!(reopened.header.insertion_units, 1);
}

#[test]
fn future_corrupt_duplicate_and_incomplete_records_refuse_overwrite_or_restore() {
    let mut good = drawing(4);
    prepare_legacy_dwg_units(&mut good).unwrap();
    let (handle, _) = record(&good).unwrap().unwrap();
    for case in 0..7 {
        let mut doc = good.clone();
        if case == 5 {
            doc.named_objects_dictionary_mut()
                .unwrap()
                .entries
                .push((KEY.to_lowercase(), handle));
        } else if case == 6 {
            doc.objects.insert(
                handle,
                ObjectType::Dictionary(document::objects::Dictionary::new()),
            );
        } else {
            let Some(ObjectType::XRecord(record)) = doc.objects.get_mut(&handle) else {
                panic!()
            };
            match case {
                0 => record.entries[0] = XRecordEntry::new(70, XRecordValue::Int16(99)),
                1 => record.entries[1] = XRecordEntry::new(71, XRecordValue::String("4".into())),
                2 => record
                    .entries
                    .push(XRecordEntry::string(3, "future opaque content")),
                3 => record.entries_complete = false,
                _ => record.owner = Handle::NULL,
            }
        }
        let before = doc.clone();
        assert!(prepare_legacy_dwg_units(&mut doc).is_err());
        assert!(restore_legacy_dwg_units(&mut doc).is_err());
        assert!(crate::serialize_document(&doc, "dwg").is_err());
        assert!(doc == before, "case {case} changed the original drawing");
    }
}
