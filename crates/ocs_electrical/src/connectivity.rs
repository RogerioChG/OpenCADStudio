//! Conectividade dos fios com um índice espacial, construído uma vez e depois
//! mantido atualizado por deltas.
//!
//! [`Connectivity`] indexa fios, pontas de fio, pinos de componente e pontos de
//! ligação de sinal em grades uniformes, de modo que achar o que toca um ponto
//! custa poucas células em vez de uma passada por todos os fios. Ele guarda as
//! junções diretas fio a fio e um rótulo de rede por fio. [`LiveSchematic`] possui
//! um [`Schematic`] junto com sua conectividade e aplica um [`Delta`]
//! (fios e componentes adicionados, modificados ou removidos; ligações de sinal
//! substituídas): só as redes que o delta toca são percorridas de novo; todos os
//! outros fios mantêm seu rótulo.
//!
//! As redes produzidas são exatamente as de [`Schematic::networks`]: as mesmas
//! regras de junção (pontas de fio sobre fios do mesmo tipo de trilho, componentes
//! de passagem, ligações de sinal), a mesma ordem (pelo menor índice de fio) e
//! a mesma atribuição de pinos.

use std::collections::{HashMap, HashSet};

use crate::geom::{on_segment, P2};
use crate::model::{Component, Network, Schematic, Wire, TOL};

#[cfg(test)]
mod f0_review_tests;

/// Uma grade uniforme de itens, cada um com uma caixa alinhada aos eixos. Itens cuja
/// caixa cobriria células demais vão para uma lista de transbordo, consultada sempre.
#[derive(Debug, Clone)]
struct Grid<T> {
    cell: f64,
    cells: HashMap<(i64, i64), Vec<T>>,
    big: Vec<T>,
}

/// Máximo de células que um item pode cobrir antes de ir para a lista de transbordo.
const MAX_CELLS: i64 = 4096;

impl<T: Copy + PartialEq> Grid<T> {
    fn new(cell: f64) -> Grid<T> {
        Grid { cell, cells: HashMap::new(), big: Vec::new() }
    }

    /// O intervalo de células da caixa em torno de `a`–`b`, aumentada pela tolerância;
    /// `None` quando é grande demais para a grade (ou não finita).
    fn range(&self, a: P2, b: P2) -> Option<(i64, i64, i64, i64)> {
        let f = |v: f64| (v / self.cell).floor();
        let (x0, x1) = (f(a.x.min(b.x) - TOL), f(a.x.max(b.x) + TOL));
        let (y0, y1) = (f(a.y.min(b.y) - TOL), f(a.y.max(b.y) + TOL));
        if ![x0, x1, y0, y1].iter().all(|v| v.is_finite() && v.abs() < 1e15) {
            return None;
        }
        let (x0, x1, y0, y1) = (x0 as i64, x1 as i64, y0 as i64, y1 as i64);
        ((x1 - x0 + 1).saturating_mul(y1 - y0 + 1) <= MAX_CELLS).then_some((x0, x1, y0, y1))
    }

    fn insert(&mut self, item: T, a: P2, b: P2) {
        match self.range(a, b) {
            Some((x0, x1, y0, y1)) => {
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        self.cells.entry((x, y)).or_default().push(item);
                    }
                }
            }
            None => self.big.push(item),
        }
    }

    fn remove(&mut self, item: T, a: P2, b: P2) {
        match self.range(a, b) {
            Some((x0, x1, y0, y1)) => {
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        if let Some(v) = self.cells.get_mut(&(x, y)) {
                            v.retain(|i| *i != item);
                            if v.is_empty() {
                                self.cells.remove(&(x, y));
                            }
                        }
                    }
                }
            }
            None => self.big.retain(|i| *i != item),
        }
    }

    /// Todo item cujas células encontram a caixa em torno de `a`–`b` (com repetições).
    fn query(&self, a: P2, b: P2, mut f: impl FnMut(T)) {
        match self.range(a, b) {
            Some((x0, x1, y0, y1)) => {
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        if let Some(v) = self.cells.get(&(x, y)) {
                            v.iter().for_each(|i| f(*i));
                        }
                    }
                }
            }
            None => self.cells.values().flatten().for_each(|i| f(*i)),
        }
        self.big.iter().for_each(|i| f(*i));
    }
}

/// Uma mudança nos fios, componentes e ligações de sinal de um esquema. As chaves
/// são os identificadores das entidades e devem ser únicas entre os fios e entre os
/// componentes.
#[derive(Debug, Clone, Default)]
pub struct Delta {
    pub wires_added: Vec<Wire>,
    /// Novo estado de fios existentes (casados pela chave).
    pub wires_modified: Vec<Wire>,
    pub wires_removed: Vec<u64>,
    pub components_added: Vec<Component>,
    pub components_modified: Vec<Component>,
    pub components_removed: Vec<u64>,
    /// Todas as ligações de sinal, quando mudaram.
    pub links: Option<Vec<(P2, P2)>>,
}

impl Delta {
    pub fn is_empty(&self) -> bool {
        self.wires_added.is_empty()
            && self.wires_modified.is_empty()
            && self.wires_removed.is_empty()
            && self.components_added.is_empty()
            && self.components_modified.is_empty()
            && self.components_removed.is_empty()
            && self.links.is_none()
    }

    /// Aplica o delta só aos dados do esquema: remoções mantêm a ordem do que
    /// fica, modificações substituem no lugar, adições vão para o fim. A
    /// modificação de uma chave desconhecida a adiciona; a adição de uma
    /// chave conhecida a modifica.
    pub fn apply(&self, s: &mut Schematic) {
        let gone_w: HashSet<u64> = self.wires_removed.iter().copied().collect();
        if !gone_w.is_empty() {
            s.wires.retain(|w| !gone_w.contains(&w.key));
        }
        for w in self.wires_modified.iter().chain(&self.wires_added) {
            match s.wires.iter_mut().find(|o| o.key == w.key) {
                Some(slot) => *slot = w.clone(),
                None => s.wires.push(w.clone()),
            }
        }
        let gone_c: HashSet<u64> = self.components_removed.iter().copied().collect();
        if !gone_c.is_empty() {
            s.components.retain(|c| !gone_c.contains(&c.key));
        }
        for c in self.components_modified.iter().chain(&self.components_added) {
            match s.components.iter_mut().find(|o| o.key == c.key) {
                Some(slot) => *slot = c.clone(),
                None => s.components.push(c.clone()),
            }
        }
        if let Some(links) = &self.links {
            s.links = links.clone();
        }
    }
}

/// O índice espacial e os rótulos de rede de um esquema.
#[derive(Debug, Clone)]
pub struct Connectivity {
    /// Chave do fio → índice em `Schematic::wires`.
    wire_pos: HashMap<u64, usize>,
    /// Chave do componente → índice em `Schematic::components`.
    comp_pos: HashMap<u64, usize>,
    /// Fios pela sua caixa.
    wires: Grid<u64>,
    /// Pontas de fio (cada fio duas vezes).
    ends: Grid<u64>,
    /// Pinos de componente: (chave do componente, índice do pino).
    pins: Grid<(u64, usize)>,
    /// Pontos de ligação de sinal: (índice da ligação, ponta).
    links: Grid<(usize, u8)>,
    /// Junções diretas fio a fio.
    adj: HashMap<u64, HashSet<u64>>,
    /// Chave do fio → rótulo de rede; rótulo → fios membros.
    label: HashMap<u64, u32>,
    members: HashMap<u32, HashSet<u64>>,
    next_label: u32,
}

/// Um tamanho de célula adequado ao desenho: cerca de um fio de comprimento, e
/// nunca tão pequeno que a folha ocupe mais de ~512 células de largura.
fn cell_size(s: &Schematic) -> f64 {
    let pts = s.wires.iter().flat_map(|w| [w.a, w.b]).chain(s.components.iter().flat_map(|c| c.pins.iter().copied()));
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for q in pts.filter(|q| q.x.is_finite() && q.y.is_finite()) {
        x0 = x0.min(q.x);
        y0 = y0.min(q.y);
        x1 = x1.max(q.x);
        y1 = y1.max(q.y);
    }
    let extent = if x1 >= x0 { (x1 - x0).max(y1 - y0) } else { 0.0 };
    let lens: Vec<f64> = s.wires.iter().map(|w| w.a.dist(w.b)).filter(|l| l.is_finite()).collect();
    let mean = if lens.is_empty() { 0.0 } else { lens.iter().sum::<f64>() / lens.len() as f64 };
    let cell = mean.max(extent / 512.0).max(TOL * 1000.0);
    if cell.is_finite() {
        cell
    } else {
        1.0
    }
}

impl Connectivity {
    /// Indexa `s` e rotula todas as suas redes.
    pub fn build(s: &Schematic) -> Connectivity {
        let cell = cell_size(s);
        let mut c = Connectivity {
            wire_pos: HashMap::new(),
            comp_pos: HashMap::new(),
            wires: Grid::new(cell),
            ends: Grid::new(cell),
            pins: Grid::new(cell),
            links: Grid::new(cell),
            adj: HashMap::new(),
            label: HashMap::new(),
            members: HashMap::new(),
            next_label: 0,
        };
        c.reindex_positions(s);
        for w in &s.wires {
            c.index_wire(w);
        }
        for comp in &s.components {
            c.index_component(comp);
        }
        c.index_links(s);
        for w in &s.wires {
            c.join_wire(s, w);
        }
        let all: Vec<u64> = s.wires.iter().map(|w| w.key).collect();
        c.relabel(s, &all);
        c
    }

    fn reindex_positions(&mut self, s: &Schematic) {
        self.wire_pos = s.wires.iter().enumerate().map(|(i, w)| (w.key, i)).collect();
        self.comp_pos = s.components.iter().enumerate().map(|(i, c)| (c.key, i)).collect();
    }

    fn index_wire(&mut self, w: &Wire) {
        self.wires.insert(w.key, w.a, w.b);
        self.ends.insert(w.key, w.a, w.a);
        self.ends.insert(w.key, w.b, w.b);
    }

    fn unindex_wire(&mut self, w: &Wire) {
        self.wires.remove(w.key, w.a, w.b);
        self.ends.remove(w.key, w.a, w.a);
        self.ends.remove(w.key, w.b, w.b);
        if let Some(ns) = self.adj.remove(&w.key) {
            for n in ns {
                if let Some(o) = self.adj.get_mut(&n) {
                    o.remove(&w.key);
                }
            }
        }
    }

    fn index_component(&mut self, c: &Component) {
        for (k, q) in c.pins.iter().enumerate() {
            self.pins.insert((c.key, k), *q, *q);
        }
    }

    fn unindex_component(&mut self, c: &Component) {
        for (k, q) in c.pins.iter().enumerate() {
            self.pins.remove((c.key, k), *q, *q);
        }
    }

    fn index_links(&mut self, s: &Schematic) {
        self.links = Grid::new(self.wires.cell);
        for (k, (a, b)) in s.links.iter().enumerate() {
            self.links.insert((k, 0), *a, *a);
            self.links.insert((k, 1), *b, *b);
        }
    }

    fn wire<'a>(&self, s: &'a Schematic, key: u64) -> Option<&'a Wire> {
        self.wire_pos.get(&key).map(|i| &s.wires[*i])
    }

    /// Índices dos fios que `pt` toca, em ordem crescente ([`Schematic::wires_at`]).
    pub fn wires_at(&self, s: &Schematic, pt: P2) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        self.wires.query(pt, pt, |k| {
            if let Some(&i) = self.wire_pos.get(&k) {
                let w = &s.wires[i];
                if on_segment(pt, w.a, w.b, TOL) {
                    out.push(i);
                }
            }
        });
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Registra as junções diretas de `w`: suas pontas sobre outros fios e as
    /// pontas de outros fios sobre ele, entre fios do mesmo tipo de trilho.
    fn join_wire(&mut self, s: &Schematic, w: &Wire) {
        let mut found: Vec<u64> = Vec::new();
        for q in [w.a, w.b] {
            self.wires.query(q, q, |k| found.push(k));
        }
        self.ends.query(w.a, w.b, |k| found.push(k));
        found.sort_unstable();
        found.dedup();
        for k in found {
            if k == w.key {
                continue;
            }
            let Some(o) = self.wire(s, k) else { continue };
            if o.rail != w.rail {
                continue;
            }
            let joined = on_segment(w.a, o.a, o.b, TOL) || on_segment(w.b, o.a, o.b, TOL) || on_segment(o.a, w.a, w.b, TOL) || on_segment(o.b, w.a, w.b, TOL);
            if joined {
                self.adj.entry(w.key).or_default().insert(k);
                self.adj.entry(k).or_default().insert(w.key);
            }
        }
    }

    /// Os fios ligados a `w` de forma não direta: por um componente de
    /// passagem com um pino sobre ele, ou por uma ligação de sinal com uma
    /// ponta sobre ele. Trilhos não ligam nada desta forma.
    fn joined_through(&self, s: &Schematic, w: &Wire, out: &mut Vec<u64>) {
        if w.rail {
            return;
        }
        let non_rail_at = |q: P2, out: &mut Vec<u64>| {
            for i in self.wires_at(s, q) {
                if !s.wires[i].rail {
                    out.push(s.wires[i].key);
                }
            }
        };
        let mut comps: Vec<u64> = Vec::new();
        self.pins.query(w.a, w.b, |(ck, pk)| {
            if let Some(&ci) = self.comp_pos.get(&ck) {
                let c = &s.components[ci];
                if c.passthrough && c.pins.get(pk).is_some_and(|q| on_segment(*q, w.a, w.b, TOL)) {
                    comps.push(ck);
                }
            }
        });
        comps.sort_unstable();
        comps.dedup();
        for ck in comps {
            for q in &s.components[self.comp_pos[&ck]].pins {
                non_rail_at(*q, out);
            }
        }
        let mut links: Vec<usize> = Vec::new();
        self.links.query(w.a, w.b, |(lk, end)| {
            if let Some((a, b)) = s.links.get(lk) {
                let q = if end == 0 { *a } else { *b };
                if on_segment(q, w.a, w.b, TOL) {
                    links.push(lk);
                }
            }
        });
        links.sort_unstable();
        links.dedup();
        for lk in links {
            let (a, b) = s.links[lk];
            non_rail_at(a, out);
            non_rail_at(b, out);
        }
    }

    /// Percorre as redes de novo a partir de `seeds`: toda rede a que uma semente
    /// pertencia é dissolvida, e cada fio alcançado recebe um rótulo novo. Redes
    /// alcançadas a que nenhuma semente pertencia são incorporadas inteiras.
    fn relabel(&mut self, s: &Schematic, seeds: &[u64]) -> usize {
        let mut todo: Vec<u64> = Vec::new();
        for k in seeds {
            if let Some(l) = self.label.remove(k) {
                if let Some(ms) = self.members.remove(&l) {
                    for m in ms {
                        self.label.remove(&m);
                        todo.push(m);
                    }
                }
            }
            todo.push(*k);
        }
        todo.retain(|k| self.wire_pos.contains_key(k));
        todo.sort_unstable();
        todo.dedup();
        let mut walked = 0;
        let mut through: Vec<u64> = Vec::new();
        for start in todo {
            if self.label.contains_key(&start) {
                continue;
            }
            let id = self.next_label;
            self.next_label += 1;
            let mut net: HashSet<u64> = HashSet::new();
            let mut stack = vec![start];
            self.label.insert(start, id);
            net.insert(start);
            while let Some(k) = stack.pop() {
                walked += 1;
                let Some(w) = self.wire(s, k) else { continue };
                through.clear();
                if let Some(ns) = self.adj.get(&k) {
                    through.extend(ns.iter().copied());
                }
                self.joined_through(s, w, &mut through);
                for &n in &through {
                    if net.contains(&n) {
                        continue;
                    }
                    // Uma rede a que nenhuma semente pertencia junta-se inteira a esta.
                    if let Some(old) = self.label.insert(n, id) {
                        if old != id {
                            self.members.remove(&old);
                        }
                    }
                    net.insert(n);
                    stack.push(n);
                }
            }
            self.members.insert(id, net);
        }
        walked
    }

    /// Se fios demais transbordam a grade (o desenho cresceu além do tamanho
    /// de célula escolhido na construção): uma construção nova sai mais barata.
    fn outgrown(&self, s: &Schematic) -> bool {
        self.wires.big.len() > 32 && self.wires.big.len() * 8 > s.wires.len()
    }

    /// As redes de fios, como [`Schematic::networks`] as devolve.
    pub fn networks(&self, s: &Schematic) -> Vec<Network> {
        let mut index_of: HashMap<u32, usize> = HashMap::new();
        let mut nets: Vec<Network> = Vec::new();
        for (i, w) in s.wires.iter().enumerate() {
            let l = self.label.get(&w.key).copied().unwrap_or(u32::MAX);
            let k = *index_of.entry(l).or_insert_with(|| {
                nets.push(Network::default());
                nets.len() - 1
            });
            nets[k].wires.push(i);
        }
        for (ci, c) in s.components.iter().enumerate() {
            for (pi, q) in c.pins.iter().enumerate() {
                let ws = self.wires_at(s, *q);
                // Um pino na ponta de um degrau que encontra um trilho pertence ao degrau.
                if let Some(w) = ws.iter().find(|w| !s.wires[**w].rail).or(ws.first()) {
                    let l = self.label.get(&s.wires[*w].key).copied().unwrap_or(u32::MAX);
                    if let Some(&k) = index_of.get(&l) {
                        if !nets[k].pins.contains(&(ci, pi)) {
                            nets[k].pins.push((ci, pi));
                        }
                    }
                }
            }
        }
        nets
    }

    /// Atualiza o índice de `s` (como estava) com `d`, aplicando `d` também
    /// a `s`. Devolve quantos fios foram percorridos de novo.
    pub fn apply_delta(&mut self, s: &mut Schematic, d: &Delta) -> usize {
        if d.is_empty() {
            return 0;
        }
        // Fios cujas redes podem mudar, consultados antes e depois.
        let mut seeds: Vec<u64> = Vec::new();
        let touched_points = |c: &Connectivity, s: &Schematic, pts: &mut dyn Iterator<Item = P2>, seeds: &mut Vec<u64>| {
            for q in pts {
                seeds.extend(c.wires_at(s, q).into_iter().map(|i| s.wires[i].key));
            }
        };
        // Antes: o estado antigo de tudo o que o delta muda.
        let mut old_wires: Vec<Wire> = Vec::new();
        for k in d.wires_removed.iter().chain(d.wires_modified.iter().map(|w| &w.key)).chain(d.wires_added.iter().map(|w| &w.key)) {
            if let Some(w) = self.wire(s, *k) {
                old_wires.push(w.clone());
                seeds.push(*k);
                // Seus vizinhos, que agora podem ter ficado separados entre si.
                if let Some(ns) = self.adj.get(k) {
                    seeds.extend(ns.iter().copied());
                }
                let mut through = Vec::new();
                self.joined_through(s, w, &mut through);
                seeds.extend(through);
            }
        }
        let mut old_comps: Vec<Component> = Vec::new();
        for k in d.components_removed.iter().chain(d.components_modified.iter().map(|c| &c.key)).chain(d.components_added.iter().map(|c| &c.key)) {
            if let Some(&ci) = self.comp_pos.get(k) {
                let c = s.components[ci].clone();
                touched_points(self, s, &mut c.pins.iter().copied(), &mut seeds);
                old_comps.push(c);
            }
        }
        if d.links.is_some() {
            touched_points(self, s, &mut s.links.iter().flat_map(|(a, b)| [*a, *b]), &mut seeds);
        }
        // Desindexa o estado antigo, aplica, indexa o estado novo.
        for w in &old_wires {
            self.unindex_wire(w);
        }
        for c in &old_comps {
            self.unindex_component(c);
        }
        d.apply(s);
        self.reindex_positions(s);
        let new_wires: Vec<Wire> = d.wires_modified.iter().chain(&d.wires_added).filter_map(|w| self.wire(s, w.key).cloned()).collect();
        let mut seen: HashSet<u64> = HashSet::new();
        for w in &new_wires {
            if seen.insert(w.key) {
                self.index_wire(w);
            }
        }
        seen.clear();
        for w in &new_wires {
            if seen.insert(w.key) {
                self.join_wire(s, w);
                seeds.push(w.key);
            }
        }
        seen.clear();
        for c in d.components_modified.iter().chain(&d.components_added) {
            if !seen.insert(c.key) {
                continue;
            }
            if let Some(&ci) = self.comp_pos.get(&c.key) {
                let c = s.components[ci].clone();
                self.index_component(&c);
                touched_points(self, s, &mut c.pins.iter().copied(), &mut seeds);
            }
        }
        if d.links.is_some() {
            self.index_links(s);
            touched_points(self, s, &mut s.links.iter().flat_map(|(a, b)| [*a, *b]), &mut seeds);
        }
        // Fios removidos deixam suas redes para trás.
        for w in &old_wires {
            if !self.wire_pos.contains_key(&w.key) {
                if let Some(l) = self.label.remove(&w.key) {
                    if let Some(ms) = self.members.get_mut(&l) {
                        ms.remove(&w.key);
                        seeds.extend(ms.iter().copied());
                    }
                }
            }
        }
        seeds.retain(|k| self.wire_pos.contains_key(k));
        self.relabel(s, &seeds)
    }
}

/// Um esquema mantido junto com seu índice de conectividade, alterado só
/// por deltas, para que os dois nunca divirjam.
#[derive(Debug, Clone)]
pub struct LiveSchematic {
    schematic: Schematic,
    conn: Connectivity,
    builds: u64,
}

impl LiveSchematic {
    pub fn new(schematic: Schematic) -> LiveSchematic {
        let conn = Connectivity::build(&schematic);
        LiveSchematic { schematic, conn, builds: 1 }
    }

    pub fn schematic(&self) -> &Schematic {
        &self.schematic
    }

    pub fn into_schematic(self) -> Schematic {
        self.schematic
    }

    /// Configurações e escadas não alteram a conectividade: edite-as à vontade.
    pub fn settings_mut(&mut self) -> &mut crate::settings::Settings {
        &mut self.schematic.settings
    }

    pub fn ladders_mut(&mut self) -> &mut Vec<crate::ladder::Ladder> {
        &mut self.schematic.ladders
    }

    /// Aplica `d`, percorrendo de novo só as redes que ele toca. Devolve quantos
    /// fios foram percorridos.
    pub fn apply_delta(&mut self, d: &Delta) -> usize {
        let walked = self.conn.apply_delta(&mut self.schematic, d);
        if self.conn.outgrown(&self.schematic) {
            // O desenho cresceu muito além da grade com que foi indexado.
            self.conn = Connectivity::build(&self.schematic);
            self.builds += 1;
        }
        walked
    }

    /// Inclui a construção inicial e reconstruções por crescimento da grade.
    pub fn builds(&self) -> u64 { self.builds }

    /// Atualiza atributos sem tocar a grade e acompanha a ordem do documento.
    /// As chaves e a geometria devem ter sido sincronizadas por delta antes.
    pub fn sync_attributes_and_order(&mut self, s: &Schematic) {
        debug_assert_eq!(self.schematic.wires.len(), s.wires.len());
        debug_assert_eq!(self.schematic.components.len(), s.components.len());
        let reorder_w = !self.schematic.wires.iter().map(|w| w.key).eq(s.wires.iter().map(|w| w.key));
        let reorder_c = !self.schematic.components.iter().map(|c| c.key).eq(s.components.iter().map(|c| c.key));
        if reorder_w {
            let positions: HashMap<_, _> = s.wires.iter().enumerate().map(|(i, w)| (w.key, i)).collect();
            self.schematic.wires.sort_by_key(|w| positions[&w.key]);
        }
        if reorder_c {
            let positions: HashMap<_, _> = s.components.iter().enumerate().map(|(i, c)| (c.key, i)).collect();
            self.schematic.components.sort_by_key(|c| positions[&c.key]);
        }
        for (old, new) in self.schematic.wires.iter_mut().zip(&s.wires) {
            debug_assert_eq!(old.key, new.key);
            if old != new { old.clone_from(new); }
        }
        for (old, new) in self.schematic.components.iter_mut().zip(&s.components) {
            debug_assert_eq!(old.key, new.key);
            if old != new { old.clone_from(new); }
        }
        self.schematic.settings.clone_from(&s.settings);
        self.schematic.ladders.clone_from(&s.ladders);
        if reorder_w || reorder_c { self.conn.reindex_positions(&self.schematic); }
    }

    /// As redes de fios, idênticas a `self.schematic().networks()`.
    pub fn networks(&self) -> Vec<Network> {
        self.conn.networks(&self.schematic)
    }

    /// Índices dos fios que `pt` toca, em ordem crescente.
    pub fn wires_at(&self, pt: P2) -> Vec<usize> {
        self.conn.wires_at(&self.schematic, pt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::p;
    use crate::record::Seeded;
    use crate::symbols::Role;

    fn wire(key: u64, a: P2, b: P2, rail: bool) -> Wire {
        Wire { key, a, b, rail, fixed: None, label: None, layer: "WIRES".into() }
    }

    fn comp(key: u64, pins: [P2; 2], passthrough: bool) -> Component {
        Component {
            key,
            symbol: if passthrough { "HT0001".into() } else { "HCR1".into() },
            family: "K".into(),
            role: Role::Parent,
            contact: None,
            passthrough,
            tag: format!("K{key}"),
            at: pins[0],
            pins: if passthrough { vec![pins[0]] } else { pins.to_vec() },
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

    /// Um ponto numa malha grossa, para que fios aleatórios se encontrem com frequência.
    fn lattice(rng: &mut Seeded, n: u64) -> P2 {
        p((rng.next_u64() % n) as f64 * 10.0, (rng.next_u64() % n) as f64 * 10.0)
    }

    /// Um fio ortogonal (às vezes diagonal) aleatório sobre a malha.
    fn random_wire(rng: &mut Seeded, key: u64, n: u64) -> Wire {
        let a = lattice(rng, n);
        let len = 10.0 * (1 + rng.next_u64() % 4) as f64;
        let b = match rng.next_u64() % 5 {
            0 | 1 => p(a.x + len, a.y),
            2 | 3 => p(a.x, a.y - len),
            _ => p(a.x + len, a.y - len),
        };
        wire(key, a, b, rng.next_u64() % 9 == 0)
    }

    fn random_comp(rng: &mut Seeded, key: u64, n: u64) -> Component {
        let a = lattice(rng, n);
        comp(key, [a, p(a.x + 10.0, a.y)], rng.next_u64() % 3 == 0)
    }

    fn random_links(rng: &mut Seeded, n: u64) -> Vec<(P2, P2)> {
        (0..rng.next_u64() % 3).map(|_| (lattice(rng, n), lattice(rng, n))).collect()
    }

    fn random_schematic(rng: &mut Seeded, wires: u64, comps: u64, n: u64) -> Schematic {
        Schematic {
            wires: (0..wires).map(|k| random_wire(rng, k + 1, n)).collect(),
            components: (0..comps).map(|k| random_comp(rng, 1000 + k, n)).collect(),
            links: random_links(rng, n),
            ..Default::default()
        }
    }

    fn random_delta(rng: &mut Seeded, s: &Schematic, next_key: &mut u64, n: u64) -> Delta {
        let mut d = Delta::default();
        let pick = |rng: &mut Seeded, len: usize| (rng.next_u64() % len.max(1) as u64) as usize;
        for _ in 0..rng.next_u64() % 4 {
            if !s.wires.is_empty() {
                let k = s.wires[pick(rng, s.wires.len())].key;
                if !d.wires_removed.contains(&k) {
                    d.wires_removed.push(k);
                }
            }
        }
        for _ in 0..rng.next_u64() % 4 {
            if !s.wires.is_empty() {
                let k = s.wires[pick(rng, s.wires.len())].key;
                if d.wires_removed.contains(&k) || d.wires_modified.iter().any(|w| w.key == k) {
                    continue;
                }
                let mut w = random_wire(rng, k, n);
                if rng.next_u64() % 2 == 0 {
                    // Um movimento pequeno, ou só um número fixado.
                    let old = s.wires.iter().find(|o| o.key == k).unwrap();
                    w = Wire { fixed: Some("7".into()), ..old.clone() };
                }
                d.wires_modified.push(w);
            }
        }
        for _ in 0..rng.next_u64() % 4 {
            *next_key += 1;
            d.wires_added.push(random_wire(rng, *next_key, n));
        }
        if rng.next_u64() % 3 == 0 && !s.components.is_empty() {
            d.components_removed.push(s.components[pick(rng, s.components.len())].key);
        }
        if rng.next_u64() % 3 == 0 && !s.components.is_empty() {
            let k = s.components[pick(rng, s.components.len())].key;
            if !d.components_removed.contains(&k) {
                d.components_modified.push(random_comp(rng, k, n));
            }
        }
        if rng.next_u64() % 3 == 0 {
            *next_key += 1;
            d.components_added.push(random_comp(rng, 100_000 + *next_key, n));
        }
        if rng.next_u64() % 4 == 0 {
            d.links = Some(random_links(rng, n));
        }
        d
    }

    #[test]
    fn a_full_build_matches_the_pairwise_reference() {
        let mut rng = Seeded(42);
        for round in 0..200 {
            let s = random_schematic(&mut rng, 5 + round % 60, round % 9, 3 + round % 8);
            let reference = s.networks_reference();
            assert_eq!(Connectivity::build(&s).networks(&s), reference, "round {round}");
            assert_eq!(s.networks(), reference, "round {round}");
            for q in s.wires.iter().flat_map(|w| [w.a, w.b]) {
                assert_eq!(Connectivity::build(&s).wires_at(&s, q), s.wires_at(q));
            }
        }
    }

    /// Propriedade: após qualquer sequência de deltas, as redes vivas são iguais
    /// a uma construção completa do mesmo esquema.
    #[test]
    fn deltas_match_a_full_build() {
        let mut rng = Seeded(2026);
        for scenario in 0..60 {
            let n = 3 + scenario % 7;
            let mut live = LiveSchematic::new(random_schematic(&mut rng, 10 + scenario * 2, scenario % 7, n));
            let mut next_key = 10_000;
            for step in 0..25 {
                let d = random_delta(&mut rng, live.schematic(), &mut next_key, n);
                let mut plain = live.schematic().clone();
                d.apply(&mut plain);
                live.apply_delta(&d);
                assert_eq!(live.schematic().wires, plain.wires);
                assert_eq!(live.schematic().components, plain.components);
                assert_eq!(live.networks(), plain.networks_reference(), "scenario {scenario} step {step}: {d:?}");
            }
        }
    }

    #[test]
    fn removing_a_bridge_splits_and_adding_it_back_joins() {
        let mut live = LiveSchematic::new(Schematic {
            wires: vec![wire(1, p(0.0, 0.0), p(10.0, 0.0), false), wire(2, p(10.0, 0.0), p(20.0, 0.0), false), wire(3, p(20.0, 0.0), p(30.0, 0.0), false)],
            ..Default::default()
        });
        assert_eq!(live.networks().len(), 1);
        live.apply_delta(&Delta { wires_removed: vec![2], ..Default::default() });
        assert_eq!(live.networks().len(), 2);
        let walked = live.apply_delta(&Delta { wires_added: vec![wire(2, p(10.0, 0.0), p(20.0, 0.0), false)], ..Default::default() });
        assert_eq!(live.networks().len(), 1);
        assert!(walked <= 3);
        // Um borne une dois trechos; afastá-lo os separa.
        live.apply_delta(&Delta { wires_removed: vec![2], components_added: vec![comp(9, [p(15.0, 0.0), p(15.0, 0.0)], true)], ..Default::default() });
        assert_eq!(live.networks().len(), 2);
        live.apply_delta(&Delta {
            wires_modified: vec![wire(1, p(0.0, 0.0), p(15.0, 0.0), false), wire(3, p(15.0, 0.0), p(30.0, 0.0), false)],
            ..Default::default()
        });
        assert_eq!(live.networks().len(), 1);
        assert_eq!(live.networks()[0].pins, vec![(0, 0)]);
        live.apply_delta(&Delta { components_modified: vec![comp(9, [p(50.0, 50.0), p(50.0, 50.0)], true)], ..Default::default() });
        assert_eq!(live.networks(), live.schematic().networks_reference());
    }

    /// Uma folha com `rungs` degraus de escada, cada um com `per_rung` trechos de fio
    /// interrompidos por componentes, entre dois trilhos; mais ramais verticais.
    pub(crate) fn big_sheet(rungs: usize, per_rung: usize) -> Schematic {
        let mut s = Schematic::default();
        let mut key = 0u64;
        let mut next = || {
            key += 1;
            key
        };
        let width = per_rung as f64 * 20.0;
        let height = rungs as f64 * 10.0;
        s.wires.push(wire(next(), p(0.0, 0.0), p(0.0, -height), true));
        s.wires.push(wire(next(), p(width, 0.0), p(width, -height), true));
        for r in 0..rungs {
            let y = -(r as f64) * 10.0;
            for k in 0..per_rung {
                let x = k as f64 * 20.0;
                s.wires.push(wire(next(), p(x, y), p(x + 10.0, y), false));
                if k + 1 < per_rung {
                    s.components.push(comp(1_000_000 + next(), [p(x + 10.0, y), p(x + 20.0, y)], k % 5 == 4));
                } else {
                    s.wires.push(wire(next(), p(x + 10.0, y), p(width, y), false));
                }
            }
            if r % 4 == 1 {
                // Um ramal descendo até o início do próximo degrau.
                s.wires.push(wire(next(), p(5.0, y), p(5.0, y - 10.0), false));
            }
        }
        s
    }

    /// A meta de desempenho: < 50 ms para uma folha de 2 000 fios. Rode com
    /// `cargo test -p ocs_electrical --release -- --ignored --nocapture
    /// connectivity_bench`.
    #[test]
    #[ignore]
    fn connectivity_bench() {
        use std::time::Instant;
        let s = big_sheet(180, 10);
        let n = s.wires.len();
        assert!(n >= 2000, "{n} wires");
        let t = Instant::now();
        let reference = s.networks_reference();
        let t_ref = t.elapsed();
        let t = Instant::now();
        let mut live = LiveSchematic::new(s.clone());
        let t_build = t.elapsed();
        let t = Instant::now();
        let nets = live.networks();
        let t_nets = t.elapsed();
        assert_eq!(nets, reference);
        // Um componente movido ao longo de um degrau e um fio redesenhado.
        let mut c = live.schematic().components[37].clone();
        let w = live.schematic().wires[500].clone();
        c.pins.iter_mut().for_each(|q| q.y -= 10.0);
        let d = Delta { components_modified: vec![c], wires_modified: vec![Wire { b: p(w.b.x, w.b.y - 5.0), ..w }], ..Default::default() };
        let t = Instant::now();
        let walked = live.apply_delta(&d);
        let nets = live.networks();
        let t_delta = t.elapsed();
        assert_eq!(nets, live.schematic().networks_reference());
        eprintln!(
            "{n} wires, {} components, {} networks: pairwise {t_ref:?}; indexed build {t_build:?} + networks {t_nets:?}; delta {t_delta:?} ({walked} wires walked)",
            live.schematic().components.len(),
            nets.len()
        );
        assert!(t_build + t_nets < std::time::Duration::from_millis(50));
        assert!(t_delta < std::time::Duration::from_millis(50));
    }
}
