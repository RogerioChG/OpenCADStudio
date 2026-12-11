//! O registro elétrico que uma entidade carrega como XDATA: um tipo, um id
//! compartilhado por todas as entidades de um objeto e campos `KEY=VALUE`
//! ordenados. Guardado como strings simples para fazer a ida e volta por
//! DWG/DXF intacto e ser legível em qualquer visualizador de XDATA.
//!
//! ## Identidade estável
//!
//! Todo objeto elétrico carrega `ID=<GUID>` ([`Guid`], um UUID aleatório
//! versão 4 escrito em maiúsculas com hifens). O id sobrevive a salvar e
//! reabrir (é XDATA simples), mover e editar; identificadores (handles) e
//! tags nunca são identidades. O motor não tem fonte aleatória própria: quem
//! chama fornece uma (`FnMut() -> Guid`), a da aplicação apoiada no sistema
//! operacional (`getrandom`, que funciona também na web) e a dos testes por
//! [`Seeded`].
//!
//! Desenhos feitos antes dos ids estáveis carregam ids locais (`L1` para uma
//! escada) ou nenhum registro; [`assign_ids`] planeja a migração
//! (`AEASSIGNIDS`): objetos sem GUID ganham um, e um GUID encontrado em mais
//! de um objeto (deixado por um COPY simples, que copia o XDATA) fica com o
//! objeto mais antigo (menor identificador) e é renovado nos outros.

use crate::geom::P2;

/// O nome de aplicação XDATA sob o qual todo registro elétrico é guardado.
pub const APP: &str = "OCS_ELECTRICAL";

/// A primeira string de um registro: `EL:<kind>`.
const KIND_PREFIX: &str = "EL:";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Record {
    /// `LADDER`, `COMP`, `WIRE`, `WIRENO`, `XREF`, `SETTINGS`, `DOT`, ...
    pub kind: String,
    /// Compartilhado por todas as entidades de um objeto (trilhos e números de uma escada).
    pub id: String,
    pub fields: Vec<(String, String)>,
}

impl Record {
    pub fn new(kind: &str, id: &str) -> Record {
        Record { kind: kind.to_string(), id: id.to_string(), fields: Vec::new() }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.fields.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => self.fields.push((key.to_string(), value)),
        }
    }

    pub fn remove(&mut self, key: &str) {
        self.fields.retain(|(k, _)| k != key);
    }

    pub fn with(mut self, key: &str, value: impl Into<String>) -> Record {
        self.set(key, value);
        self
    }

    /// As strings XDATA do registro.
    pub fn encode(&self) -> Vec<String> {
        let mut out = Vec::with_capacity(self.fields.len() + 2);
        out.push(format!("{KIND_PREFIX}{}", self.kind));
        out.push(format!("ID={}", self.id));
        for (k, v) in &self.fields {
            out.push(format!("{k}={v}"));
        }
        out
    }

    /// Um registro lido de volta de suas strings XDATA; `None` quando elas
    /// não são um registro elétrico.
    pub fn decode<'a>(strings: impl IntoIterator<Item = &'a str>) -> Option<Record> {
        let mut it = strings.into_iter();
        let kind = it.next()?.strip_prefix(KIND_PREFIX)?.to_string();
        let mut r = Record { kind, ..Default::default() };
        for s in it {
            let Some((k, v)) = s.split_once('=') else { continue };
            if k == "ID" {
                r.id = v.to_string();
            } else {
                r.fields.push((k.to_string(), v.to_string()));
            }
        }
        Some(r)
    }
}

/// Uma identidade de objeto estável: um UUID, versão 4 (aleatório).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Guid(pub [u8; 16]);

impl Guid {
    /// O GUID de 16 bytes aleatórios (versão 4, bits de variante RFC 4122 ativados).
    pub fn from_random(mut bytes: [u8; 16]) -> Guid {
        bytes[6] = (bytes[6] & 0x0F) | 0x40;
        bytes[8] = (bytes[8] & 0x3F) | 0x80;
        Guid(bytes)
    }

    /// Um GUID lido de volta de um texto: 32 dígitos hexadecimais, hifens
    /// opcionais, em qualquer caixa, chaves permitidas (`{...}`, como o Windows os escreve).
    pub fn parse(text: &str) -> Option<Guid> {
        let t = text.trim();
        let t = t.strip_prefix('{').and_then(|x| x.strip_suffix('}')).unwrap_or(t);
        let hex: Vec<u8> = t.bytes().filter(|b| *b != b'-').collect();
        if hex.len() != 32 || t.len() != 32 && t.len() != 36 {
            return None;
        }
        if t.len() == 36 && [8, 13, 18, 23].iter().any(|k| t.as_bytes()[*k] != b'-') {
            return None;
        }
        let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        let mut out = [0u8; 16];
        for (k, pair) in hex.chunks(2).enumerate() {
            out[k] = digit(pair[0])? << 4 | digit(pair[1])?;
        }
        Some(Guid(out))
    }
}

impl std::fmt::Display for Guid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (k, b) in self.0.iter().enumerate() {
            if matches!(k, 4 | 6 | 8 | 10) {
                f.write_str("-")?;
            }
            write!(f, "{b:02X}")?;
        }
        Ok(())
    }
}

/// Se `id` é um GUID (e não um id local legado como `L1`).
pub fn is_guid(id: &str) -> bool {
    Guid::parse(id).is_some()
}

/// Uma fonte determinística de GUIDs (SplitMix64) para testes e execuções
/// reproduzíveis. Nunca use para ids gravados em desenhos reais.
#[derive(Debug, Clone)]
pub struct Seeded(pub u64);

impl Seeded {
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn next_guid(&mut self) -> Guid {
        let mut b = [0u8; 16];
        b[..8].copy_from_slice(&self.next_u64().to_le_bytes());
        b[8..].copy_from_slice(&self.next_u64().to_le_bytes());
        Guid::from_random(b)
    }
}

impl Record {
    /// O id do registro como GUID (`None` para um id local legado).
    pub fn guid(&self) -> Option<Guid> {
        Guid::parse(&self.id)
    }
}

/// Tipos cujo objeto se estende por várias entidades que compartilham um
/// registro (trilhos e números de referência de uma escada). Todos os outros
/// tipos são uma entidade por objeto.
pub const SHARED_KINDS: [&str; 1] = ["LADDER"];

/// O campo que guarda o nome curto de exibição de uma escada (`L1`) quando
/// seu id passa a ser um GUID.
pub const NAME: &str = "NAME";

/// Uma entidade que deveria carregar um registro elétrico, como a migração
/// de ids a enxerga.
#[derive(Debug, Clone)]
pub struct IdSlot {
    /// O identificador da entidade: um identificador menor é uma entidade mais antiga.
    pub key: u64,
    /// O registro que ela carrega, se houver.
    pub record: Option<Record>,
    /// O tipo que um registro criado para ela recebe (`COMP`, `WIRE`, ...).
    pub kind: String,
    /// Para uma parte de um objeto de tipo compartilhado: a que distância ela
    /// está de onde seu registro posiciona o objeto (veja
    /// [`crate::ladder::Ladder::locate_parts`]). Um COPY simples copia o
    /// registro sem mudanças e move só a geometria, então é isto que distingue
    /// as partes de uma cópia das do original. `None` conta como zero.
    pub offset: Option<P2>,
    /// Para uma parte de um objeto de tipo compartilhado: a qual dos objetos
    /// que compartilham seu registro e deslocamento ela pertence (uma cópia
    /// feita no lugar tem o deslocamento do original, mas outra instância). 0 caso contrário.
    pub instance: u32,
}

/// Por que [`assign_ids`] altera o registro de uma entidade.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdReason {
    /// Ainda sem registro elétrico (desenhada antes dos ids estáveis, ou no
    /// AutoCAD Electrical).
    Missing,
    /// Um registro com id local (`L1`) ou sem id.
    Legacy,
    /// Seu GUID também está num objeto mais antigo (uma cópia).
    Duplicate,
    /// A identidade fica; sua grafia é normalizada ou os campos de posição
    /// do registro acompanham a geometria movida sem eles.
    Relocated,
}

/// Um registro que [`assign_ids`] quer gravado em `slots[index]`.
#[derive(Debug, Clone, PartialEq)]
pub struct IdChange {
    pub index: usize,
    pub record: Record,
    pub reason: IdReason,
}

/// Deslocamentos mais próximos que isto são o mesmo (unidades de desenho).
const OFFSET_STEP: f64 = 1e-4;

/// Um deslocamento arredondado para uma chave hasheável.
pub fn offset_key(o: P2) -> (i64, i64) {
    ((o.x / OFFSET_STEP).round() as i64, (o.y / OFFSET_STEP).round() as i64)
}

/// O deslocamento que uma chave representa.
pub fn offset_of_key(k: (i64, i64)) -> P2 {
    P2 { x: k.0 as f64 * OFFSET_STEP, y: k.1 as f64 * OFFSET_STEP }
}

/// Planeja a migração de ids estáveis de um desenho (`AEASSIGNIDS`): quais
/// entidades recebem qual registro para que todo objeto elétrico carregue um
/// GUID próprio.
///
/// - Objetos mantêm um GUID que já possuem; ids legados e ausentes ganham um
///   novo.
/// - Um GUID em vários objetos fica com o mais antigo (menor identificador) e é
///   renovado nos outros (as cópias).
/// - Entidades de um tipo compartilhado ([`SHARED_KINDS`]) são um objeto
///   quando têm o mesmo id e campos **e** o mesmo [`IdSlot::offset`] e
///   [`IdSlot::instance`]; as
///   partes de uma cópia compartilham um novo GUID. Os campos `X`/`Y` de um
///   objeto deslocado são movidos pelo seu deslocamento, para que seu
///   registro descreva onde ele está.
/// - O id legado de um objeto compartilhado é mantido como seu [`NAME`]; um
///   nome já usado por um objeto mais antigo é trocado pelo próximo livre (`L2`).
///
/// Os outros campos são mantidos. Rodá-lo de novo sobre o próprio resultado
/// não planeja nada.
pub fn assign_ids(slots: &[IdSlot], new_guid: &mut dyn FnMut() -> Guid) -> Vec<IdChange> {
    use std::collections::{HashMap, HashSet};
    type SharedKey = (String, String, Vec<(String, String)>, (i64, i64), u32);
    let shared_kind = |r: &Record| SHARED_KINDS.contains(&r.kind.as_str());
    // Agrupa as entidades em objetos.
    let mut objects: Vec<Vec<usize>> = Vec::new();
    let mut shared: HashMap<SharedKey, usize> = HashMap::new();
    for (k, s) in slots.iter().enumerate() {
        match &s.record {
            Some(r) if shared_kind(r) => {
                let fields: Vec<(String, String)> = r.fields.iter().filter(|(f, _)| f != NAME).cloned().collect();
                // A grafia do GUID não é identidade: caixa, chaves e hifens
                // omitidos não podem separar as partes do mesmo objeto.
                let id = r.guid().map(|g| g.to_string()).unwrap_or_else(|| r.id.clone());
                let key = (r.kind.clone(), id, fields, offset_key(s.offset.unwrap_or(P2 { x: 0.0, y: 0.0 })), s.instance);
                match shared.get(&key) {
                    Some(o) => objects[*o].push(k),
                    None => {
                        shared.insert(key, objects.len());
                        objects.push(vec![k]);
                    }
                }
            }
            _ => objects.push(vec![k]),
        }
    }
    let oldest = |o: &Vec<usize>| o.iter().map(|k| slots[*k].key).min().unwrap_or(u64::MAX);
    objects.sort_by_key(oldest);
    // GUIDs já presentes em um objeto são reservados primeiro, para que um
    // novo nunca repita um id existente.
    let mut reserved: HashSet<Guid> = slots.iter().filter_map(|s| s.record.as_ref()?.guid()).collect();
    let mut fresh = || loop {
        let g = new_guid();
        if reserved.insert(g) {
            break g;
        }
    };
    let mut owned: HashSet<Guid> = HashSet::new();
    let mut names: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for o in &objects {
        let first = &slots[o[0]];
        let current = first.record.as_ref().and_then(Record::guid);
        let shift = first.offset.filter(|d| offset_key(*d) != (0, 0)).filter(|_| first.record.as_ref().is_some_and(shared_kind));
        let reason = match (&first.record, current) {
            (None, _) => IdReason::Missing,
            (Some(_), None) => IdReason::Legacy,
            (Some(_), Some(g)) if owned.contains(&g) => IdReason::Duplicate,
            (Some(_), Some(_)) => IdReason::Relocated,
        };
        // O nome pelo qual um objeto compartilhado é conhecido: o próprio, senão seu id legado.
        let mut rename = None;
        if let Some(r) = first.record.as_ref().filter(|r| shared_kind(r)) {
            let name = r.get(NAME).map(str::to_string).or_else(|| (current.is_none() && !r.id.trim().is_empty()).then(|| r.id.clone()));
            if let Some(name) = name {
                if names.contains(&name.to_ascii_uppercase()) {
                    let prefix: String = name.chars().take_while(|c| !c.is_ascii_digit()).collect();
                    let taken: Vec<String> = names.iter().cloned().collect();
                    let next = next_id(&prefix.to_ascii_uppercase(), taken.iter().map(String::as_str));
                    names.insert(next.clone());
                    rename = Some(next);
                } else {
                    names.insert(name.to_ascii_uppercase());
                    if r.get(NAME).is_none() {
                        rename = Some(name);
                    }
                }
            }
        }
        let canonical = current.map(|g| g.to_string());
        let normalized = o.iter().all(|&k| slots[k].record.as_ref().map(|r| r.id.as_str()) == canonical.as_deref());
        if reason == IdReason::Relocated && shift.is_none() && rename.is_none() && normalized {
            owned.insert(current.expect("an owned GUID"));
            continue;
        }
        let id = match reason {
            IdReason::Relocated => current.expect("an owned GUID"),
            _ => fresh(),
        };
        owned.insert(id);
        for &k in o {
            let s = &slots[k];
            let mut r = s.record.clone().unwrap_or_else(|| Record::new(&s.kind, ""));
            if let Some(name) = &rename {
                r.set(NAME, name.clone());
            }
            if let Some(d) = shift {
                for (field, by) in [("X", d.x), ("Y", d.y)] {
                    if let Some(v) = r.get(field).and_then(|v| v.parse::<f64>().ok()) {
                        r.set(field, crate::settings::fmt_num(v + by));
                    }
                }
            }
            r.id = id.to_string();
            out.push(IdChange { index: k, record: r, reason });
        }
    }
    out.sort_by_key(|c| c.index);
    out
}

/// Um id de objeto novo: `<prefix><n>` com `n` acima de todo id em `taken`.
pub fn next_id<'a>(prefix: &str, taken: impl IntoIterator<Item = &'a str>) -> String {
    let max = taken
        .into_iter()
        .filter_map(|id| id.strip_prefix(prefix)?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("{prefix}{}", max + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_decode() {
        let r = Record::new("COMP", "C7").with("SYMBOL", "HPB11").with("DESC=", "a=b");
        let enc = r.encode();
        assert_eq!(enc[0], "EL:COMP");
        let back = Record::decode(enc.iter().map(|s| s.as_str())).unwrap();
        assert_eq!(back.kind, "COMP");
        assert_eq!(back.id, "C7");
        assert_eq!(back.get("SYMBOL"), Some("HPB11"));
        assert!(Record::decode(["hello"]).is_none());
    }

    #[test]
    fn ids_increase() {
        assert_eq!(next_id("C", ["C1", "C9", "L3"]), "C10");
        assert_eq!(next_id("L", Vec::<&str>::new()), "L1");
    }

    #[test]
    fn guids_print_and_parse() {
        let g = Guid::from_random([0xAB; 16]);
        let text = g.to_string();
        assert_eq!(text, "ABABABAB-ABAB-4BAB-ABAB-ABABABABABAB");
        assert_eq!(text.len(), 36);
        assert_eq!(Guid::parse(&text), Some(g));
        assert_eq!(Guid::parse(&text.to_ascii_lowercase()), Some(g));
        assert_eq!(Guid::parse(&format!("{{{text}}}")), Some(g));
        assert_eq!(Guid::parse(&text.replace('-', "")), Some(g));
        for bad in ["", "L1", "C7", "ABABABAB-ABAB-4BAB-ABAB-ABABABABABA", "ABABABAB-ABAB-4BAB-ABAB-ABABABABABAG", "ABABABABA-BAB-4BAB-ABAB-ABABABABABAB"] {
            assert!(!is_guid(bad), "{bad}");
        }
        let mut rng = Seeded(7);
        let (a, b) = (rng.next_guid(), rng.next_guid());
        assert_ne!(a, b);
        assert_eq!(a.0[6] >> 4, 4, "version 4");
        assert_eq!(a.0[8] >> 6, 0b10, "RFC 4122 variant");
        // Os registros mantêm o id através das strings XDATA.
        let r = Record::new("COMP", &a.to_string()).with("SYMBOL", "HCR1");
        let back = Record::decode(r.encode().iter().map(String::as_str)).unwrap();
        assert_eq!(back.guid(), Some(a));
        assert_eq!(Record::new("LADDER", "L1").guid(), None);
    }

    fn slot(key: u64, record: Option<Record>, kind: &str) -> IdSlot {
        IdSlot { key, record, kind: kind.into(), offset: None, instance: 0 }
    }

    #[test]
    fn the_id_migration_plan() {
        let mut rng = Seeded(1);
        let kept = rng.next_guid().to_string();
        let ladder = |id: &str, x: &str| Record::new("LADDER", id).with("X", x).with("REF", "100");
        let slots = vec![
            // 0, 1: uma escada antiga (duas partes), 2: sua cópia, movida.
            slot(10, Some(ladder("L1", "0")), "WIRE"),
            slot(11, Some(ladder("L1", "0")), "WIRE"),
            slot(40, Some(ladder("L1", "300")), "WIRE"),
            // 3: um componente que já tem GUID; 4: seu COPY.
            slot(20, Some(Record::new("COMP", &kept)), "COMP"),
            slot(50, Some(Record::new("COMP", &kept)), "COMP"),
            // 5: um fio sem registro.
            slot(30, None, "WIRE"),
        ];
        let plan = assign_ids(&slots, &mut || rng.next_guid());
        let of = |k: usize| plan.iter().find(|c| c.index == k);
        assert!(of(3).is_none(), "the original keeps its GUID");
        assert_eq!(of(4).unwrap().reason, IdReason::Duplicate);
        assert_ne!(of(4).unwrap().record.id, kept);
        assert_eq!(of(5).unwrap().reason, IdReason::Missing);
        assert_eq!(of(5).unwrap().record.kind, "WIRE");
        // As duas partes da escada compartilham um novo GUID e mantêm seu nome;
        // a cópia recebe outro.
        let (a, b, c) = (of(0).unwrap(), of(1).unwrap(), of(2).unwrap());
        assert_eq!(a.reason, IdReason::Legacy);
        assert_eq!(a.record.id, b.record.id);
        assert_ne!(a.record.id, c.record.id);
        assert_eq!(a.record.get(NAME), Some("L1"));
        assert_eq!(a.record.get("X"), Some("0"));
        let ids: std::collections::HashSet<&str> = plan.iter().map(|c| c.record.id.as_str()).collect();
        assert!(ids.iter().all(|id| is_guid(id)));
        assert_eq!(ids.len(), 4, "ladder, ladder copy, component copy, wire");
        // Depois de aplicado, nada mais a fazer.
        let mut after = slots.clone();
        for ch in &plan {
            after[ch.index].record = Some(ch.record.clone());
        }
        assert!(assign_ids(&after, &mut || rng.next_guid()).is_empty());
    }

    /// As partes da escada que carregam um registro (trilhos e números de
    /// referência) de `ladder`, movidas por `d`.
    fn ladder_parts(ladder: &crate::ladder::Ladder, d: P2) -> Vec<crate::geom::Prim> {
        use crate::geom::Prim;
        ladder
            .geometry(2.5)
            .into_iter()
            .filter(|(k, _)| *k != crate::ladder::LadderPart::Rung)
            .map(|(_, q)| match q {
                Prim::Line { a, b } => Prim::Line { a: a.add(d), b: b.add(d) },
                Prim::Text { at, h, text, align, rot } => Prim::Text { at: at.add(d), h, text, align, rot },
                other => other,
            })
            .collect()
    }

    /// O que o hospedeiro faz: agrupa as partes por registro (nome à parte), localiza
    /// as partes de cada grupo, cria os slots de id.
    fn ladder_slots(found: &[(u64, crate::geom::Prim, Record)]) -> Vec<IdSlot> {
        let mut groups: Vec<(Record, Vec<usize>)> = Vec::new();
        for (k, (_, _, r)) in found.iter().enumerate() {
            let mut r = r.clone();
            r.remove(NAME);
            match groups.iter_mut().find(|(g, _)| *g == r) {
                Some((_, v)) => v.push(k),
                None => groups.push((r, vec![k])),
            }
        }
        let mut slots: Vec<IdSlot> = found.iter().map(|(key, _, r)| IdSlot { key: *key, record: Some(r.clone()), kind: "WIRE".into(), offset: None, instance: 0 }).collect();
        for (r, members) in groups {
            let l = crate::ladder::Ladder::from_record(&r).unwrap();
            let parts: Vec<(u64, crate::geom::Prim)> = members.iter().map(|k| (found[*k].0, found[*k].1.clone())).collect();
            for (k, place) in members.into_iter().zip(l.locate_parts(&parts)) {
                let place = place.expect("every part placed");
                assert!(!place.ambiguous, "part {k}");
                slots[k].offset = Some(place.offset);
                slots[k].instance = place.instance;
            }
        }
        slots
    }

    /// COPY de uma escada por cada um de `moves` (um após o outro, cada um
    /// feito das entidades do original com o registro byte a byte), depois a
    /// migração: o original mantém seu GUID, cada cópia ganha um novo GUID
    /// compartilhado só por suas partes, os registros acompanham a geometria,
    /// uma segunda execução não muda nada.
    fn copied_ladder_case(moves: &[P2], legacy: bool) {
        copied_ladder_case_with(moves, legacy, true);
        // Só trilhos: nenhum número de referência distingue as instâncias.
        copied_ladder_case_with(moves, legacy, false);
    }

    fn copied_ladder_case_with(moves: &[P2], legacy: bool, show_refs: bool) {
        use crate::geom::p;
        let mut rng = Seeded(9);
        let guid = rng.next_guid().to_string();
        let ladder = crate::ladder::Ladder { origin: p(0.0, 100.0), width: 200.0, spacing: 20.0, rungs: 3, first_ref: 100, increment: 1, show_refs, draw_rungs: false, phases: 1 };
        let rec = if legacy { ladder.to_record("L1") } else { ladder.to_record(&guid).with(NAME, "L1") };
        let n = ladder_parts(&ladder, p(0.0, 0.0)).len();
        // Identificadores: o original 10.., a cópia c em 100 * (c + 1)..
        let mut found: Vec<(u64, crate::geom::Prim, Record)> = Vec::new();
        for (c, d) in std::iter::once(p(0.0, 0.0)).chain(moves.iter().copied()).enumerate() {
            let base = if c == 0 { 10 } else { 100 * c as u64 };
            for (k, q) in ladder_parts(&ladder, d).into_iter().enumerate() {
                found.push((base + k as u64, q, rec.clone()));
            }
        }
        let slots = ladder_slots(&found);
        let plan = assign_ids(&slots, &mut || rng.next_guid());
        let id = |k: usize| plan.iter().find(|c| c.index == k).map(|c| c.record.id.clone()).unwrap_or_else(|| slots[k].record.as_ref().unwrap().id.clone());
        let ids_of = |c: usize| -> std::collections::HashSet<String> { (c * n..(c + 1) * n).map(id).collect() };
        let what = format!("moves {moves:?}, legacy {legacy}, refs {show_refs}");
        assert_eq!(plan.len(), if legacy { (moves.len() + 1) * n } else { moves.len() * n }, "{what}: {plan:#?}");
        let mut all = std::collections::HashSet::new();
        for c in 0..=moves.len() {
            let ids = ids_of(c);
            assert_eq!(ids.len(), 1, "{what}: instance {c} has one GUID shared by its parts: {ids:?}");
            assert!(is_guid(ids.iter().next().unwrap()));
            assert!(all.insert(ids.into_iter().next().unwrap()), "{what}: instance {c} has a GUID of its own");
        }
        if !legacy {
            assert_eq!(ids_of(0), [guid.clone()].into_iter().collect(), "{what}: the original keeps its GUID");
        }
        // Os registros acompanham a geometria; os nomes são únicos.
        let mut names = std::collections::HashSet::new();
        for (c, d) in std::iter::once(p(0.0, 0.0)).chain(moves.iter().copied()).enumerate() {
            let r = plan.iter().find(|ch| ch.index == c * n).map(|ch| ch.record.clone()).unwrap_or_else(|| slots[c * n].record.clone().unwrap());
            assert_eq!(r.get("X"), Some(crate::settings::fmt_num(d.x).as_str()), "{what}");
            assert_eq!(r.get("Y"), Some(crate::settings::fmt_num(100.0 + d.y).as_str()), "{what}");
            assert!(names.insert(r.get(NAME).unwrap().to_string()), "{what}: names {names:?}");
        }
        // Segunda execução sobre o resultado, localizado de novo: nada a fazer.
        let mut after = found.clone();
        for ch in &plan {
            after[ch.index].2 = ch.record.clone();
        }
        let again = assign_ids(&ladder_slots(&after), &mut || rng.next_guid());
        assert!(again.is_empty(), "{what}: {again:#?}");
    }

    /// Regressão: o COPY de uma escada duplica seus registros byte a byte
    /// (mesmo GUID, mesmos `X`/`Y`) e move só a geometria. Cópias distantes,
    /// cópias de cópias, cópias encostando no original exatamente uma largura
    /// de escada à direita ou à esquerda (um trilho da cópia fica sobre um
    /// trilho do original) e uma cópia feita no lugar.
    #[test]
    fn a_copied_ladder_gets_its_own_guid() {
        use crate::geom::p;
        for legacy in [false, true] {
            copied_ladder_case(&[p(300.0, 0.0), p(300.0, -300.0)], legacy);
            copied_ladder_case(&[p(400.0, 0.0)], legacy);
            copied_ladder_case(&[p(200.0, 0.0)], legacy);
            copied_ladder_case(&[p(-200.0, 0.0)], legacy);
            copied_ladder_case(&[p(200.0, 0.0), p(-200.0, 0.0)], legacy);
            copied_ladder_case(&[p(200.0, 0.0), p(400.0, 0.0)], legacy);
            copied_ladder_case(&[p(0.0, 0.0)], legacy);
            copied_ladder_case(&[p(0.0, -40.0)], legacy);
        }
    }

    /// Um trilho isolado sobre um trilho do original, sem mais nada restante
    /// de sua cópia, cabe igualmente em dois lugares: é relatado como ambíguo
    /// em vez de receber uma identidade chutada.
    #[test]
    fn an_undecidable_ladder_part_is_reported() {
        use crate::geom::{p, Prim};
        let ladder = crate::ladder::Ladder { origin: p(0.0, 100.0), width: 200.0, spacing: 20.0, rungs: 3, first_ref: 100, increment: 1, show_refs: false, draw_rungs: false, phases: 1 };
        let mut found: Vec<(u64, Prim)> = ladder_parts(&ladder, p(0.0, 0.0)).into_iter().enumerate().map(|(k, q)| (10 + k as u64, q)).collect();
        // O trilho esquerdo de uma cópia uma largura à direita.
        found.push((100, ladder_parts(&ladder, p(200.0, 0.0))[0].clone()));
        let places = ladder.locate_parts(&found);
        assert!(places[..2].iter().all(|q| q.is_some_and(|q| !q.ambiguous && q.instance == 0)));
        assert!(places[2].unwrap().ambiguous, "{places:?}");
    }

    /// O COPY de objetos de entidade única (componentes, fios, números de fio,
    /// pontos, setas) também duplica seu registro: o mais antigo o mantém.
    #[test]
    fn copied_single_objects_get_new_guids() {
        let mut rng = Seeded(3);
        let mut slots = Vec::new();
        for (k, kind) in ["COMP", "WIRE", "WIRENO", "DOT", "ARROW"].iter().enumerate() {
            let g = rng.next_guid().to_string();
            let rec = Record::new(kind, &g).with("X", "0");
            slots.push(slot(10 + k as u64, Some(rec.clone()), kind));
            slots.push(IdSlot { offset: Some(crate::geom::p(50.0, 0.0)), ..slot(100 + k as u64, Some(rec), kind) });
        }
        let plan = assign_ids(&slots, &mut || rng.next_guid());
        assert_eq!(plan.len(), 5);
        for c in &plan {
            assert_eq!(c.reason, IdReason::Duplicate);
            assert!(slots[c.index].key >= 100, "the copy changes, not the original");
            assert_eq!(c.record.get("X"), Some("0"), "single objects keep their fields");
            assert_ne!(Some(c.record.id.as_str()), slots[c.index].record.as_ref().map(|r| r.id.as_str()));
        }
        let mut after = slots.clone();
        for ch in &plan {
            after[ch.index].record = Some(ch.record.clone());
        }
        assert!(assign_ids(&after, &mut || rng.next_guid()).is_empty());
    }
}
