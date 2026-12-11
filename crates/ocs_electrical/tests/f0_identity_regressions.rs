use ocs_electrical::record::{assign_ids, Guid, IdSlot, Record};

fn slot(key: u64, record: Option<Record>) -> IdSlot {
    IdSlot { key, record, kind: "WIRE".into(), offset: None, instance: 0 }
}

#[test]
fn migration_reserves_every_guid_allocated_in_the_same_plan() {
    let a = Guid::from_random([1; 16]);
    let b = Guid::from_random([2; 16]);
    // Modela uma fonte de entropia que devolve o mesmo candidato duas vezes. O
    // planejador promete a cada objeto uma identidade própria, incluindo IDs
    // atribuídos antes nesta mesma migração.
    let mut candidates = [a, a, b].into_iter();
    let plan = assign_ids(&[slot(1, None), slot(2, None)], &mut || candidates.next().expect("third candidate is free"));
    assert_eq!(plan.len(), 2);
    assert_eq!(plan[0].record.guid(), Some(a));
    assert_eq!(plan[1].record.guid(), Some(b));
}

#[test]
fn shared_parts_compare_guid_values_instead_of_text_spelling() {
    let guid = Guid::from_random([0xab; 16]);
    let canonical = guid.to_string();
    let slots = [
        slot(1, Some(Record::new("LADDER", &canonical))),
        slot(2, Some(Record::new("LADDER", &canonical.to_ascii_lowercase()))),
        slot(3, Some(Record::new("LADDER", &format!("{{{canonical}}}")))),
    ];
    let plan = assign_ids(&slots, &mut || panic!("a GUID spelling must never create another object"));
    let mut after = slots.to_vec();
    for change in plan {
        assert_eq!(change.record.guid(), Some(guid));
        after[change.index].record = Some(change.record);
    }
    assert!(assign_ids(&after, &mut || panic!("second migration is a no-op")).is_empty());
}

#[test]
fn migration_canonicalizes_accepted_guid_spellings_without_changing_identity() {
    let guid = Guid::from_random([0xab; 16]);
    let canonical = guid.to_string();
    for text in [canonical.to_ascii_lowercase(), format!("{{{canonical}}}"), canonical.replace('-', "")] {
        let mut slots = [slot(1, Some(Record::new("WIRE", &text)))];
        let plan = assign_ids(&slots, &mut || panic!("normalization preserves identity"));
        assert_eq!(plan.len(), 1, "{text}");
        assert_eq!(plan[0].record.id, canonical);
        slots[0].record = Some(plan[0].record.clone());
        assert!(assign_ids(&slots, &mut || panic!("already canonical")).is_empty());
    }
}
