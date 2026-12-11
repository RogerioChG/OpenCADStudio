//! Regressões da revisão independente. Mantenha o oráculo par a par inalterado.
use super::*;
use crate::geom::p;

fn wire(key: u64, a: P2, b: P2, rail: bool) -> Wire {
    Wire { key, a, b, rail, fixed: None, label: None, layer: "WIRES".into() }
}

fn assert_reference(live: &LiveSchematic) {
    let s = live.schematic();
    assert_eq!(live.networks(), s.networks_reference());
    for w in &s.wires {
        for q in [w.a, w.b, w.a.add(w.b).scale(0.5), w.a.add(p(TOL * 0.9, 0.0))] {
            assert_eq!(live.wires_at(q), s.wires_at(q), "query {q:?}");
        }
    }
}

#[test]
fn conflicting_batch_entries_obey_delta_apply_order() {
    let mut live = LiveSchematic::new(Schematic {
        wires: vec![wire(1, p(0.0, 0.0), p(10.0, 0.0), false), wire(2, p(10.0, 0.0), p(20.0, 0.0), false)],
        ..Default::default()
    });
    for step in 0..48 {
        let x = (step % 3) as f64 * 10.0;
        // Remoção seguida de modificação/adição revive a chave;
        // a última adição vence, incluindo mudanças de trilho e comprimento zero.
        let d = Delta {
            wires_removed: vec![1, 1, 999],
            wires_modified: vec![wire(1, p(100.0, 0.0), p(110.0, 0.0), true)],
            wires_added: vec![wire(1, p(x, 0.0), p(x + 10.0, 0.0), false), wire(1, p(x, 0.0), p(10.0, 0.0), step % 2 == 0)],
            ..Default::default()
        };
        live.apply_delta(&d);
        assert_reference(&live);
    }
    live.apply_delta(&Delta { wires_removed: vec![1, 2], ..Default::default() });
    assert_reference(&live);
    live.apply_delta(&Delta { wires_added: vec![wire(2, p(0.0, 0.0), p(10.0, 0.0), false)], ..Default::default() });
    assert_reference(&live);
}

#[test]
fn multipin_terminals_and_links_split_and_merge_on_interior_points() {
    let mut s = super::tests::big_sheet(3, 5);
    s.wires = (0..4).map(|i| wire(i + 1, p(0.0, i as f64 * 10.0), p(10.0, i as f64 * 10.0), false)).collect();
    let mut terminal = s.components[0].clone();
    terminal.key = 100;
    terminal.passthrough = true;
    terminal.pins = vec![p(5.0, 0.0), p(5.0, 10.0), p(5.0, 20.0)];
    s.components = vec![terminal.clone()];
    let mut live = LiveSchematic::new(s);
    assert_reference(&live);
    assert_eq!(live.networks().len(), 2);
    for step in 0..36 {
        terminal.passthrough = step % 3 != 0;
        terminal.pins[2] = p(5.0, if step % 2 == 0 { 30.0 } else { 20.0 });
        live.apply_delta(&Delta {
            components_removed: vec![100],
            components_modified: vec![terminal.clone()],
            components_added: vec![terminal.clone()],
            links: Some(if step % 2 == 0 { vec![(p(5.0, 10.0), p(5.0, 20.0))] } else { vec![] }),
            ..Default::default()
        });
        assert_reference(&live);
    }
}

#[test]
fn tolerance_and_overflow_queries_match_the_pairwise_oracle() {
    let mut live = LiveSchematic::new(Schematic {
        wires: vec![wire(1, p(-0.001, 0.0), p(0.999, 0.0), false), wire(2, p(1.0, 0.0), p(2.0, 0.0), false)],
        ..Default::default()
    });
    for scale in [1.0, 1e6, -1e6, 1e16, -1e16, 1.0] {
        live.apply_delta(&Delta {
            wires_added: vec![wire(3, p(0.0, 0.0), p(scale, scale), false)],
            links: Some(vec![(p(1.5, 0.0), p(scale, scale))]),
            ..Default::default()
        });
        assert_reference(&live);
    }
}

/// Remoção/reconexão repetida da ponte, com uma folha conectada de 2.000 fios.
/// O cronômetro inclui o delta E todas as redes/pinos materializados; a
/// construção do oráculo fica fora do intervalo cronometrado.
#[test]
#[ignore]
fn connected_sheet_bench() {
    use std::time::{Duration, Instant};
    let s = Schematic {
        wires: (0..2000).map(|i| wire(i + 1, p(i as f64, 0.0), p((i + 1) as f64, 0.0), false)).collect(),
        ..Default::default()
    };
    let build_start = Instant::now();
    let mut live = LiveSchematic::new(s);
    let _ = live.networks();
    let build = build_start.elapsed();
    assert_reference(&live);
    let mut times = Vec::new();
    for step in 0..30 {
        let d = if step % 2 == 0 {
            Delta { wires_removed: vec![1001], ..Default::default() }
        } else {
            Delta { wires_added: vec![wire(1001, p(1000.0, 0.0), p(1001.0, 0.0), false)], ..Default::default() }
        };
        let start = Instant::now();
        let walked = live.apply_delta(&d);
        let actual = live.networks();
        let elapsed = start.elapsed();
        times.push(elapsed);
        assert_eq!(actual, live.schematic().networks_reference());
        assert!(walked >= 1999, "the touched connected network must be fully revisited");
    }
    times.sort();
    eprintln!("connected 2000-wire sheet: build+networks {build:?}; 30 split/merge deltas p50 {:?}, p95 {:?}, max {:?}", times[15], times[28], times[29]);
    assert!(build < Duration::from_millis(50));
    assert!(times[29] < Duration::from_millis(50));
}
