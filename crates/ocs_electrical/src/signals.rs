//! Setas de origem/destino de sinal e barramentos de vários fios (AESOURCE,
//! AEDESTINATION, AEMULTIBUS).
//!
//! Como no AutoCAD Electrical, uma seta de **origem** fica numa ponta de fio de uma
//! rede e setas de **destino** com o mesmo `SIGCODE` ficam em pontas de fio
//! de outras redes: o condutor continua ali e a rede de
//! destino recebe o número de fio da origem. Uma origem pode alimentar
//! vários destinos; um destino se liga a uma única origem. O `XREF` de cada
//! seta indica a referência de linha da(s) sua(s) parceira(s).
//!
//! Os blocos se chamam `HA1S<d>` (origem) e `HA1D<d>` (destino), as
//! famílias `HA?S*` / `HA?D*`, onde `<d>` é o lado de onde vem o fio
//! (`1` direita, `2` cima, `4` esquerda, `8` baixo, como as etiquetas de ponto de conexão).

use crate::geom::{p, seg_dist, HAlign, Prim, P2};
use crate::model::{Schematic, Wire, TOL};
use crate::symbols::{AttrDef, Oriented, SMALL_H, TAG_H};

/// Maior código de sinal que o AutoCAD Electrical aceita.
pub const MAX_CODE: usize = 32;

/// Qual ponta de um sinal uma seta é.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalKind {
    Source,
    Destination,
}

impl SignalKind {
    pub fn title(self) -> &'static str {
        match self {
            SignalKind::Source => "Source",
            SignalKind::Destination => "Destination",
        }
    }
    fn letter(self) -> char {
        match self {
            SignalKind::Source => 'S',
            SignalKind::Destination => 'D',
        }
    }
}

/// O tipo de um bloco de seta de sinal (`HA?S*`, `HA?D*`, também `VA?…`).
pub fn signal_kind(block: &str) -> Option<SignalKind> {
    let c: Vec<char> = block.trim().to_ascii_uppercase().chars().collect();
    if c.len() < 4 || !matches!(c[0], 'H' | 'V') || c[1] != 'A' || !c[2].is_ascii_digit() {
        return None;
    }
    match c[3] {
        'S' => Some(SignalKind::Source),
        'D' => Some(SignalKind::Destination),
        _ => None,
    }
}

/// O dígito de lado do fio em `end`, cuja outra ponta é `other`: o
/// lado da seta de onde vem o fio (`1` direita, `2` cima, `4` esquerda,
/// `8` baixo).
pub fn side_of(end: P2, other: P2) -> u8 {
    let d = other.sub(end);
    if d.x.abs() >= d.y.abs() {
        if d.x <= 0.0 {
            4
        } else {
            1
        }
    } else if d.y > 0.0 {
        2
    } else {
        8
    }
}

/// O nome do bloco de uma seta.
pub fn block_name(kind: SignalKind, side: u8) -> String {
    format!("HA1{}{}", kind.letter(), side)
}

/// Vetor unitário para onde a seta aponta, afastando-se do fio, para um dígito de lado.
fn outward(side: u8) -> P2 {
    match side {
        1 => p(-1.0, 0.0),
        2 => p(0.0, -1.0),
        8 => p(0.0, 1.0),
        _ => p(1.0, 0.0),
    }
}

/// Comprimento da seta, do ponto de conexão até a ponta mais distante.
pub const ARROW_LEN: f64 = 5.5;

/// O contorno da seta para um fio à esquerda, apontando para a direita.
fn base_prims(kind: SignalKind) -> Vec<Prim> {
    let lead = Prim::line(0.0, 0.0, 1.5, 0.0);
    let body = match kind {
        // Aponta para longe do fio: o sinal sai.
        SignalKind::Source => vec![p(1.5, -1.5), p(4.0, -1.5), p(ARROW_LEN, 0.0), p(4.0, 1.5), p(1.5, 1.5)],
        // Aponta para o fio: o sinal chega.
        SignalKind::Destination => vec![p(1.5, 0.0), p(3.0, 1.5), p(ARROW_LEN, 1.5), p(ARROW_LEN, -1.5), p(3.0, -1.5)],
    };
    vec![lead, Prim::Poly { pts: body, filled: false }]
}

/// O bloco de seta para um fio vindo de `side`: geometria e definições de
/// atributo relativas ao ponto de conexão (o ponto de inserção).
pub fn arrow(kind: SignalKind, side: u8) -> Oriented {
    let dir = outward(side);
    let deg = dir.y.atan2(dir.x).to_degrees();
    let prims = base_prims(kind).iter().map(|q| q.transformed(deg, 1.0, p(0.0, 0.0), true)).collect();
    let vis = |tag: &str, at: P2, h: f64, align: HAlign| AttrDef { tag: tag.into(), at, h, align, visible: true, default: String::new() };
    let step = SMALL_H * 1.35;
    let mut attrs = Vec::new();
    if dir.y == 0.0 {
        // Textos além da ponta, descrição acima, número do fio abaixo.
        let x = dir.x * (ARROW_LEN + 1.0);
        let align = if dir.x > 0.0 { HAlign::Left } else { HAlign::Right };
        let mid = dir.x * ARROW_LEN / 2.0;
        attrs.push(vis("SIGCODE", p(x, -TAG_H / 2.0), TAG_H, align));
        attrs.push(vis("XREF", p(x, -TAG_H / 2.0 - step), SMALL_H, align));
        attrs.push(vis("DESC1", p(mid, 2.2), SMALL_H, HAlign::Center));
        attrs.push(vis("WIRENO", p(mid, -2.2 - SMALL_H), SMALL_H, HAlign::Center));
    } else {
        // Textos à direita da seta, na leitura normal.
        let y = dir.y * ARROW_LEN;
        attrs.push(vis("SIGCODE", p(2.5, y - TAG_H / 2.0), TAG_H, HAlign::Left));
        attrs.push(vis("XREF", p(2.5, y - TAG_H / 2.0 - step), SMALL_H, HAlign::Left));
        attrs.push(vis("DESC1", p(2.5, y - TAG_H / 2.0 - 2.0 * step), SMALL_H, HAlign::Left));
        attrs.push(vis("WIRENO", p(-1.0, dir.y * 1.5), SMALL_H, HAlign::Right));
    }
    attrs.push(AttrDef { tag: format!("X{side}TERM01"), at: p(0.0, 0.0), h: SMALL_H * 0.5, align: HAlign::Left, visible: false, default: String::new() });
    Oriented { block: block_name(kind, side), vertical: dir.y != 0.0, prims, pins: [p(0.0, 0.0), p(0.0, 0.0)], attrs }
}

/// Uma seta de sinal lida do desenho.
#[derive(Debug, Clone, PartialEq)]
pub struct Arrow {
    /// O identificador (handle) da inserção.
    pub key: u64,
    pub kind: SignalKind,
    pub code: String,
    /// Ponto de conexão (na ponta do fio).
    pub at: P2,
    pub desc: String,
    pub xref: String,
    pub wireno: String,
}

fn same(a: &str, b: &str) -> bool {
    !a.trim().is_empty() && a.trim().eq_ignore_ascii_case(b.trim())
}

/// A origem a que um destino se liga: a primeira origem do seu código.
pub fn source_of<'a>(arrows: &'a [Arrow], dest: &Arrow) -> Option<&'a Arrow> {
    arrows.iter().find(|a| a.kind == SignalKind::Source && same(&a.code, &dest.code))
}

/// As ligações esquemáticas (ponto de origem, ponto de destino) das setas.
pub fn links(arrows: &[Arrow]) -> Vec<(P2, P2)> {
    arrows
        .iter()
        .filter(|d| d.kind == SignalKind::Destination)
        .filter_map(|d| source_of(arrows, d).map(|s| (s.at, d.at)))
        .collect()
}

/// O texto `XREF` de cada seta, por índice: uma origem lista as
/// referências de linha dos seus destinos (`to 105,112`), um destino a da
/// sua origem (`from 101`). Setas sem par recebem um texto vazio.
pub fn xref_texts(arrows: &[Arrow], s: &Schematic) -> Vec<String> {
    let fmt = |q: P2| match s.line_ref(q) {
        Some(r) => s.settings.xref_format.replace("%N", &r.to_string()).replace("%S", &s.settings.sheet),
        None => "?".into(),
    };
    arrows
        .iter()
        .map(|a| match a.kind {
            SignalKind::Source => {
                let mut dests: Vec<&Arrow> = arrows.iter().filter(|d| d.kind == SignalKind::Destination && same(&d.code, &a.code)).collect();
                dests.sort_by(|x, y| s.line_ref(x.at).unwrap_or(u32::MAX).cmp(&s.line_ref(y.at).unwrap_or(u32::MAX)).then(x.at.x.total_cmp(&y.at.x)));
                if dests.is_empty() {
                    String::new()
                } else {
                    format!("to {}", dests.iter().map(|d| fmt(d.at)).collect::<Vec<_>>().join(","))
                }
            }
            SignalKind::Destination => source_of(arrows, a).map(|src| format!("from {}", fmt(src.at))).unwrap_or_default(),
        })
        .collect()
}

/// O próximo código de sinal livre (`SIG1`, `SIG2`, ...).
pub fn next_code(arrows: &[Arrow]) -> String {
    (1..).map(|n| format!("SIG{n}")).find(|c| !arrows.iter().any(|a| same(&a.code, c))).unwrap_or_default()
}

/// Códigos de origem que nenhum destino usa ainda, na ordem do desenho.
pub fn unmatched_sources(arrows: &[Arrow]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in arrows.iter().filter(|a| a.kind == SignalKind::Source) {
        let used = arrows.iter().any(|d| d.kind == SignalKind::Destination && same(&d.code, &s.code));
        if !used && !s.code.trim().is_empty() && !out.iter().any(|c| same(c, &s.code)) {
            out.push(s.code.trim().to_string());
        }
    }
    out
}

/// Se já existe uma origem com `code`.
pub fn source_exists(arrows: &[Arrow], code: &str) -> bool {
    arrows.iter().any(|a| a.kind == SignalKind::Source && same(&a.code, code))
}

/// A ponta de fio em que entra uma seta escolhida em `q`: a ponta mais próxima do
/// fio mais próximo que não seja trilho, dentro de `tol`, com o dígito do lado de onde
/// vem o fio.
pub fn wire_end(wires: &[Wire], q: P2, tol: f64) -> Option<(P2, u8)> {
    let w = wires
        .iter()
        .filter(|w| !w.rail && w.a.dist(w.b) > TOL)
        .map(|w| (seg_dist(q, w.a, w.b).0, w))
        .filter(|(d, _)| *d <= tol)
        .min_by(|a, b| a.0.total_cmp(&b.0))?
        .1;
    let (end, other) = if q.dist(w.a) <= q.dist(w.b) { (w.a, w.b) } else { (w.b, w.a) };
    Some((end, side_of(end, other)))
}

// ── Barramento de vários fios ────────────────────────────────────────────

/// Os pontos iniciais de um barramento de `n` fios escolhido em `start`, rumo a
/// `toward`: empilhados para baixo quando o barramento corre primeiro na horizontal,
/// para a direita quando corre primeiro para cima ou para baixo.
pub fn bus_starts(start: P2, toward: P2, n: usize, spacing: f64) -> Vec<P2> {
    let d = toward.sub(start);
    (0..n.max(1))
        .map(|k| {
            let o = k as f64 * spacing;
            if d.x.abs() >= d.y.abs() {
                p(start.x, start.y - o)
            } else {
                p(start.x + o, start.y)
            }
        })
        .collect()
}

fn sign(v: f64) -> f64 {
    if v < 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// Um trecho ortogonal de um barramento cujos fios começam em `starts` (empilhados
/// numa linha vertical ou horizontal, fio 0 primeiro) e cujo fio 0 termina em
/// `to`. Cada fio atravessa sua linha de empilhamento e depois vira rumo a `to`;
/// os cantos se aninham para que dois fios nunca se cruzem. Devolve os segmentos e a
/// ponta final de cada fio (os inícios do próximo trecho).
pub fn bus_run(starts: &[P2], to: P2) -> (Vec<(P2, P2)>, Vec<P2>) {
    let Some(&s0) = starts.first() else { return (Vec::new(), Vec::new()) };
    let stacked_vertically = if starts.len() > 1 {
        starts.iter().all(|q| (q.x - s0.x).abs() <= TOL)
    } else {
        let d = to.sub(s0);
        d.x.abs() >= d.y.abs()
    };
    let mut segs = Vec::new();
    let mut ends = Vec::new();
    let push = |a: P2, b: P2, segs: &mut Vec<(P2, P2)>| {
        if a.dist(b) > TOL {
            segs.push((a, b));
        }
    };
    if stacked_vertically {
        // Primeiro na horizontal, depois para cima ou para baixo.
        let sx = sign(to.x - s0.x);
        let straight = (to.y - s0.y).abs() <= TOL;
        let sy = sign(to.y - s0.y);
        for q in starts {
            let off = q.y - s0.y;
            if straight {
                let e = p(to.x, q.y);
                push(*q, e, &mut segs);
                ends.push(e);
            } else {
                let cx = to.x - sx * off * sy;
                let (c, e) = (p(cx, q.y), p(cx, to.y));
                push(*q, c, &mut segs);
                push(c, e, &mut segs);
                ends.push(e);
            }
        }
    } else {
        // Primeiro para cima ou para baixo, depois na horizontal.
        let sy = sign(to.y - s0.y);
        let straight = (to.x - s0.x).abs() <= TOL;
        let sx = sign(to.x - s0.x);
        for q in starts {
            let off = q.x - s0.x;
            if straight {
                let e = p(q.x, to.y);
                push(*q, e, &mut segs);
                ends.push(e);
            } else {
                let cy = to.y - sy * off * sx;
                let (c, e) = (p(q.x, cy), p(to.x, cy));
                push(*q, c, &mut segs);
                push(c, e, &mut segs);
                ends.push(e);
            }
        }
    }
    (segs, ends)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::proper_crossing;
    use crate::ladder::Ladder;

    fn arrow_at(key: u64, kind: SignalKind, code: &str, x: f64, y: f64) -> Arrow {
        Arrow { key, kind, code: code.into(), at: p(x, y), desc: String::new(), xref: String::new(), wireno: String::new() }
    }

    fn wire(key: u64, ax: f64, ay: f64, bx: f64, by: f64) -> Wire {
        Wire { key, a: p(ax, ay), b: p(bx, by), rail: false, fixed: None, label: None, layer: "WIRES".into() }
    }

    #[test]
    fn arrow_names() {
        assert_eq!(signal_kind("HA1S4"), Some(SignalKind::Source));
        assert_eq!(signal_kind("ha2d1"), Some(SignalKind::Destination));
        assert_eq!(signal_kind("HAN1"), None);
        assert_eq!(signal_kind("HCR1"), None);
        assert_eq!(block_name(SignalKind::Destination, 8), "HA1D8");
        assert!(crate::symbols::classify("HA1S4").is_none(), "an arrow is not a component");
    }

    #[test]
    fn arrows_point_away_from_their_wire() {
        // Um fio terminando em (10, 0) vindo da esquerda: a seta se estende à direita.
        let (end, side) = wire_end(&[wire(1, 0.0, 0.0, 10.0, 0.0)], p(9.0, 0.5), 2.0).unwrap();
        assert_eq!((end, side), (p(10.0, 0.0), 4));
        let o = arrow(SignalKind::Source, side);
        assert_eq!(o.block, "HA1S4");
        assert!(o.attrs.iter().any(|a| a.tag == "X4TERM01" && a.at == p(0.0, 0.0)));
        assert!(o.prims.iter().all(|q| match q {
            Prim::Poly { pts, .. } => pts.iter().all(|q| q.x >= 0.0),
            _ => true,
        }));
        // Um fio descendo de cima: a seta se estende para baixo.
        assert_eq!(side_of(p(0.0, 0.0), p(0.0, 20.0)), 2);
        let o = arrow(SignalKind::Destination, 2);
        assert!(o.vertical);
        assert!(o.prims.iter().all(|q| match q {
            Prim::Poly { pts, .. } => pts.iter().all(|q| q.y <= 1e-9),
            _ => true,
        }));
        assert!(wire_end(&[wire(1, 0.0, 0.0, 10.0, 0.0)], p(5.0, 9.0), 2.0).is_none());
    }

    #[test]
    fn sources_link_to_their_destinations() {
        let arrows = vec![
            arrow_at(1, SignalKind::Source, "SIG1", 100.0, 100.0),
            arrow_at(2, SignalKind::Destination, "sig1", 0.0, 80.0),
            arrow_at(3, SignalKind::Destination, "SIG1", 0.0, 60.0),
            arrow_at(4, SignalKind::Source, "SIG2", 100.0, 90.0),
            arrow_at(5, SignalKind::Destination, "SIG9", 0.0, 70.0),
        ];
        assert_eq!(links(&arrows), vec![(p(100.0, 100.0), p(0.0, 80.0)), (p(100.0, 100.0), p(0.0, 60.0))]);
        assert_eq!(unmatched_sources(&arrows), vec!["SIG2".to_string()]);
        assert_eq!(next_code(&arrows), "SIG3");
        assert!(source_exists(&arrows, "sig2"));
        assert!(!source_exists(&arrows, "SIG9"));

        let s = Schematic {
            ladders: vec![Ladder { origin: p(0.0, 100.0), width: 100.0, spacing: 10.0, rungs: 5, first_ref: 100, increment: 1, show_refs: true, draw_rungs: false, phases: 1 }],
            ..Default::default()
        };
        let x = xref_texts(&arrows, &s);
        assert_eq!(x[0], "to 102,104");
        assert_eq!(x[1], "from 100");
        assert_eq!(x[3], "");
        assert_eq!(x[4], "");
    }

    #[test]
    fn a_linked_destination_takes_the_source_number() {
        let mut s = Schematic {
            ladders: vec![Ladder { origin: p(0.0, 100.0), width: 100.0, spacing: 10.0, rungs: 5, first_ref: 100, increment: 1, show_refs: true, draw_rungs: false, phases: 1 }],
            wires: vec![wire(1, 0.0, 100.0, 90.0, 100.0), wire(2, 10.0, 70.0, 90.0, 70.0)],
            ..Default::default()
        };
        let arrows = vec![arrow_at(1, SignalKind::Source, "A", 90.0, 100.0), arrow_at(2, SignalKind::Destination, "A", 10.0, 70.0)];
        s.links = links(&arrows);
        let nets = s.networks();
        assert_eq!(nets.len(), 1);
        assert_eq!(s.wire_numbers(&nets), vec![Some("100".into())]);
    }

    #[test]
    fn a_straight_bus() {
        let starts = bus_starts(p(0.0, 0.0), p(50.0, 2.0), 3, 5.0);
        assert_eq!(starts, vec![p(0.0, 0.0), p(0.0, -5.0), p(0.0, -10.0)]);
        let (segs, ends) = bus_run(&starts, p(50.0, 0.0));
        assert_eq!(segs.len(), 3);
        assert_eq!(ends, vec![p(50.0, 0.0), p(50.0, -5.0), p(50.0, -10.0)]);
        // Início vertical: empilhados para a direita.
        assert_eq!(bus_starts(p(0.0, 0.0), p(1.0, -40.0), 2, 4.0), vec![p(0.0, 0.0), p(4.0, 0.0)]);
    }

    fn no_crossings(segs: &[(P2, P2)]) {
        for (i, a) in segs.iter().enumerate() {
            for b in &segs[i + 1..] {
                assert!(proper_crossing(a.0, a.1, b.0, b.1, 1e-9).is_none(), "{a:?} crosses {b:?}");
            }
        }
    }

    #[test]
    fn bus_corners_nest() {
        let starts = bus_starts(p(0.0, 0.0), p(50.0, 0.0), 3, 5.0);
        for to in [p(50.0, -40.0), p(50.0, 40.0), p(-50.0, -40.0), p(-50.0, 40.0)] {
            let (segs, ends) = bus_run(&starts, to);
            assert_eq!(segs.len(), 6, "{to:?}");
            assert_eq!(ends[0], to);
            no_crossings(&segs);
            // As pontas se empilham na transversal, mantendo o espaçamento.
            assert!((ends[1].y - to.y).abs() < 1e-9 && (ends[1].x - ends[0].x).abs() == 5.0);
            // Seguindo pelo mesmo caminho e depois na transversal, também não cruza nada.
            let (more, _) = bus_run(&ends, p(to.x + 30.0, to.y + 30.0 * to.y.signum()));
            let all: Vec<(P2, P2)> = segs.iter().chain(more.iter()).copied().collect();
            no_crossings(&all);
        }
        // Para baixo e depois à direita: o mais à esquerda (fio 0) vira mais embaixo.
        let starts = bus_starts(p(0.0, 0.0), p(0.0, -50.0), 3, 5.0);
        let (segs, ends) = bus_run(&starts, p(40.0, -50.0));
        no_crossings(&segs);
        assert_eq!(ends, vec![p(40.0, -50.0), p(40.0, -45.0), p(40.0, -40.0)]);
    }
}
