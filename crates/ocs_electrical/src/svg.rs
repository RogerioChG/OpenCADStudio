//! Primitivas renderizadas como SVG: as prévias de símbolos no menu de ícones e os
//! ícones da faixa de opções da guia Elétrica são desenhados a partir da própria geometria da biblioteca.

use std::fmt::Write as _;

use crate::geom::{HAlign, Prim};

/// Limites de `prims` como `(min_x, min_y, max_x, max_y)`.
pub fn bounds(prims: &[Prim]) -> Option<(f64, f64, f64, f64)> {
    let mut b: Option<(f64, f64, f64, f64)> = None;
    let mut add = |x: f64, y: f64| {
        b = Some(match b {
            None => (x, y, x, y),
            Some((a, c, d, e)) => (a.min(x), c.min(y), d.max(x), e.max(y)),
        })
    };
    for q in prims {
        match q {
            Prim::Line { a, b } => {
                add(a.x, a.y);
                add(b.x, b.y);
            }
            Prim::Circle { c, r } | Prim::Arc { c, r, .. } => {
                add(c.x - r, c.y - r);
                add(c.x + r, c.y + r);
            }
            Prim::Poly { pts, .. } => pts.iter().for_each(|p| add(p.x, p.y)),
            Prim::Text { at, h, text, .. } => {
                let w = h * 0.7 * text.chars().count() as f64;
                add(at.x - w / 2.0, at.y);
                add(at.x + w / 2.0, at.y + h);
            }
        }
    }
    b
}

/// Estilo de uma renderização.
#[derive(Debug, Clone)]
pub struct Style {
    /// Tamanho de saída em pixels (quadrado).
    pub size: f64,
    pub stroke: String,
    pub stroke_width: f64,
    /// Ladrilho arredondado atrás do desenho, se houver.
    pub background: Option<String>,
    /// Fração do tamanho mantida livre em volta do desenho.
    pub margin: f64,
}

impl Style {
    /// Um ladrilho branco com traços pretos, legível em qualquer tema (menu de ícones).
    pub fn tile(size: f64) -> Style {
        Style { size, stroke: "#111111".into(), stroke_width: 1.6, background: Some("#ffffff".into()), margin: 0.12 }
    }
    /// O estilo de ícone de 16 px da faixa de opções.
    pub fn ribbon() -> Style {
        Style { size: 16.0, stroke: "#ffffff".into(), stroke_width: 1.0, background: None, margin: 0.06 }
    }
}

/// `prims` como um documento SVG completo, ajustado num quadrado de `style.size`.
/// As primitivas `accent` (desenhadas depois) recebem `accent_color`.
pub fn render(prims: &[Prim], accent: &[Prim], accent_color: &str, style: &Style) -> String {
    let all: Vec<Prim> = prims.iter().chain(accent.iter()).cloned().collect();
    let (x0, y0, x1, y1) = bounds(&all).unwrap_or((0.0, 0.0, 1.0, 1.0));
    let (w, h) = ((x1 - x0).max(1e-6), (y1 - y0).max(1e-6));
    let inner = style.size * (1.0 - 2.0 * style.margin);
    let k = inner / w.max(h);
    let ox = (style.size - w * k) / 2.0;
    let oy = (style.size - h * k) / 2.0;
    // No SVG, y cresce para baixo.
    let tx = |x: f64| ox + (x - x0) * k;
    let ty = |y: f64| oy + (y1 - y) * k;
    let s = style.size;
    let mut out = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{s}" height="{s}" viewBox="0 0 {s} {s}" stroke-linecap="round" stroke-linejoin="round">"#
    );
    if let Some(bg) = &style.background {
        let _ = write!(out, r##"<rect x="0.5" y="0.5" width="{}" height="{}" rx="{}" fill="{bg}" stroke="#c8c8c8"/>"##, s - 1.0, s - 1.0, s * 0.08);
    }
    // Toda forma é um <path>: o ajuste de ícones do app (encaixe nos pixels em
    // cada escala de tela) só lê paths.
    let sw = style.stroke_width;
    let draw = |out: &mut String, list: &[Prim], color: &str| {
        for q in list {
            match q {
                Prim::Line { a, b } => {
                    let _ = write!(out, r#"<path d="M{:.2} {:.2}L{:.2} {:.2}" fill="none" stroke="{color}" stroke-width="{sw}"/>"#, tx(a.x), ty(a.y), tx(b.x), ty(b.y));
                }
                Prim::Circle { c, r } => {
                    let (cx, cy, rr) = (tx(c.x), ty(c.y), r * k);
                    let _ = write!(
                        out,
                        r#"<path d="M{:.2} {cy:.2}A{rr:.2} {rr:.2} 0 1 1 {:.2} {cy:.2}A{rr:.2} {rr:.2} 0 1 1 {:.2} {cy:.2}Z" fill="none" stroke="{color}" stroke-width="{sw}"/>"#,
                        cx + rr,
                        cx - rr,
                        cx + rr
                    );
                }
                Prim::Arc { c, r, start, end } => {
                    let (sa, ea) = (start.to_radians(), end.to_radians());
                    let (sx, sy) = (c.x + r * sa.cos(), c.y + r * sa.sin());
                    let (ex, ey) = (c.x + r * ea.cos(), c.y + r * ea.sin());
                    let sweep = (end - start).rem_euclid(360.0);
                    let large = if sweep > 180.0 { 1 } else { 0 };
                    // Anti-horário no espaço do desenho é horário na tela (sweep-flag 0).
                    let _ = write!(
                        out,
                        r#"<path d="M{:.2} {:.2}A{:.2} {:.2} 0 {large} 0 {:.2} {:.2}" fill="none" stroke="{color}" stroke-width="{sw}"/>"#,
                        tx(sx),
                        ty(sy),
                        r * k,
                        r * k,
                        tx(ex),
                        ty(ey),
                    );
                }
                Prim::Poly { pts, filled } => {
                    let d: Vec<String> = pts.iter().enumerate().map(|(i, p)| format!("{}{:.2} {:.2}", if i == 0 { "M" } else { "L" }, tx(p.x), ty(p.y))).collect();
                    if *filled {
                        let _ = write!(out, r#"<path d="{}Z" fill="{color}"/>"#, d.join(""));
                    } else {
                        let _ = write!(out, r#"<path d="{}Z" fill="none" stroke="{color}" stroke-width="{sw}"/>"#, d.join(""));
                    }
                }
                // Texto só nos ladrilhos (o menu de ícones): os ícones só contêm paths.
                Prim::Text { at, h, text, align, .. } if style.background.is_some() => {
                    let anchor = match align {
                        HAlign::Left => "start",
                        HAlign::Center => "middle",
                        HAlign::Right => "end",
                    };
                    let esc = text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
                    let _ = write!(
                        out,
                        r#"<text x="{:.2}" y="{:.2}" font-family="sans-serif" font-size="{:.2}" text-anchor="{anchor}" fill="{color}">{esc}</text>"#,
                        tx(at.x),
                        ty(at.y),
                        h * k * 1.3
                    );
                }
                // Os ícones desenham texto como traços de uma pequena fonte embutida.
                Prim::Text { at, h, text, align, .. } => {
                    let adv = h * 0.85;
                    let width = adv * text.chars().count() as f64 - h * 0.25;
                    let x0 = match align {
                        HAlign::Left => at.x,
                        HAlign::Center => at.x - width / 2.0,
                        HAlign::Right => at.x - width,
                    };
                    let u = h / 6.0;
                    for (n, ch) in text.chars().enumerate() {
                        let gx = x0 + adv * n as f64;
                        for stroke in glyph(ch) {
                            let d: String = stroke
                                .iter()
                                .enumerate()
                                .map(|(i, (x, y))| format!("{}{:.2} {:.2}", if i == 0 { "M" } else { "L" }, tx(gx + x * u), ty(at.y + y * u)))
                                .collect();
                            let _ = write!(out, r#"<path d="{d}" fill="none" stroke="{color}" stroke-width="{sw}"/>"#);
                        }
                    }
                }
            }
        }
    };
    draw(&mut out, prims, &style.stroke);
    draw(&mut out, accent, accent_color);
    out.push_str("</svg>");
    out
}

/// Traços de um caractere numa grade de 4 × 6 (y para cima, linha de base 0): a pequena
/// fonte com que os ícones desenham seu texto. Caracteres desconhecidos não desenham nada.
fn glyph(c: char) -> &'static [&'static [(f64, f64)]] {
    match c.to_ascii_uppercase() {
        '0' => &[&[(0.0, 0.0), (4.0, 0.0), (4.0, 6.0), (0.0, 6.0), (0.0, 0.0)]],
        '1' => &[&[(1.0, 5.0), (2.0, 6.0), (2.0, 0.0)], &[(1.0, 0.0), (3.0, 0.0)]],
        '2' => &[&[(0.0, 6.0), (4.0, 6.0), (4.0, 3.0), (0.0, 3.0), (0.0, 0.0), (4.0, 0.0)]],
        '3' => &[&[(0.0, 6.0), (4.0, 6.0), (4.0, 0.0), (0.0, 0.0)], &[(1.0, 3.0), (4.0, 3.0)]],
        '4' => &[&[(0.0, 6.0), (0.0, 3.0), (4.0, 3.0)], &[(3.0, 6.0), (3.0, 0.0)]],
        '5' => &[&[(4.0, 6.0), (0.0, 6.0), (0.0, 3.0), (4.0, 3.0), (4.0, 0.0), (0.0, 0.0)]],
        '6' => &[&[(4.0, 6.0), (0.0, 6.0), (0.0, 0.0), (4.0, 0.0), (4.0, 3.0), (0.0, 3.0)]],
        '7' => &[&[(0.0, 6.0), (4.0, 6.0), (1.5, 0.0)]],
        '8' => &[&[(0.0, 0.0), (4.0, 0.0), (4.0, 6.0), (0.0, 6.0), (0.0, 0.0)], &[(0.0, 3.0), (4.0, 3.0)]],
        '9' => &[&[(0.0, 0.0), (4.0, 0.0), (4.0, 6.0), (0.0, 6.0), (0.0, 3.0), (4.0, 3.0)]],
        'A' => &[&[(0.0, 0.0), (0.0, 4.0), (2.0, 6.0), (4.0, 4.0), (4.0, 0.0)], &[(0.0, 2.5), (4.0, 2.5)]],
        'B' => &[&[(0.0, 0.0), (0.0, 6.0), (3.0, 6.0), (4.0, 5.0), (3.0, 3.0), (0.0, 3.0)], &[(3.0, 3.0), (4.0, 1.5), (3.0, 0.0), (0.0, 0.0)]],
        'C' => &[&[(4.0, 6.0), (0.0, 6.0), (0.0, 0.0), (4.0, 0.0)]],
        'D' => &[&[(0.0, 0.0), (0.0, 6.0), (2.5, 6.0), (4.0, 4.5), (4.0, 1.5), (2.5, 0.0), (0.0, 0.0)]],
        'E' => &[&[(4.0, 6.0), (0.0, 6.0), (0.0, 0.0), (4.0, 0.0)], &[(0.0, 3.0), (3.0, 3.0)]],
        'F' => &[&[(4.0, 6.0), (0.0, 6.0), (0.0, 0.0)], &[(0.0, 3.0), (3.0, 3.0)]],
        'H' => &[&[(0.0, 0.0), (0.0, 6.0)], &[(4.0, 0.0), (4.0, 6.0)], &[(0.0, 3.0), (4.0, 3.0)]],
        'I' => &[&[(2.0, 0.0), (2.0, 6.0)], &[(1.0, 0.0), (3.0, 0.0)], &[(1.0, 6.0), (3.0, 6.0)]],
        'K' => &[&[(0.0, 0.0), (0.0, 6.0)], &[(4.0, 6.0), (0.0, 2.5)], &[(1.5, 3.5), (4.0, 0.0)]],
        'L' => &[&[(0.0, 6.0), (0.0, 0.0), (4.0, 0.0)]],
        'M' => &[&[(0.0, 0.0), (0.0, 6.0), (2.0, 3.0), (4.0, 6.0), (4.0, 0.0)]],
        'N' => &[&[(0.0, 0.0), (0.0, 6.0), (4.0, 0.0), (4.0, 6.0)]],
        'O' => &[&[(0.0, 0.0), (4.0, 0.0), (4.0, 6.0), (0.0, 6.0), (0.0, 0.0)]],
        'P' => &[&[(0.0, 0.0), (0.0, 6.0), (4.0, 6.0), (4.0, 3.0), (0.0, 3.0)]],
        'R' => &[&[(0.0, 0.0), (0.0, 6.0), (4.0, 6.0), (4.0, 3.0), (0.0, 3.0), (4.0, 0.0)]],
        'S' => &[&[(4.0, 6.0), (0.0, 6.0), (0.0, 3.0), (4.0, 3.0), (4.0, 0.0), (0.0, 0.0)]],
        'T' => &[&[(0.0, 6.0), (4.0, 6.0)], &[(2.0, 6.0), (2.0, 0.0)]],
        'U' => &[&[(0.0, 6.0), (0.0, 0.0), (4.0, 0.0), (4.0, 6.0)]],
        'V' => &[&[(0.0, 6.0), (2.0, 0.0), (4.0, 6.0)]],
        'W' => &[&[(0.0, 6.0), (1.0, 0.0), (2.0, 3.0), (3.0, 0.0), (4.0, 6.0)]],
        'X' => &[&[(0.0, 0.0), (4.0, 6.0)], &[(0.0, 6.0), (4.0, 0.0)]],
        'Y' => &[&[(0.0, 6.0), (2.0, 3.0), (4.0, 6.0)], &[(2.0, 3.0), (2.0, 0.0)]],
        'Z' => &[&[(0.0, 6.0), (4.0, 6.0), (0.0, 0.0), (4.0, 0.0)]],
        '?' => &[&[(0.0, 5.0), (1.0, 6.0), (4.0, 6.0), (4.0, 3.5), (2.0, 2.5), (2.0, 1.5)], &[(2.0, 0.3), (2.0, 0.0)]],
        '#' => &[&[(1.3, 0.0), (1.3, 6.0)], &[(2.7, 0.0), (2.7, 6.0)], &[(0.0, 2.0), (4.0, 2.0)], &[(0.0, 4.0), (4.0, 4.0)]],
        '/' => &[&[(0.0, 0.0), (4.0, 6.0)]],
        ',' => &[&[(2.0, 0.8), (1.5, -1.0)]],
        '-' => &[&[(0.5, 3.0), (3.5, 3.0)]],
        '+' => &[&[(0.5, 3.0), (3.5, 3.0)], &[(2.0, 1.5), (2.0, 4.5)]],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_a_symbol() {
        let (s, _) = crate::symbols::find("HCR1").unwrap();
        let svg = render(&s.oriented(false).prims, &[], "#4a9eff", &Style::tile(64.0));
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("<path"));
        assert!(!svg.contains("<polygon") && !svg.contains("<line") && !svg.contains("<circle"));
        assert!(svg.ends_with("</svg>"));
    }

    #[test]
    fn icon_text_is_drawn_as_paths() {
        let svg = render(&[Prim::text(0.0, 0.0, 5.0, "101", HAlign::Center)], &[], "#fff", &Style::ribbon());
        assert!(!svg.contains("<text"));
        assert!(svg.matches("<path").count() >= 3);
    }
}
