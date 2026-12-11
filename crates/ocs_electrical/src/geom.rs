//! Primitivas 2D sem codec com que o motor desenha. O hospedeiro transforma cada
//! [`Prim`] numa entidade do desenho; o motor só raciocina sobre elas.

/// Um ponto 2D.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct P2 {
    pub x: f64,
    pub y: f64,
}

/// Construtor abreviado.
pub const fn p(x: f64, y: f64) -> P2 {
    P2 { x, y }
}

impl P2 {
    pub fn add(self, o: P2) -> P2 {
        p(self.x + o.x, self.y + o.y)
    }
    pub fn sub(self, o: P2) -> P2 {
        p(self.x - o.x, self.y - o.y)
    }
    pub fn scale(self, s: f64) -> P2 {
        p(self.x * s, self.y * s)
    }
    pub fn dist(self, o: P2) -> f64 {
        (self.x - o.x).hypot(self.y - o.y)
    }
    /// Gira em torno da origem por `deg` graus no sentido anti-horário.
    pub fn rot(self, deg: f64) -> P2 {
        // Quartos de volta exatos mantêm as coordenadas livres de ruído de ponto flutuante.
        match normalize_deg(deg) as i64 {
            0 if deg.fract() == 0.0 => self,
            90 if deg.fract() == 0.0 => p(-self.y, self.x),
            180 if deg.fract() == 0.0 => p(-self.x, -self.y),
            270 if deg.fract() == 0.0 => p(self.y, -self.x),
            _ => {
                let (s, c) = deg.to_radians().sin_cos();
                p(self.x * c - self.y * s, self.x * s + self.y * c)
            }
        }
    }
    pub fn approx(self, o: P2, tol: f64) -> bool {
        self.dist(o) <= tol
    }
}

/// `deg` em `[0, 360)`.
pub fn normalize_deg(deg: f64) -> f64 {
    let d = deg % 360.0;
    if d < 0.0 {
        d + 360.0
    } else {
        d
    }
}

/// Justificação horizontal de texto.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

/// Uma primitiva de símbolo, escada ou anotação.
#[derive(Debug, Clone, PartialEq)]
pub enum Prim {
    Line { a: P2, b: P2 },
    Circle { c: P2, r: f64 },
    /// Sentido anti-horário de `start` até `end` graus.
    Arc { c: P2, r: f64, start: f64, end: f64 },
    /// Um polígono fechado.
    Poly { pts: Vec<P2>, filled: bool },
    Text { at: P2, h: f64, text: String, align: HAlign, rot: f64 },
}

impl Prim {
    pub fn line(ax: f64, ay: f64, bx: f64, by: f64) -> Prim {
        Prim::Line { a: p(ax, ay), b: p(bx, by) }
    }
    pub fn circle(cx: f64, cy: f64, r: f64) -> Prim {
        Prim::Circle { c: p(cx, cy), r }
    }
    pub fn arc(cx: f64, cy: f64, r: f64, start: f64, end: f64) -> Prim {
        Prim::Arc { c: p(cx, cy), r, start, end }
    }
    pub fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Prim {
        Prim::Poly { pts: vec![p(x0, y0), p(x1, y0), p(x1, y1), p(x0, y1)], filled: false }
    }
    pub fn text(x: f64, y: f64, h: f64, text: impl Into<String>, align: HAlign) -> Prim {
        Prim::Text { at: p(x, y), h, text: text.into(), align, rot: 0.0 }
    }

    /// A primitiva girada `deg` em torno da origem, escalada por `s` e depois
    /// deslocada por `by`. Os textos continuam lidos da esquerda para a direita quando `upright`.
    pub fn transformed(&self, deg: f64, s: f64, by: P2, upright: bool) -> Prim {
        let t = |q: P2| q.rot(deg).scale(s).add(by);
        match self {
            Prim::Line { a, b } => Prim::Line { a: t(*a), b: t(*b) },
            Prim::Circle { c, r } => Prim::Circle { c: t(*c), r: r * s },
            Prim::Arc { c, r, start, end } => Prim::Arc {
                c: t(*c),
                r: r * s,
                start: normalize_deg(start + deg),
                end: normalize_deg(end + deg),
            },
            Prim::Poly { pts, filled } => Prim::Poly { pts: pts.iter().map(|q| t(*q)).collect(), filled: *filled },
            Prim::Text { at, h, text, align, rot } => Prim::Text {
                at: t(*at),
                h: h * s,
                text: text.clone(),
                align: *align,
                rot: if upright { *rot } else { normalize_deg(rot + deg) },
            },
        }
    }
}

/// Distância de `q` ao segmento `a`–`b`, e o parâmetro no segmento do
/// ponto mais próximo (0 em `a`, 1 em `b`).
pub fn seg_dist(q: P2, a: P2, b: P2) -> (f64, f64) {
    let d = b.sub(a);
    let len2 = d.x * d.x + d.y * d.y;
    if len2 <= f64::EPSILON {
        return (q.dist(a), 0.0);
    }
    let t = (((q.x - a.x) * d.x + (q.y - a.y) * d.y) / len2).clamp(0.0, 1.0);
    (q.dist(a.add(d.scale(t))), t)
}

/// Se `q` está sobre o segmento `a`–`b` dentro de `tol`, extremidades incluídas.
pub fn on_segment(q: P2, a: P2, b: P2, tol: f64) -> bool {
    seg_dist(q, a, b).0 <= tol
}

/// Ponto de cruzamento próprio de dois segmentos (fora das extremidades de ambos).
pub fn proper_crossing(a: P2, b: P2, c: P2, d: P2, tol: f64) -> Option<P2> {
    let r = b.sub(a);
    let s = d.sub(c);
    let den = r.x * s.y - r.y * s.x;
    if den.abs() < 1e-12 {
        return None;
    }
    let qp = c.sub(a);
    let t = (qp.x * s.y - qp.y * s.x) / den;
    let u = (qp.x * r.y - qp.y * r.x) / den;
    let lr = (r.x * r.x + r.y * r.y).sqrt();
    let ls = (s.x * s.x + s.y * s.y).sqrt();
    let (et, eu) = (tol / lr.max(1e-12), tol / ls.max(1e-12));
    if t > et && t < 1.0 - et && u > eu && u < 1.0 - eu {
        Some(a.add(r.scale(t)))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarter_turns_are_exact() {
        assert_eq!(p(10.0, 0.0).rot(-90.0), p(0.0, -10.0));
        assert_eq!(p(10.0, 0.0).rot(90.0), p(0.0, 10.0));
        assert_eq!(p(1.0, 2.0).rot(180.0), p(-1.0, -2.0));
    }

    #[test]
    fn crossing_excludes_tees() {
        let x = proper_crossing(p(0.0, 0.0), p(10.0, 0.0), p(5.0, -5.0), p(5.0, 5.0), 1e-6);
        assert_eq!(x, Some(p(5.0, 0.0)));
        // Uma derivação em T: o segundo segmento termina sobre o primeiro.
        assert!(proper_crossing(p(0.0, 0.0), p(10.0, 0.0), p(5.0, 0.0), p(5.0, 5.0), 1e-6).is_none());
    }

    #[test]
    fn segment_distance() {
        assert!(on_segment(p(5.0, 0.0), p(0.0, 0.0), p(10.0, 0.0), 1e-9));
        assert!(!on_segment(p(5.0, 0.1), p(0.0, 0.0), p(10.0, 0.0), 1e-3));
    }
}
