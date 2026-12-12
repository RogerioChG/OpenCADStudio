//! O esquema como o motor o vê — componentes, fios e escadas lidos do
//! desenho pelo hospedeiro — e o que se deriva dele: redes de fios, números
//! de fio, pontos de derivação em T e a referência de linha de tudo.

use std::collections::HashSet;

use crate::geom::{on_segment, seg_dist, P2};
use crate::ladder::{line_ref, Ladder};
use crate::settings::{Settings, WireMode, WirePlacement};
use crate::symbols::{Contact, Role};

/// Tolerância de conexão em unidades do desenho.
pub const TOL: f64 = 1e-3;

/// Um componente posicionado (uma inserção de símbolo).
#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    /// O identificador da inserção.
    pub key: u64,
    /// Nome do bloco / da biblioteca (`HCR1`, `VPB11`).
    pub symbol: String,
    pub family: String,
    pub role: Role,
    pub contact: Option<Contact>,
    pub passthrough: bool,
    /// `TAG1`, ou, para um filho, a tag do pai em `TAG2`.
    pub tag: String,
    pub at: P2,
    /// Pontos de conexão em coordenadas do desenho.
    pub pins: Vec<P2>,
    /// `TERM01`, `TERM02`, ...
    pub pin_numbers: Vec<String>,
    pub desc: [String; 3],
    pub mfg: String,
    pub cat: String,
    pub loc: String,
    pub inst: String,
    pub rating: String,
    /// Texto atual da referência cruzada: `XREF` de um filho, ou `XREFNO` e
    /// `XREFNC` de um pai, separados por espaço.
    pub xref: String,
    /// Régua de bornes (`TAGSTRIP`) de um borne.
    pub strip: String,
}

impl Component {
    pub fn is_terminal(&self) -> bool {
        self.passthrough
    }

    /// `TAG:PIN`, como os relatórios nomeiam uma ponta de uma conexão.
    pub fn pin_name(&self, pin: usize) -> String {
        let tag = if self.is_terminal() && !self.strip.is_empty() { format!("{}:{}", self.strip, self.pin_numbers.first().cloned().unwrap_or_default()) } else { self.tag.clone() };
        match self.pin_numbers.get(pin).filter(|n| !n.is_empty() && !self.is_terminal()) {
            Some(n) => format!("{tag}:{n}"),
            None => tag,
        }
    }
}

/// Um segmento de fio (uma linha numa camada de fio).
#[derive(Debug, Clone, PartialEq)]
pub struct Wire {
    pub key: u64,
    pub a: P2,
    pub b: P2,
    /// Um trilho da escada, parte das redes de barramento.
    pub rail: bool,
    /// Um número de fio que o usuário fixou (`EL_WIRENO FIX`).
    pub fixed: Option<String>,
    /// O número de fio não fixado desenhado neste fio, se houver: a numeração
    /// apenas de novos fios o mantém e os relatórios o listam até uma renumeração.
    pub label: Option<String>,
    pub layer: String,
}

/// Um conjunto de fios que formam um único potencial, e os pinos de componente nele.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Network {
    pub wires: Vec<usize>,
    /// `(component index, pin index)`.
    pub pins: Vec<(usize, usize)>,
}

/// Tudo o que o motor sabe sobre um desenho.
#[derive(Debug, Clone, Default)]
pub struct Schematic {
    pub settings: Settings,
    pub ladders: Vec<Ladder>,
    pub components: Vec<Component>,
    pub wires: Vec<Wire>,
    /// Ligações de sinal (ponto da seta de origem, ponto da seta de destino): os
    /// fios das duas pontas são uma única rede, então o destino leva o número de
    /// fio da origem (veja [`crate::signals`]).
    pub links: Vec<(P2, P2)>,
}

/// Estrutura de conjuntos disjuntos (union-find) da construção de referência par a par.
#[cfg(test)]
struct Dsu(Vec<usize>);

#[cfg(test)]
impl Dsu {
    fn new(n: usize) -> Dsu {
        Dsu((0..n).collect())
    }
    fn find(&mut self, x: usize) -> usize {
        let mut r = x;
        while self.0[r] != r {
            r = self.0[r];
        }
        let mut c = x;
        while self.0[c] != r {
            let next = self.0[c];
            self.0[c] = r;
            c = next;
        }
        r
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.0[ra.max(rb)] = ra.min(rb);
        }
    }
}

impl Schematic {
    /// A referência de linha de um ponto (nenhuma fora de todas as escadas).
    pub fn line_ref(&self, pt: P2) -> Option<u32> {
        line_ref(&self.ladders, pt)
    }

    /// A referência de linha de um componente: a do seu primeiro pino, senão a
    /// do seu ponto de inserção.
    pub fn component_ref(&self, c: &Component) -> Option<u32> {
        c.pins.iter().chain(std::iter::once(&c.at)).find_map(|q| self.line_ref(*q))
    }

    /// Os fios que um ponto toca (nas pontas ou em qualquer ponto ao longo deles).
    pub fn wires_at(&self, pt: P2) -> Vec<usize> {
        self.wires.iter().enumerate().filter(|(_, w)| on_segment(pt, w.a, w.b, TOL)).map(|(i, _)| i).collect()
    }

    /// As redes de fios: fios unidos ponta-a-fio, mais os pinos de componente
    /// sobre eles. Componentes de passagem (bornes) unem as redes dos seus
    /// dois lados. Os trilhos da escada são redes próprias: um degrau que
    /// termina num trilho não é unido a ele (nem, através dele, a todos os outros
    /// degraus), então os trechos de cada degrau entre componentes são redes separadas.
    ///
    /// As redes vêm na ordem do seu menor índice de fio, cada uma com seus
    /// fios em ordem crescente e seus pinos na ordem dos componentes. Construídas
    /// pelo índice espacial de [`crate::connectivity`]; para acompanhar edições sem
    /// reconstruir, mantenha um [`crate::connectivity::LiveSchematic`].
    pub fn networks(&self) -> Vec<Network> {
        crate::connectivity::Connectivity::build(self).networks(self)
    }

    /// [`Schematic::networks`] testando todo par de fios: a
    /// referência contra a qual as construções indexada e incremental são verificadas.
    #[cfg(test)]
    pub(crate) fn networks_reference(&self) -> Vec<Network> {
        let n = self.wires.len();
        let mut dsu = Dsu::new(n);
        for i in 0..n {
            for j in 0..n {
                if i == j {
                    continue;
                }
                let (wi, wj) = (&self.wires[i], &self.wires[j]);
                if wi.rail != wj.rail {
                    continue;
                }
                if on_segment(wi.a, wj.a, wj.b, TOL) || on_segment(wi.b, wj.a, wj.b, TOL) {
                    dsu.union(i, j);
                }
            }
        }
        let mut pin_wires: Vec<Vec<Vec<usize>>> = Vec::with_capacity(self.components.len());
        for c in &self.components {
            let per_pin: Vec<Vec<usize>> = c.pins.iter().map(|q| self.wires_at(*q)).collect();
            if c.passthrough {
                let all: Vec<usize> = per_pin.iter().flatten().copied().filter(|w| !self.wires[*w].rail).collect();
                for w in all.windows(2) {
                    dsu.union(w[0], w[1]);
                }
            }
            pin_wires.push(per_pin);
        }
        // Setas de sinal: um destino continua a rede da sua origem.
        for (a, b) in &self.links {
            let joined: Vec<usize> = self.wires_at(*a).into_iter().chain(self.wires_at(*b)).filter(|w| !self.wires[*w].rail).collect();
            for w in joined.windows(2) {
                dsu.union(w[0], w[1]);
            }
        }
        let mut roots: Vec<usize> = Vec::new();
        let mut nets: Vec<Network> = Vec::new();
        for w in 0..n {
            let r = dsu.find(w);
            let k = match roots.iter().position(|x| *x == r) {
                Some(k) => k,
                None => {
                    roots.push(r);
                    nets.push(Network::default());
                    roots.len() - 1
                }
            };
            nets[k].wires.push(w);
        }
        for (ci, per_pin) in pin_wires.iter().enumerate() {
            for (pi, ws) in per_pin.iter().enumerate() {
                // Um pino na ponta de um degrau que encontra um trilho pertence ao degrau.
                if let Some(w) = ws.iter().find(|w| !self.wires[**w].rail).or(ws.first()) {
                    let r = dsu.find(*w);
                    if let Some(k) = roots.iter().position(|x| *x == r) {
                        if !nets[k].pins.contains(&(ci, pi)) {
                            nets[k].pins.push((ci, pi));
                        }
                    }
                }
            }
        }
        nets
    }

    /// O ponto a partir do qual uma rede é numerada: a ponta de fio com a menor
    /// referência de linha, depois a mais à esquerda; fora das escadas, a mais acima e à esquerda.
    pub fn anchor(&self, net: &Network) -> (Option<u32>, P2) {
        let mut best: Option<(Option<u32>, P2)> = None;
        for &w in &net.wires {
            let wire = &self.wires[w];
            for q in [wire.a, wire.b] {
                let r = self.line_ref(q);
                let better = match &best {
                    None => true,
                    Some((br, bq)) => match (r, br) {
                        (Some(a), Some(b)) => (a, q.x) < (*b, bq.x),
                        (Some(_), None) => true,
                        (None, Some(_)) => false,
                        (None, None) => (-q.y, q.x) < (-bq.y, bq.x),
                    },
                };
                if better {
                    best = Some((r, q));
                }
            }
        }
        best.unwrap_or((None, P2 { x: 0.0, y: 0.0 }))
    }

    /// Se uma rede recebe número de fio: não é um trilho da escada (um barramento
    /// de alimentação), nem um fio que só toca trilhos sem nenhum pino de componente
    /// (um degrau vazio).
    pub fn numbered(&self, net: &Network) -> bool {
        if net.wires.is_empty() || net.wires.iter().all(|w| self.wires[*w].rail) {
            return false;
        }
        if net.pins.is_empty() {
            let on_rail = |q: P2| self.wires.iter().any(|r| r.rail && on_segment(q, r.a, r.b, TOL));
            if net.wires.iter().any(|w| on_rail(self.wires[*w].a) || on_rail(self.wires[*w].b)) {
                return false;
            }
        }
        true
    }

    /// Um número de fio para cada rede (`None` para uma sem fios, um trilho
    /// ou um degrau vazio; veja [`Schematic::numbered`]): o que dá numerar
    /// todos os fios do zero. Números fixados são mantidos e nunca reutilizados;
    /// números não fixados já desenhados são substituídos.
    pub fn wire_numbers(&self, nets: &[Network]) -> Vec<Option<String>> {
        self.assign_wire_numbers(nets, false)
    }

    /// O número de fio que cada rede tem agora: seu número fixado, senão
    /// o não fixado desenhado nela, senão o número que a numeração apenas de novos fios
    /// lhe dá, nunca um já desenhado em outra rede. É isto que o desenho
    /// mostra e os relatórios listam.
    pub fn current_wire_numbers(&self, nets: &[Network]) -> Vec<Option<String>> {
        self.assign_wire_numbers(nets, true)
    }

    fn assign_wire_numbers(&self, nets: &[Network], keep_drawn: bool) -> Vec<Option<String>> {
        let s = &self.settings;
        let mut taken: HashSet<String> = HashSet::new();
        let mut out: Vec<Option<String>> = vec![None; nets.len()];
        for (k, net) in nets.iter().enumerate() {
            if let Some(f) = net.wires.iter().find_map(|w| self.wires[*w].fixed.clone()) {
                taken.insert(f.to_ascii_uppercase());
                out[k] = Some(f);
            }
        }
        if keep_drawn {
            for (k, net) in nets.iter().enumerate() {
                if out[k].is_some() {
                    continue;
                }
                if let Some(l) = net.wires.iter().find_map(|w| self.wires[*w].label.clone()) {
                    taken.insert(l.to_ascii_uppercase());
                    out[k] = Some(l);
                }
            }
        }
        let mut order: Vec<usize> = (0..nets.len()).filter(|k| out[*k].is_none() && self.numbered(&nets[*k])).collect();
        let anchors: Vec<(Option<u32>, P2)> = nets.iter().map(|n| self.anchor(n)).collect();
        order.sort_by(|a, b| {
            let (ra, pa) = anchors[*a];
            let (rb, pb) = anchors[*b];
            ra.unwrap_or(u32::MAX).cmp(&rb.unwrap_or(u32::MAX)).then((-pa.y).total_cmp(&-pb.y)).then(pa.x.total_cmp(&pb.x))
        });
        let mut counter = s.wire_start;
        for k in order {
            let fmt = |num: &str| s.expand(&s.wire_format, "", num);
            let mut chosen = None;
            if let (WireMode::LineRef, Some(r)) = (s.wire_mode, anchors[k].0) {
                let plain = fmt(&r.to_string());
                if !taken.contains(&plain.to_ascii_uppercase()) {
                    chosen = Some(plain);
                } else {
                    chosen = s.wire_suffixes.iter().map(|x| fmt(&format!("{r}{x}"))).find(|t| !taken.contains(&t.to_ascii_uppercase()));
                }
            }
            let number = chosen.unwrap_or_else(|| loop {
                let t = fmt(&counter.to_string());
                counter += s.wire_increment;
                if !taken.contains(&t.to_ascii_uppercase()) {
                    break t;
                }
            });
            taken.insert(number.to_ascii_uppercase());
            out[k] = Some(number);
        }
        out
    }

    /// Onde o número de uma rede é escrito: no seu fio horizontal mais longo
    /// que não seja trilho, senão no seu fio mais longo. Devolve a posição do texto,
    /// a rotação (graus) e o fio que ele rotula.
    pub fn label_spot(&self, net: &Network) -> Option<(P2, f64, usize)> {
        let len = |w: &Wire| w.a.dist(w.b);
        let horizontal = |w: &Wire| (w.a.y - w.b.y).abs() <= TOL;
        let pick = net
            .wires
            .iter()
            .copied()
            .filter(|w| !self.wires[*w].rail && horizontal(&self.wires[*w]))
            .max_by(|a, b| len(&self.wires[*a]).total_cmp(&len(&self.wires[*b])))
            .or_else(|| net.wires.iter().copied().filter(|w| !self.wires[*w].rail).max_by(|a, b| len(&self.wires[*a]).total_cmp(&len(&self.wires[*b]))))
            .or_else(|| net.wires.first().copied())?;
        let w = &self.wires[pick];
        let mid = P2 { x: (w.a.x + w.b.x) / 2.0, y: (w.a.y + w.b.y) / 2.0 };
        let h = self.settings.text_height;
        let off = match self.settings.wire_placement {
            WirePlacement::Above => h * 0.4,
            WirePlacement::InLine => -h / 2.0,
            WirePlacement::Below => -h * 1.4,
        };
        if horizontal(w) {
            Some((P2 { x: mid.x, y: mid.y + off }, 0.0, pick))
        } else {
            // Um fio vertical mostra seu número na vertical, à sua esquerda.
            Some((P2 { x: mid.x - h * 0.4, y: mid.y }, 90.0, pick))
        }
    }

    /// Pontos onde três ou mais braços de fio se encontram (derivações em T),
    /// onde se desenha um ponto de conexão.
    pub fn tee_points(&self) -> Vec<P2> {
        let mut out: Vec<P2> = Vec::new();
        for w in &self.wires {
            for q in [w.a, w.b] {
                if out.iter().any(|d| d.approx(q, TOL)) {
                    continue;
                }
                let mut arms = 0;
                for o in &self.wires {
                    if o.a.approx(q, TOL) || o.b.approx(q, TOL) {
                        arms += 1;
                    } else if on_segment(q, o.a, o.b, TOL) {
                        arms += 2;
                    }
                }
                if arms >= 3 {
                    out.push(q);
                }
            }
        }
        out
    }

    /// Pontas de fio que não tocam nada: nenhum outro fio, nenhum pino, nenhum trilho.
    pub fn dangling_ends(&self) -> Vec<(usize, P2)> {
        let mut out = Vec::new();
        for (i, w) in self.wires.iter().enumerate() {
            if w.rail {
                continue;
            }
            for q in [w.a, w.b] {
                let wire_hit = self.wires.iter().enumerate().any(|(j, o)| j != i && on_segment(q, o.a, o.b, TOL));
                let pin_hit = self.components.iter().any(|c| c.pins.iter().any(|pp| pp.approx(q, TOL)));
                let link_hit = self.links.iter().any(|(a, b)| a.approx(q, TOL) || b.approx(q, TOL));
                if !wire_hit && !pin_hit && !link_hit {
                    out.push((i, q));
                }
            }
        }
        out
    }

    /// Índice do fio mais próximo de `pt` dentro de `tol`.
    pub fn wire_near(&self, pt: P2, tol: f64) -> Option<usize> {
        self.wires
            .iter()
            .enumerate()
            .map(|(i, w)| (i, seg_dist(pt, w.a, w.b).0))
            .filter(|(_, d)| *d <= tol)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }
}

/// Divide o segmento `a`–`b` em torno do trecho `[p1, p2]` que está sobre ele (um
/// componente inserido sobre um fio): os pedaços que ficam fora do trecho, em
/// ordem a partir de `a`. Pedaços menores que a tolerância são descartados.
pub fn split_around(a: P2, b: P2, p1: P2, p2: P2) -> Vec<(P2, P2)> {
    let (_, t1) = seg_dist(p1, a, b);
    let (_, t2) = seg_dist(p2, a, b);
    let (t1, t2) = if t1 <= t2 { (t1, t2) } else { (t2, t1) };
    let at = |t: f64| P2 { x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t };
    let mut out = Vec::new();
    if at(t1).dist(a) > TOL {
        out.push((a, at(t1)));
    }
    if at(t2).dist(b) > TOL {
        out.push((at(t2), b));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::p;

    fn wire(key: u64, ax: f64, ay: f64, bx: f64, by: f64) -> Wire {
        Wire { key, a: p(ax, ay), b: p(bx, by), rail: false, fixed: None, label: None, layer: "WIRES".into() }
    }

    fn comp(key: u64, tag: &str, pins: [P2; 2], pass: bool) -> Component {
        Component {
            key,
            symbol: "HCR1".into(),
            family: "K".into(),
            role: Role::Parent,
            contact: None,
            passthrough: pass,
            tag: tag.into(),
            at: pins[0],
            pins: pins.to_vec(),
            pin_numbers: vec!["A1".into(), "A2".into()],
            desc: Default::default(),
            mfg: String::new(),
            cat: String::new(),
            loc: String::new(),
            inst: String::new(),
            rating: String::new(),
            xref: String::new(),
            strip: String::new(),
        }
    }

    fn ladder() -> Ladder {
        Ladder { origin: p(0.0, 100.0), width: 100.0, spacing: 10.0, rungs: 5, first_ref: 100, increment: 1, show_refs: true, draw_rungs: false, phases: 1 }
    }

    #[test]
    fn tees_join_and_crossings_do_not() {
        let s = Schematic {
            wires: vec![
                wire(1, 0.0, 100.0, 40.0, 100.0),
                wire(2, 20.0, 100.0, 20.0, 90.0), // derivação em T sobre o fio 1
                wire(3, 10.0, 95.0, 30.0, 95.0),  // cruza o fio 2
            ],
            ..Default::default()
        };
        let nets = s.networks();
        assert_eq!(nets.len(), 2);
        assert_eq!(nets[0].wires, vec![0, 1]);
        assert_eq!(s.tee_points(), vec![p(20.0, 100.0)]);
    }

    #[test]
    fn a_component_separates_and_a_terminal_joins() {
        let mut s = Schematic {
            wires: vec![wire(1, 0.0, 100.0, 40.0, 100.0), wire(2, 50.0, 100.0, 100.0, 100.0)],
            components: vec![comp(9, "K100", [p(40.0, 100.0), p(50.0, 100.0)], false)],
            ladders: vec![ladder()],
            ..Default::default()
        };
        let nets = s.networks();
        assert_eq!(nets.len(), 2);
        assert_eq!(nets[0].pins, vec![(0, 0)]);
        assert_eq!(s.wire_numbers(&nets), vec![Some("100".into()), Some("100A".into())]);
        s.components[0].passthrough = true;
        assert_eq!(s.networks().len(), 1);
    }

    #[test]
    fn sequential_numbers_skip_fixed_ones() {
        let mut s = Schematic {
            wires: vec![wire(1, 0.0, 100.0, 10.0, 100.0), wire(2, 0.0, 90.0, 10.0, 90.0), wire(3, 0.0, 80.0, 10.0, 80.0)],
            ..Default::default()
        };
        s.settings.set("WIRE_MODE", "S").unwrap();
        s.wires[2].fixed = Some("2".into());
        let nets = s.networks();
        assert_eq!(s.wire_numbers(&nets), vec![Some("1".into()), Some("3".into()), Some("2".into())]);
    }

    #[test]
    fn current_numbers_keep_drawn_ones_and_never_reuse_them() {
        let mut s = Schematic {
            wires: vec![wire(1, 0.0, 100.0, 10.0, 100.0), wire(2, 0.0, 90.0, 10.0, 90.0), wire(3, 0.0, 80.0, 10.0, 80.0)],
            ..Default::default()
        };
        s.settings.set("WIRE_MODE", "S").unwrap();
        // A rede mais baixa foi numerada 1 antes de as outras serem desenhadas.
        s.wires[2].label = Some("1".into());
        s.wires[1].fixed = Some("2".into());
        let nets = s.networks();
        assert_eq!(s.current_wire_numbers(&nets), vec![Some("3".into()), Some("2".into()), Some("1".into())]);
        // Numerar do zero substitui o número não fixado e mantém o fixado.
        assert_eq!(s.wire_numbers(&nets), vec![Some("1".into()), Some("2".into()), Some("3".into())]);
    }

    fn rail(key: u64, x: f64) -> Wire {
        Wire { rail: true, ..wire(key, x, 100.0, x, 60.0) }
    }

    #[test]
    fn rails_do_not_join_rungs() {
        // Trilhos em x=0 e x=100; o degrau 100 tem um componente, o degrau 103 está
        // vazio.
        let s = Schematic {
            wires: vec![
                rail(1, 0.0),
                rail(2, 100.0),
                wire(3, 0.0, 70.0, 100.0, 70.0),
                wire(4, 0.0, 100.0, 40.0, 100.0),
                wire(5, 50.0, 100.0, 100.0, 100.0),
            ],
            components: vec![comp(9, "K100", [p(40.0, 100.0), p(50.0, 100.0)], false)],
            ladders: vec![ladder()],
            ..Default::default()
        };
        let nets = s.networks();
        assert_eq!(nets.len(), 5, "{nets:?}");
        let numbers = s.wire_numbers(&nets);
        let of = |w: usize| numbers[nets.iter().position(|n| n.wires.contains(&w)).unwrap()].clone();
        assert_eq!(of(0), None, "a rail");
        assert_eq!(of(1), None, "a rail");
        assert_eq!(of(2), None, "an empty rung");
        assert_eq!(of(3).as_deref(), Some("100"));
        assert_eq!(of(4).as_deref(), Some("100A"));
        // As pontas dos degraus sobre os trilhos estão conectadas; nada fica solto.
        assert!(s.dangling_ends().is_empty());
        let spot = s.label_spot(&nets[nets.iter().position(|n| n.wires.contains(&3)).unwrap()]).unwrap();
        assert_eq!(spot.2, 3);
    }

    #[test]
    fn a_signal_link_joins_two_networks() {
        let mut s = Schematic {
            wires: vec![wire(1, 0.0, 100.0, 40.0, 100.0), wire(2, 0.0, 80.0, 40.0, 80.0)],
            components: vec![comp(9, "K100", [p(0.0, 100.0), p(-10.0, 100.0)], false)],
            ladders: vec![ladder()],
            ..Default::default()
        };
        assert_eq!(s.networks().len(), 2);
        assert_eq!(s.dangling_ends().len(), 3);
        s.links.push((p(40.0, 100.0), p(40.0, 80.0)));
        let nets = s.networks();
        assert_eq!(nets.len(), 1);
        assert_eq!(nets[0].wires, vec![0, 1]);
        // O fio do destino leva o número da origem (linha 100).
        assert_eq!(s.wire_numbers(&nets), vec![Some("100".into())]);
        assert_eq!(s.dangling_ends().len(), 1);
    }

    #[test]
    fn dangling_ends_are_found() {
        let s = Schematic { wires: vec![wire(1, 0.0, 0.0, 10.0, 0.0)], ..Default::default() };
        assert_eq!(s.dangling_ends().len(), 2);
    }

    #[test]
    fn split_a_wire_around_a_symbol() {
        let parts = split_around(p(0.0, 0.0), p(100.0, 0.0), p(40.0, 0.0), p(50.0, 0.0));
        assert_eq!(parts, vec![(p(0.0, 0.0), p(40.0, 0.0)), (p(50.0, 0.0), p(100.0, 0.0))]);
        assert!(split_around(p(0.0, 0.0), p(10.0, 0.0), p(0.0, 0.0), p(10.0, 0.0)).is_empty());
    }
}
