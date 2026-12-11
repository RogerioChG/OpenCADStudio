//! Medições no caminho do aplicativo, sem interface gráfica.
use super::*;
use std::time::{Duration, Instant};

fn sheet(connected: bool) -> (OpenCADStudio, usize, Vec<Handle>) {
    let (mut app, i) = app();
    app.electrical_prepare(i);
    app.el_undo(i, "AEWIRE");
    let entities = (0..2000)
        .map(|n| {
            let mut line = document::entities::Line::from_points(
                v3(if connected {
                    p(n as f64 * 10.0, 0.0)
                } else {
                    p(0.0, n as f64 * 20.0)
                }),
                v3(if connected {
                    p(n as f64 * 10.0 + 10.0, 0.0)
                } else {
                    p(100.0, n as f64 * 20.0)
                }),
            );
            line.common.layer = "WIRES".into();
            EntityType::Line(line)
        })
        .collect();
    let handles = app.el_add(i, entities);
    app.finish_all_pending_history();
    let _ = app.electrical_snapshot(i).networks();
    (app, i, handles)
}

fn stats(label: &str, mut times: Vec<Duration>) {
    times.sort_unstable();
    eprintln!(
        "{label}: n={} min={:?} mediana={:?} p95={:?} max={:?}; perfil={}",
        times.len(),
        times[0],
        times[times.len() / 2],
        times[(times.len() * 95 / 100).min(times.len() - 1)],
        times.last().unwrap(),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        }
    );
}

#[test]
#[ignore]
fn a_component_2000_wires_bench() {
    let (mut app, i, _) = sheet(false);
    let mut times = Vec::new();
    for n in 0..22 {
        let start = Instant::now();
        app.electrical(
            i,
            Request::InsertComponent {
                symbol: "HCR1".into(),
                at: p(40.0, 0.0),
                values: values("TAG1", "K1"),
            },
        );
        app.finish_all_pending_history();
        let elapsed = start.elapsed();
        let snapshot = app.electrical_snapshot(i);
        assert_eq!(
            snapshot.schematic.wires.len(),
            2001,
            "AECOMPONENT precisa quebrar o fio"
        );
        assert_eq!(snapshot.schematic.components.len(), 1);
        assert_eq!(snapshot.networks(), snapshot.schematic.networks());
        if n >= 2 {
            times.push(elapsed);
        }
        let _ = app.update(Message::History(crate::ui::messages::HistoryMsg::Undo));
        assert_eq!(app.electrical_snapshot(i).schematic.wires.len(), 2000);
        let _ = app.electrical_snapshot(i).networks();
    }
    stats(
        "AECOMPONENT + fechar histórico/observador; 2000 fios",
        times,
    );
}

// O comparativo do índice fica separado para permitir executar exatamente o
// mesmo comando na revisão anterior à existência de Connectivity.
#[test]
#[ignore]
fn app_read_full_vs_incremental_2000_bench() {
    index_bench(false);
    index_bench(true);
}

fn index_bench(connected: bool) {
    let (mut app, i, handles) = sheet(connected);
    eprintln!(
        "Geometria: {}",
        if connected {
            "2000 fios conectados"
        } else {
            "2000 redes separadas"
        }
    );
    let mut full = Vec::new();
    let mut incremental = Vec::new();
    for n in 0..32 {
        let mut entity = app.tabs[i]
            .scene
            .session
            .document
            .get_entity(handles[1000])
            .unwrap()
            .clone();
        if let EntityType::Line(line) = &mut entity {
            line.end.y += if n % 2 == 0 { 1.0 } else { -1.0 };
        }
        app.el_undo(i, "MOVE");
        app.el_update(i, entity);
        app.finish_all_pending_history();
        let start = Instant::now();
        let snapshot = drawing::read(&app.tabs[i].scene.session.document);
        let expected = el::connectivity::Connectivity::build(&snapshot.schematic)
            .networks(&snapshot.schematic);
        let elapsed = start.elapsed();
        let start = Instant::now();
        let actual = app.electrical_snapshot(i).networks();
        let inc = start.elapsed();
        assert_eq!(actual, expected);
        if n >= 2 {
            full.push(elapsed);
            incremental.push(inc);
        }
    }
    stats(
        "drawing::read + Connectivity::build + networks; 2000 fios",
        full,
    );
    stats(
        "electrical_snapshot + networks incremental; 2000 fios",
        incremental,
    );
}
