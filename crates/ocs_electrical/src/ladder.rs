//! Escadas: dois trilhos verticais, degraus com espaçamento fixo e um número
//! de referência de linha ao lado de cada degrau (AELADDER). A escada é o que
//! dá a um ponto do esquema sua referência de linha — a base das tags de
//! componente no modo por referência, dos números de fio e das referências cruzadas.

use crate::geom::{p, HAlign, Prim, P2};
use crate::record::Record;
use crate::settings::fmt_num;

/// Uma escada.
#[derive(Debug, Clone, PartialEq)]
pub struct Ladder {
    /// Topo do trilho esquerdo (a extremidade esquerda do primeiro degrau).
    pub origin: P2,
    pub width: f64,
    pub spacing: f64,
    pub rungs: u32,
    pub first_ref: u32,
    pub increment: u32,
    /// Indica se os números de referência dos degraus são exibidos (`false` os oculta).
    pub show_refs: bool,
    /// Linhas de degrau são desenhadas entre os trilhos.
    pub draw_rungs: bool,
    /// 1 ou 3 (3 desenha um barramento trifásico: três trilhos, sem degraus).
    pub phases: u8,
}

impl Ladder {
    /// O y do degrau `i` (a partir de 0).
    pub fn rung_y(&self, i: u32) -> f64 {
        self.origin.y - self.spacing * i as f64
    }

    /// A referência de linha do degrau `i`.
    pub fn rung_ref(&self, i: u32) -> u32 {
        self.first_ref + self.increment * i
    }

    /// A última referência de linha da escada.
    pub fn last_ref(&self) -> u32 {
        self.rung_ref(self.rungs.saturating_sub(1))
    }

    pub fn bottom_y(&self) -> f64 {
        self.rung_y(self.rungs.saturating_sub(1))
    }

    /// O índice do degrau mais próximo de `y`, se `y` estiver dentro da escada.
    pub fn rung_at(&self, pt: P2) -> Option<u32> {
        let margin_x = self.spacing.max(self.width * 0.05);
        if pt.x < self.origin.x - margin_x || pt.x > self.origin.x + self.width + margin_x {
            return None;
        }
        let half = self.spacing / 2.0;
        if pt.y > self.origin.y + half || pt.y < self.bottom_y() - half {
            return None;
        }
        let i = ((self.origin.y - pt.y) / self.spacing).round().max(0.0) as u32;
        Some(i.min(self.rungs.saturating_sub(1)))
    }

    /// A referência de linha em `pt`, se `pt` estiver dentro da escada.
    pub fn line_ref_at(&self, pt: P2) -> Option<u32> {
        self.rung_at(pt).map(|i| self.rung_ref(i))
    }

    /// O y da referência de linha `r`, se a escada a tiver.
    pub fn y_of_ref(&self, r: u32) -> Option<f64> {
        if r < self.first_ref || (r - self.first_ref) % self.increment != 0 {
            return None;
        }
        let i = (r - self.first_ref) / self.increment;
        (i < self.rungs).then(|| self.rung_y(i))
    }

    /// A geometria da escada: trilhos, degraus opcionais, números de referência.
    /// Os trilhos se estendem meio espaçamento além do primeiro e do último degrau.
    pub fn geometry(&self, text_h: f64) -> Vec<(LadderPart, Prim)> {
        let mut out = Vec::new();
        let top = self.origin.y + self.spacing / 2.0;
        let bottom = self.bottom_y() - self.spacing / 2.0;
        let x0 = self.origin.x;
        let x1 = self.origin.x + self.width;
        if self.phases >= 3 {
            for k in 0..3 {
                let x = x0 + k as f64 * self.spacing;
                out.push((LadderPart::Rail, Prim::line(x, top, x, bottom)));
            }
        } else {
            out.push((LadderPart::Rail, Prim::line(x0, top, x0, bottom)));
            out.push((LadderPart::Rail, Prim::line(x1, top, x1, bottom)));
        }
        for i in 0..self.rungs {
            let y = self.rung_y(i);
            if self.draw_rungs && self.phases < 3 {
                out.push((LadderPart::Rung, Prim::line(x0, y, x1, y)));
            }
            if self.show_refs {
                out.push((
                    LadderPart::Reference,
                    Prim::Text {
                        at: p(x0 - text_h * 1.2, y - text_h / 2.0),
                        h: text_h,
                        text: self.rung_ref(i).to_string(),
                        align: HAlign::Right,
                        rot: 0.0,
                    },
                ));
            }
        }
        out
    }

    pub fn to_record(&self, id: &str) -> Record {
        let mut r = Record::new("LADDER", id);
        r.set("X", fmt_num(self.origin.x));
        r.set("Y", fmt_num(self.origin.y));
        r.set("WIDTH", fmt_num(self.width));
        r.set("SPACING", fmt_num(self.spacing));
        r.set("RUNGS", self.rungs.to_string());
        r.set("REF", self.first_ref.to_string());
        r.set("INC", self.increment.to_string());
        r.set("SHOWREFS", if self.show_refs { "1" } else { "0" });
        r.set("DRAWRUNGS", if self.draw_rungs { "1" } else { "0" });
        r.set("PHASES", self.phases.to_string());
        r
    }

    /// Os deslocamentos que levam uma das partes desta escada até `found`
    /// (uma linha ou texto lido do desenho); vazio quando nenhum serve.
    /// Os textos são comparados na altura com que foram encontrados.
    pub fn part_offsets(&self, found: &Prim) -> Vec<P2> {
        PartIndex::new(self).fits(found).into_iter().map(|(o, _)| crate::record::offset_of_key(o)).collect()
    }

    /// Distingue as escadas que compartilham o registro desta escada: a
    /// própria escada e suas cópias. Um COPY simples copia o registro sem
    /// mudanças e move só a geometria, então as partes encontradas (cada uma
    /// com o identificador de sua entidade) são separadas em instâncias, cada uma um
    /// deslocamento a partir de onde o registro posiciona a escada mais uma
    /// parte por slot (trilho, número de referência).
    ///
    /// As instâncias são tomadas uma de cada vez: o deslocamento que serve em
    /// mais slots e, em caso de empate, o formado pelas entidades mais antigas
    /// (os menores identificadores de seus slots, comparados em ordem) — o COPY cria
    /// identificadores novos, então o original vem primeiro. Cada um de seus slots
    /// pega a parte livre de menor identificador que serve nele. Isso resolve partes
    /// que servem em duas instâncias, como o trilho compartilhado de uma
    /// cópia posta exatamente a uma largura de escada, e cópias feitas no lugar.
    ///
    /// `None` para uma parte que nenhuma instância pega (nada da escada serve
    /// nela), e [`PartPlace::ambiguous`] para uma instância em que outro
    /// posicionamento das mesmíssimas entidades serve igualmente bem: quem
    /// chama não deve adivinhar a identidade delas.
    pub fn locate_parts(&self, found: &[(u64, Prim)]) -> Vec<Option<PartPlace>> {
        use std::collections::{BTreeMap, BTreeSet};
        let mut index = PartIndex::new(self);
        let mut fits: Vec<Vec<((i64, i64), usize)>> = found.iter().map(|(_, f)| index.fits(f)).collect();
        // Um componente vertical pode cortar um trilho sem mudar a identidade
        // da escada. Reconhece esse trecho apenas nas posições comprovadas por
        // outras partes completas; um fragmento sozinho não inventa uma origem.
        let offsets: BTreeSet<_> = fits.iter().flatten().map(|(offset, _)| *offset).collect();
        for ((_, prim), places) in found.iter().zip(&mut fits) {
            if places.is_empty() { *places = index.partial_rail_fits(prim, &offsets); }
        }
        let mut place: Vec<Option<PartPlace>> = vec![None; found.len()];
        let mut instance = 0u32;
        loop {
            // Deslocamento → slot → menor identificador livre que serve ali.
            let mut cand: BTreeMap<(i64, i64), BTreeMap<usize, u64>> = BTreeMap::new();
            for (k, f) in fits.iter().enumerate().filter(|(k, _)| place[*k].is_none()) {
                for (o, slot) in f {
                    let h = cand.entry(*o).or_default().entry(*slot).or_insert(u64::MAX);
                    *h = (*h).min(found[k].0);
                }
            }
            let mut ranked: Vec<(std::cmp::Reverse<usize>, Vec<u64>, (i64, i64))> = cand
                .iter()
                .map(|(o, slots)| {
                    let mut oldest: Vec<u64> = slots.values().copied().collect();
                    oldest.sort_unstable();
                    (std::cmp::Reverse(slots.len()), oldest, *o)
                })
                .collect();
            ranked.sort();
            let Some((support, oldest, o)) = ranked.first().cloned() else { break };
            // Dois posicionamentos das mesmíssimas entidades: nada os
            // distingue.
            let ambiguous = ranked.get(1).is_some_and(|(s2, o2, _)| *s2 == support && *o2 == oldest);
            let mut order: Vec<usize> = (0..found.len()).filter(|k| place[*k].is_none()).collect();
            order.sort_by_key(|k| found[*k].0);
            let mut taken: BTreeSet<usize> = BTreeSet::new();
            for k in order {
                if let Some((_, slot)) = fits[k].iter().find(|(ok, slot)| *ok == o && !taken.contains(slot)) {
                    taken.insert(*slot);
                    place[k] = Some(PartPlace { offset: crate::record::offset_of_key(o), instance, ambiguous });
                }
            }
            instance += 1;
        }
        place
    }

    pub fn from_record(r: &Record) -> Option<Ladder> {
        if r.kind != "LADDER" {
            return None;
        }
        let f = |k: &str| r.get(k).and_then(|v| v.parse::<f64>().ok());
        let u = |k: &str| r.get(k).and_then(|v| v.parse::<u32>().ok());
        Some(Ladder {
            origin: p(f("X")?, f("Y")?),
            width: f("WIDTH")?,
            spacing: f("SPACING").filter(|s| *s > 0.0)?,
            rungs: u("RUNGS")?.max(1),
            first_ref: u("REF")?,
            increment: u("INC").unwrap_or(1).max(1),
            show_refs: r.get("SHOWREFS") != Some("0"),
            draw_rungs: r.get("DRAWRUNGS") == Some("1"),
            phases: u("PHASES").unwrap_or(1) as u8,
        })
    }
}

/// A que lugar pertence uma parte de escada encontrada no desenho (veja
/// [`Ladder::locate_parts`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PartPlace {
    /// A partir de onde o registro da parte posiciona a escada.
    pub offset: P2,
    /// A instância da escada, numerada da mais antiga em diante: partes com o
    /// mesmo número são uma escada (cópias no lugar compartilham um deslocamento, não isto).
    pub instance: u32,
    /// Outro deslocamento serve igualmente bem às mesmas entidades (um trilho
    /// isolado restante de uma cópia, sobre um trilho do original).
    pub ambiguous: bool,
}

/// As linhas próprias de uma escada e seus textos de referência por altura
/// (criados uma vez para cada altura encontrada), para casar partes
/// encontradas no desenho. Cada linha e texto é um slot: seu índice na
/// geometria da escada.
struct PartIndex<'a> {
    ladder: &'a Ladder,
    lines: Vec<(usize, P2, P2)>,
    /// Bits da altura do texto → texto → (slot, posição) de cada número de referência.
    texts: std::collections::HashMap<u64, std::collections::HashMap<String, Vec<(usize, P2)>>>,
}

impl<'a> PartIndex<'a> {
    fn new(ladder: &'a Ladder) -> PartIndex<'a> {
        let lines = ladder
            .geometry(1.0)
            .into_iter()
            .enumerate()
            .filter_map(|(k, (_, q))| match q {
                Prim::Line { a, b } => Some((k, a, b)),
                _ => None,
            })
            .collect();
        PartIndex { ladder, lines, texts: Default::default() }
    }

    fn partial_rail_fits(&self, found: &Prim, offsets: &std::collections::BTreeSet<(i64, i64)>) -> Vec<((i64, i64), usize)> {
        let Prim::Line { a, b } = found else { return vec![] };
        let tol = crate::model::TOL;
        if a.dist(*b) <= tol { return vec![]; }
        let mut out = vec![];
        for (slot, (part, prim)) in self.ladder.geometry(1.0).into_iter().enumerate() {
            if part != LadderPart::Rail { continue; }
            let Prim::Line { a: start, b: end } = prim else { continue };
            for offset in offsets {
                let delta = crate::record::offset_of_key(*offset);
                if crate::geom::on_segment(*a, start.add(delta), end.add(delta), tol)
                    && crate::geom::on_segment(*b, start.add(delta), end.add(delta), tol) {
                    out.push((*offset, slot));
                }
            }
        }
        out
    }

    /// Os pares (chave de deslocamento, slot) que servem a `found`.
    fn fits(&mut self, found: &Prim) -> Vec<((i64, i64), usize)> {
        use crate::record::offset_key;
        let tol = crate::model::TOL;
        let mut out = Vec::new();
        match found {
            Prim::Line { a, b } => {
                let d = b.sub(*a);
                for (slot, pa, pb) in &self.lines {
                    let e = pb.sub(*pa);
                    if d.approx(e, tol) {
                        out.push((offset_key(a.sub(*pa)), *slot));
                    } else if d.approx(p(-e.x, -e.y), tol) {
                        out.push((offset_key(a.sub(*pb)), *slot));
                    }
                }
            }
            Prim::Text { at, h, text, .. } => {
                let ladder = self.ladder;
                let by_text = self.texts.entry(h.to_bits()).or_insert_with(|| {
                    let mut m: std::collections::HashMap<String, Vec<(usize, P2)>> = Default::default();
                    for (k, (_, q)) in ladder.geometry(*h).into_iter().enumerate() {
                        if let Prim::Text { at, text, .. } = q {
                            m.entry(text).or_default().push((k, at));
                        }
                    }
                    m
                });
                if let Some(spots) = by_text.get(text) {
                    out.extend(spots.iter().map(|(slot, q)| (offset_key(at.sub(*q)), *slot)));
                }
            }
            _ => {}
        }
        out
    }
}

/// O que uma primitiva de escada é (cada uma vira sua própria entidade).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LadderPart {
    Rail,
    Rung,
    Reference,
}

/// A referência de linha de `pt` considerando todas as `ladders`; `None` fora de qualquer escada.
pub fn line_ref(ladders: &[Ladder], pt: P2) -> Option<u32> {
    ladders.iter().find_map(|l| l.line_ref_at(pt))
}

/// Se as referências de uma nova escada se sobreporiam às de uma escada existente.
pub fn overlapping_refs(ladders: &[Ladder], new: &Ladder) -> Option<u32> {
    let (a0, a1) = (new.first_ref, new.last_ref());
    ladders
        .iter()
        .find(|l| l.first_ref <= a1 && a0 <= l.last_ref())
        .map(|l| l.first_ref.max(a0))
}

/// A primeira referência livre depois de todas as escadas existentes
/// (`fallback` se não houver nenhuma), arredondada para a próxima centena
/// como o padrão de próxima escada do ACADE.
pub fn next_first_ref(ladders: &[Ladder], fallback: u32) -> u32 {
    match ladders.iter().map(|l| l.last_ref()).max() {
        None => fallback,
        Some(last) => (last / 100 + 1) * 100,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortened_rail_is_located_by_the_other_parts_but_never_by_itself() {
        let ladder = ladder();
        let mut parts: Vec<_> = ladder.geometry(2.5).into_iter()
            .filter(|(part, _)| *part != LadderPart::Rung)
            .enumerate().map(|(n, (_, prim))| (n as u64 + 1, prim)).collect();
        let rail = parts.iter_mut().find(|(_, prim)| matches!(prim, Prim::Line { a, .. } if a.x == ladder.origin.x + ladder.width)).unwrap();
        let Prim::Line { a, b } = &mut rail.1 else { unreachable!() };
        b.y = (a.y + b.y) / 2.0;
        let fragment = rail.clone();
        assert!(ladder.locate_parts(&parts).iter().all(|place| place.is_some_and(|p| !p.ambiguous && p.instance == 0)));
        assert!(ladder.locate_parts(&[fragment])[0].is_none(), "um fragmento solto não prova uma posição");
    }

    fn ladder() -> Ladder {
        Ladder {
            origin: p(0.0, 100.0),
            width: 100.0,
            spacing: 10.0,
            rungs: 5,
            first_ref: 100,
            increment: 1,
            show_refs: true,
            draw_rungs: false,
            phases: 1,
        }
    }

    #[test]
    fn line_references() {
        let l = ladder();
        assert_eq!(l.line_ref_at(p(50.0, 100.0)), Some(100));
        assert_eq!(l.line_ref_at(p(50.0, 91.0)), Some(101));
        assert_eq!(l.line_ref_at(p(50.0, 60.0)), Some(104));
        assert_eq!(l.line_ref_at(p(50.0, 40.0)), None);
        assert_eq!(l.line_ref_at(p(500.0, 100.0)), None);
        assert_eq!(l.y_of_ref(103), Some(70.0));
    }

    #[test]
    fn record_round_trip() {
        let l = ladder();
        assert_eq!(Ladder::from_record(&l.to_record("L1")), Some(l));
    }

    #[test]
    fn next_ladder_starts_at_next_hundred() {
        assert_eq!(next_first_ref(&[ladder()], 100), 200);
        assert_eq!(next_first_ref(&[], 100), 100);
        let mut second = ladder();
        second.first_ref = 102;
        assert_eq!(overlapping_refs(&[ladder()], &second), Some(102));
    }
}
