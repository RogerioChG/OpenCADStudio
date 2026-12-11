//! Linha de base reproduzível da BOM plana; veja F0_BENCHMARK.md na documentação do workspace (fora deste repositório).
//! Sem dependências de IO/UI/codec e sem limite de aprovação/reprovação de desempenho.
use ocs_mechanical::{
    BomItemNumber, BomKey, BomRow, DefinitionId, MechanicalDocument, OccurrenceId, PartDefinition,
    PartOccurrence, PartProperties, PartView, ViewId,
};
use std::{hint::black_box, time::Instant};

const DEFINITIONS: usize = 1_000;
const OCCURRENCES: usize = 10_000;
const VIEWS_PER_OCCURRENCE: usize = 2;

fn properties(index: usize) -> PartProperties {
    PartProperties {
        code: format!("F0-{index:04}"),
        revision: "A".into(),
        description: format!("Authorial benchmark part {index:04}"),
        material: format!("TEST-MATERIAL-{}", index % 4),
        variant: format!("V{:02}", index % 8),
    }
}

/// Construção direta de DTOs, equivalente a carregar um conjunto de dados já numerado.
/// Propositalmente, isto não mede 10.000 comandos interativos de inserção.
fn dataset() -> MechanicalDocument {
    let mut doc = MechanicalDocument::default();
    doc.definitions.reserve(DEFINITIONS);
    doc.bom.item_numbers.reserve(DEFINITIONS);
    doc.occurrences.reserve(OCCURRENCES);
    doc.views.reserve(OCCURRENCES * VIEWS_PER_OCCURRENCE);
    for index in 0..DEFINITIONS {
        let properties = properties(index);
        doc.bom.item_numbers.push(BomItemNumber {
            key: BomKey::from(&properties),
            item_number: (index + 1) as u32,
            fixed: false,
        });
        doc.definitions.push(PartDefinition {
            id: DefinitionId((index + 1) as u64),
            properties,
        });
    }
    for index in 0..OCCURRENCES {
        let id = OccurrenceId((index + 1) as u64);
        doc.occurrences.push(PartOccurrence {
            id,
            definition_id: DefinitionId((index % DEFINITIONS + 1) as u64),
            entity_ids: vec![(index + 1) as u64],
            parent_id: None,
        });
        for view in 0..VIEWS_PER_OCCURRENCE {
            let view_index = index * VIEWS_PER_OCCURRENCE + view;
            doc.views.push(PartView {
                id: ViewId((view_index + 1) as u64),
                occurrence_id: id,
                entity_ids: vec![(OCCURRENCES + view_index + 1) as u64],
            });
        }
    }
    doc
}

/// FNV-1a sobre inteiros little-endian explícitos e UTF-8 prefixado pelo comprimento.
/// Estável entre execuções/arquiteturas; usado para consumir toda a saída das consultas.
fn checksum(rows: &[BomRow]) -> u64 {
    fn feed(hash: &mut u64, bytes: &[u8]) {
        for byte in bytes {
            *hash = (*hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
        }
    }
    let mut hash = 0xcbf29ce484222325;
    feed(&mut hash, &(rows.len() as u64).to_le_bytes());
    for row in rows {
        feed(&mut hash, &u64::from(row.item_number).to_le_bytes());
        feed(&mut hash, &row.quantity.to_le_bytes());
        for value in [
            &row.key.code,
            &row.key.revision,
            &row.key.variant,
            &row.key.material,
            &row.properties.code,
            &row.properties.revision,
            &row.properties.variant,
            &row.properties.material,
            &row.properties.description,
        ] {
            feed(&mut hash, &(value.len() as u64).to_le_bytes());
            feed(&mut hash, value.as_bytes());
        }
        feed(&mut hash, &(row.occurrence_ids.len() as u64).to_le_bytes());
        for id in &row.occurrence_ids {
            feed(&mut hash, &id.0.to_le_bytes());
        }
    }
    hash
}

fn validate(rows: &[BomRow]) {
    assert_eq!(rows.len(), DEFINITIONS);
    assert_eq!(
        rows.iter().map(|row| row.quantity).sum::<u64>(),
        OCCURRENCES as u64
    );
    for (index, row) in rows.iter().enumerate() {
        let expected_properties = properties(index);
        assert_eq!(row.key, BomKey::from(&expected_properties));
        assert_eq!(row.properties, expected_properties);
        assert_eq!(row.item_number, (index + 1) as u32);
        assert_eq!(row.quantity, (OCCURRENCES / DEFINITIONS) as u64);
        let expected_ids: Vec<_> = (index..OCCURRENCES)
            .step_by(DEFINITIONS)
            .map(|id| OccurrenceId((id + 1) as u64))
            .collect();
        assert_eq!(row.occurrence_ids, expected_ids);
    }
}

fn percentile(samples: &[u128], percentile: usize) -> u128 {
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    // Posição mais próxima: ceil(p * N / 100), com posições começando em um.
    sorted[(percentile * sorted.len()).div_ceil(100) - 1]
}

fn main() {
    let mut iterations = 50usize;
    let mut warmup = 5usize;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value: usize = args
            .next()
            .expect("expected integer value")
            .parse()
            .expect("invalid integer");
        match arg.as_str() {
            "--iterations" => iterations = value,
            "--warmup" => warmup = value,
            _ => panic!("unknown option: {arg}"),
        }
    }
    assert!(
        (1..=10_000).contains(&iterations),
        "iterations must be 1..=10000"
    );
    assert!(warmup <= 10_000, "warmup must be <=10000");
    assert!(!cfg!(debug_assertions), "run this benchmark with --release");
    println!("dataset=f0-flat-bom-v1 definitions={DEFINITIONS} occurrences={OCCURRENCES} views_per_occurrence={VIEWS_PER_OCCURRENCE} seed=none");
    println!(
        "arch={} os={} iterations={iterations} warmup={warmup} debug_assertions={}",
        std::env::consts::ARCH,
        std::env::consts::OS,
        cfg!(debug_assertions)
    );

    let doc = dataset();
    assert!(doc.audit().is_empty(), "dataset must pass domain audit");
    let baseline = doc.try_bom().expect("valid benchmark BOM");
    validate(&baseline);
    let expected_checksum = checksum(&baseline);
    println!(
        "expected_rows={} expected_quantity={OCCURRENCES} checksum={expected_checksum:016x}",
        baseline.len()
    );
    drop(baseline);
    for _ in 0..warmup {
        let built = black_box(dataset());
        let rows = black_box(black_box(&built).try_bom().expect("valid benchmark BOM"));
        assert_eq!(black_box(checksum(&rows)), expected_checksum);
    }

    let mut construction = Vec::with_capacity(iterations);
    let mut query = Vec::with_capacity(iterations);
    println!("phase,iteration,duration_ns,checksum");
    for iteration in 1..=iterations {
        let start = Instant::now();
        let built = black_box(dataset());
        let elapsed = start.elapsed().as_nanos();
        construction.push(elapsed);
        // Validação, checksum, saída e destruição ficam fora do intervalo.
        assert_eq!(built.occurrences.len(), OCCURRENCES);
        let rows = black_box(black_box(&built).try_bom().expect("valid benchmark BOM"));
        validate(&rows);
        assert_eq!(black_box(checksum(&rows)), expected_checksum);
        drop(rows);
        drop(built);
        println!("construction,{iteration},{elapsed},{expected_checksum:016x}");
    }
    for iteration in 1..=iterations {
        let start = Instant::now();
        let rows = black_box(black_box(&doc).try_bom().expect("valid benchmark BOM"));
        let elapsed = start.elapsed().as_nanos();
        query.push(elapsed);
        validate(&rows);
        let actual_checksum = black_box(checksum(&rows));
        assert_eq!(actual_checksum, expected_checksum);
        drop(rows);
        println!("query,{iteration},{elapsed},{actual_checksum:016x}");
    }
    for (phase, samples) in [("construction", construction), ("query", query)] {
        println!(
            "summary phase={phase} n={} p50_ns={} p95_ns={} min_ns={} max_ns={}",
            samples.len(),
            percentile(&samples, 50),
            percentile(&samples, 95),
            samples.iter().min().unwrap(),
            samples.iter().max().unwrap()
        );
    }
}
