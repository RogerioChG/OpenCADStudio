//! Grava os ícones da faixa de opções da guia Elétrica em `assets/icons/electrical/`.
//! Rode a partir da raiz do workspace: `cargo run -p ocs_electrical --example ribbon_icons`.

use ocs_electrical::geom::{p, HAlign, Prim};
use ocs_electrical::svg::{render, Style};
use ocs_electrical::signals::{arrow, SignalKind};
use ocs_electrical::symbols::find;

fn sym(name: &str) -> Vec<Prim> {
    let (s, v) = find(name).expect(name);
    s.oriented(v).prims
}

fn shift(prims: Vec<Prim>, dx: f64, dy: f64, k: f64) -> Vec<Prim> {
    prims.into_iter().map(|q| q.transformed(0.0, k, p(dx, dy), true)).collect()
}

fn text(x: f64, y: f64, h: f64, t: &str) -> Prim {
    Prim::text(x, y, h, t, HAlign::Center)
}

fn ladder(rungs: usize) -> Vec<Prim> {
    let mut v = vec![Prim::line(0.0, 0.0, 0.0, 14.0), Prim::line(12.0, 0.0, 12.0, 14.0)];
    for i in 0..rungs {
        let y = 12.0 - i as f64 * (10.0 / (rungs.max(2) - 1) as f64);
        v.push(Prim::line(0.0, y, 12.0, y));
    }
    v
}

fn sheet() -> Vec<Prim> {
    vec![Prim::Poly { pts: vec![p(0.0, 0.0), p(10.0, 0.0), p(10.0, 11.0), p(7.5, 14.0), p(0.0, 14.0)], filled: false }]
}

fn rows() -> Vec<Prim> {
    (0..4).map(|i| Prim::line(2.0, 10.5 - i as f64 * 2.5, 8.0, 10.5 - i as f64 * 2.5)).collect()
}

fn pencil(x: f64, y: f64) -> Vec<Prim> {
    vec![Prim::Poly { pts: vec![p(x, y), p(x + 1.2, y + 0.2), p(x + 6.0, y + 5.0), p(x + 5.0, y + 6.0), p(x + 0.2, y + 1.2)], filled: false }]
}

fn cross(x: f64, y: f64, r: f64) -> Vec<Prim> {
    vec![Prim::line(x - r, y - r, x + r, y + r), Prim::line(x - r, y + r, x + r, y - r)]
}

fn main() {
    let out = std::path::Path::new("assets/icons/electrical");
    std::fs::create_dir_all(out).expect("icon folder");
    let style = Style::ribbon();
    let blue = "#4a9eff";
    let icons: Vec<(&str, Vec<Prim>, Vec<Prim>)> = vec![
        ("component", {
            let mut v = Vec::new();
            for (x, y) in [(0.0, 0.0), (8.0, 0.0), (0.0, 8.0)] {
                v.push(Prim::rect(x, y, x + 6.0, y + 6.0));
            }
            v
        }, shift(sym("HCR1"), 8.0, 11.0, 0.6)),
        ("relay", sym("HCR1"), vec![]),
        ("pushbutton", sym("HPB11"), vec![]),
        ("selector", sym("HSS11"), vec![]),
        ("limit", sym("HLS11"), vec![]),
        ("pilot", sym("HLT1"), vec![]),
        ("terminal", vec![Prim::line(0.0, 0.0, 3.0, 0.0), Prim::line(7.0, 0.0, 10.0, 0.0)], vec![Prim::circle(5.0, 0.0, 2.0)]),
        ("edit_component", sym("HCR1"), pencil(5.0, -6.0)),
        ("erase_component", sym("HCR21"), cross(8.0, -3.5, 2.0)),
        ("retag", vec![text(5.0, 3.0, 4.0, "K1")], vec![Prim::line(1.0, 0.0, 9.0, 0.0), Prim::line(7.0, 1.5, 9.0, 0.0), Prim::line(7.0, -1.5, 9.0, 0.0)]),
        ("toggle_nonc", sym("HCR21"), shift(sym("HCR22"), 0.0, -6.0, 1.0)),
        ("xref", sym("HCR1"), vec![text(5.0, -6.0, 3.0, "102,/105")]),
        ("wire", vec![Prim::line(0.0, 10.0, 6.0, 10.0), Prim::line(6.0, 10.0, 6.0, 0.0), Prim::line(6.0, 0.0, 12.0, 0.0)], vec![Prim::circle(0.0, 10.0, 0.8), Prim::circle(12.0, 0.0, 0.8)]),
        ("wireno", vec![Prim::line(0.0, 0.0, 14.0, 0.0)], vec![text(7.0, 1.5, 5.0, "101")]),
        ("edit_wireno", vec![Prim::line(0.0, 0.0, 14.0, 0.0), text(5.0, 1.5, 5.0, "101")], pencil(9.0, 2.0)),
        ("erase_wireno", vec![Prim::line(0.0, 0.0, 14.0, 0.0), text(5.0, 1.5, 5.0, "101")], cross(11.5, 4.0, 2.0)),
        ("ladder", ladder(4), vec![text(-3.0, 10.5, 3.0, "1")]),
        ("rung", ladder(2), vec![Prim::line(0.0, 7.0, 12.0, 7.0)]),
        ("dot_tee", vec![Prim::line(0.0, 6.0, 12.0, 6.0), Prim::line(6.0, 6.0, 6.0, 0.0)], vec![Prim::Poly { pts: (0..12).map(|k| { let a = k as f64 * 30f64.to_radians(); p(6.0 + 1.3 * a.cos(), 6.0 + 1.3 * a.sin()) }).collect(), filled: true }]),
        ("report", sheet(), rows()),
        ("missing_catalog", sheet(), vec![text(5.0, 3.5, 7.0, "?")]),
        ("audit", sheet(), vec![Prim::line(2.0, 7.0, 4.5, 4.0), Prim::line(4.5, 4.0, 9.0, 11.0)]),
        ("properties", sheet(), vec![text(5.0, 3.0, 5.5, "M")]),
        ("wire_numbers_settings", vec![Prim::line(0.0, 0.0, 14.0, 0.0)], vec![text(7.0, 1.5, 5.0, "#")]),
        ("signal_source", vec![Prim::line(0.0, 0.0, 6.0, 0.0)], shift(arrow(SignalKind::Source, 4).prims, 6.0, 0.0, 1.0)),
        ("signal_destination", vec![Prim::line(0.0, 0.0, 6.0, 0.0)], shift(arrow(SignalKind::Destination, 4).prims, 6.0, 0.0, 1.0)),
        ("update_signals", shift(arrow(SignalKind::Source, 4).prims, 0.0, 9.0, 1.0), vec![Prim::arc(5.0, 1.0, 3.0, 30.0, 330.0), Prim::line(7.6, 2.5, 7.6, 4.2), Prim::line(7.6, 2.5, 9.2, 2.5)]),
        ("multibus", (0..3).flat_map(|k| { let o = k as f64 * 3.0; [Prim::line(0.0, 12.0 - o, 12.0 - o, 12.0 - o), Prim::line(12.0 - o, 12.0 - o, 12.0 - o, 0.0)] }).collect(), vec![]),
    ];
    for (name, base, accent) in icons {
        let svg = render(&base, &accent, blue, &style);
        std::fs::write(out.join(format!("{name}.svg")), svg).expect("write icon");
    }
    println!("icons written to {}", out.display());
}
