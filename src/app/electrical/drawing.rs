//! O desenho do jeito que o motor elétrico o vê, e o caminho de volta.
//!
//! A leitura segue as convenções do AutoCAD Electrical, para que os desenhos
//! dele também funcionem aqui: configurações a partir dos atributos do bloco
//! `WD_M`, componentes a partir de referências de bloco com `TAG1`/`TAG2` e
//! pontos de conexão `X?TERMnn`, fios a partir de linhas nas camadas de fio,
//! números de fio a partir dos blocos `WD_WN*`. As escadas carregam um
//! registro XDATA `OCS_ELECTRICAL`.

use std::collections::HashMap;

use document::entities::{
    Arc as DArc, AttributeDefinition, AttributeEntity, Circle, Insert, Line, LwPolyline, LwVertex, Text,
};
use document::types::{Color, Vector2, Vector3};
use document::xdata::{ExtendedDataRecord, XDataValue};
use document::{EntityType, Handle};
use ocs_electrical as el;
use el::geom::{p, HAlign, Prim, P2};
use el::model::{Component, Schematic, Wire};
use el::record::{Record, APP};
use el::settings::Settings;
use el::symbols::{AttrDef, Oriented};

/// Nomes de bloco das anotações.
pub(super) const WD_M: &str = "WD_M";
pub(super) const WIRENO_H: &str = "WD_WNH";
pub(super) const WIRENO_V: &str = "WD_WNV";
pub(super) const DOT: &str = "WDDOT";

/// As camadas das categorias, com sua cor (ACI).
pub(super) const LAYERS: &[(&str, i16)] = &[
    ("WIRES", 7),
    ("LADDER", 7),
    ("LINEREF", 8),
    ("SYMS", 7),
    ("TAGS", 2),
    ("DESC", 3),
    ("XREF", 6),
    ("TERMS", 4),
    ("MISC", 8),
    ("WIRENO", 1),
    ("WIREFIXED", 1),
    ("REPORTS", 7),
];

/// Um bloco de número de fio no desenho.
#[derive(Debug, Clone)]
pub(super) struct WireNumberRef {
    pub handle: Handle,
    pub at: P2,
    pub text: String,
    pub fixed: bool,
}

/// O que uma leitura do desenho encontrou.
#[derive(Debug, Default)]
pub(super) struct Snapshot {
    pub schematic: Schematic,
    /// Redes calculadas na primeira consulta deste instantâneo.
    pub live_networks: std::cell::OnceCell<Vec<el::model::Network>>,
    /// Índice compartilhado da aba e geração do documento lido.
    pub live_state: Option<super::live::NetworkSource>,
    /// Todas as entidades de cada escada, por id da escada.
    pub ladder_parts: HashMap<String, Vec<Handle>>,
    /// Os nomes curtos das escadas (`L1`): seu `NAME`, ou um id local legado.
    pub ladder_ids: Vec<String>,
    pub wire_numbers: Vec<WireNumberRef>,
    pub dots: Vec<(Handle, P2)>,
    pub settings_insert: Option<Handle>,
    /// Identificador do componente → se sua tag é fixa (`TAG1F`).
    pub fixed_tags: HashMap<u64, bool>,
}

impl Snapshot {
    pub(super) fn networks(&self) -> Vec<el::model::Network> {
        match &self.live_state {
            Some((state, generation)) => self.live_networks
                .get_or_init(|| super::live::networks(state, &self.schematic, *generation))
                .clone(),
            None => self.schematic.networks(),
        }
    }
}

fn pt(v: &Vector3) -> P2 {
    p(v.x, v.y)
}

/// O registro elétrico que uma entidade carrega.
pub(super) fn record_of(e: &EntityType) -> Option<Record> {
    let rec = e.common().extended_data.get_record(APP)?;
    let strings: Vec<&str> = rec
        .values
        .iter()
        .filter_map(|v| match v {
            XDataValue::String(s) => Some(s.as_str()),
            _ => None,
        })
        .collect();
    Record::decode(strings)
}

pub(super) fn set_record(e: &mut EntityType, r: &Record) {
    let mut rec = ExtendedDataRecord::new(APP);
    for s in r.encode() {
        rec.add_value(XDataValue::String(s));
    }
    e.common_mut().extended_data.upsert_record(rec);
}

/// Etiqueta de atributo em maiúsculas → (valor, posição) de uma inserção.
pub(super) fn attributes(ins: &Insert) -> Vec<(String, String, P2)> {
    ins.attributes
        .iter()
        .map(|a| {
            // Um atributo alinhado fica no seu ponto de alinhamento (incluindo
            // pontos de conexão de blocos salvos com alinhamento centralizado).
            let at = if a.horizontal_alignment == document::entities::HorizontalAlignment::Left { &a.insertion_point } else { &a.alignment_point };
            (a.tag.to_ascii_uppercase(), a.value.clone(), pt(at))
        })
        .collect()
}

fn attr<'a>(attrs: &'a [(String, String, P2)], tag: &str) -> Option<&'a str> {
    attrs.iter().find(|(t, _, _)| t == tag).map(|(_, v, _)| v.as_str())
}

/// `X?TERMnn` → `nn`.
fn connection_index(tag: &str) -> Option<&str> {
    let b = tag.as_bytes();
    (b.len() >= 7 && b[0] == b'X' && b[1].is_ascii_digit() && &tag[2..6] == "TERM").then(|| &tag[6..])
}

#[cfg(test)]
thread_local! { static READS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) }; }
#[cfg(test)]
pub(super) fn reads() -> u64 { READS.with(std::cell::Cell::get) }

/// Lê o desenho.
pub(super) fn read(doc: &document::Document) -> Snapshot {
    read_contents(doc, true)
}

/// Referências cruzadas dependem de componentes, configurações e escadas;
/// não precisam alocar fios/números nem resolver ligações de sinal.
pub(super) fn read_xrefs(doc: &document::Document) -> Schematic {
    read_contents(doc, false).schematic
}

fn read_contents(doc: &document::Document, include_wires: bool) -> Snapshot {
    #[cfg(test)]
    READS.with(|n| n.set(n.get() + 1));
    let mut snap = Snapshot::default();
    let mut settings = Settings::default();
    // Configurações primeiro: as camadas de fio decidem o que é uma linha.
    for e in doc.entities() {
        if let EntityType::Insert(ins) = e {
            if ins.block_name.eq_ignore_ascii_case(WD_M) {
                let a = attributes(ins);
                settings = Settings::from_pairs(a.iter().map(|(t, v, _)| (t.as_str(), v.as_str())));
                snap.settings_insert = Some(ins.common.handle);
                break;
            }
        }
    }
    let mut ladder_found: Vec<LadderPartRef> = Vec::new();
    for e in doc.entities() {
        let rec = record_of(e);
        if let Some(r) = &rec {
            if r.kind == "LADDER" {
                snap.ladder_parts.entry(r.id.clone()).or_default().push(e.common().handle);
                ladder_found.push(LadderPartRef { handle: e.common().handle, record: r.clone(), prim: ladder_prim(e), place: None });
            }
        }
        match e {
            EntityType::Line(l) if include_wires && settings.is_wire_layer(&l.common.layer) => {
                snap.schematic.wires.push(Wire {
                    key: l.common.handle.value(),
                    a: pt(&l.start),
                    b: pt(&l.end),
                    rail: rec.as_ref().is_some_and(|r| r.kind == "LADDER"),
                    fixed: None,
                    label: None,
                    layer: l.common.layer.clone(),
                });
            }
            EntityType::Insert(ins) => {
                let name = ins.block_name.to_ascii_uppercase();
                if name == WD_M {
                    continue;
                }
                if name.starts_with("WD_WN") {
                    if !include_wires { continue; }
                    let a = attributes(ins);
                    snap.wire_numbers.push(WireNumberRef {
                        handle: ins.common.handle,
                        at: pt(&ins.insert_point),
                        text: attr(&a, "WIRENO").unwrap_or("").to_string(),
                        fixed: ins.common.layer.eq_ignore_ascii_case("WIREFIXED"),
                    });
                    continue;
                }
                if name == DOT {
                    if include_wires { snap.dots.push((ins.common.handle, pt(&ins.insert_point))); }
                    continue;
                }
                if let Some(c) = component(ins, &settings) {
                    let fixed = ins.attributes.iter().any(|a| a.tag.eq_ignore_ascii_case("TAG1F"));
                    snap.fixed_tags.insert(c.key, fixed);
                    snap.schematic.components.push(c);
                }
            }
            _ => {}
        }
    }
    // Uma escada por registro e posição: um COPY repete o registro sem mudança
    // e só move a geometria, então uma cópia se reconhece pelo seu deslocamento.
    locate_ladder_parts(&mut ladder_found);
    let mut ladders: Vec<(Option<String>, (i64, i64), el::ladder::Ladder)> = Vec::new();
    for part in &ladder_found {
        let Some(mut l) = el::ladder::Ladder::from_record(&part.record) else { continue };
        l.origin = l.origin.add(part.offset());
        let key = el::record::offset_key(part.offset());
        if ladders.iter().any(|(_, k, o)| *k == key && *o == l) {
            continue;
        }
        let name = part.record.get(el::record::NAME).map(str::to_string).or_else(|| (!el::record::is_guid(&part.record.id)).then(|| part.record.id.clone()));
        ladders.push((name, key, l));
    }
    snap.ladder_ids = ladders.iter().filter_map(|(name, _, _)| name.clone()).collect();
    snap.schematic.ladders = ladders.into_iter().map(|(_, _, l)| l).collect();
    snap.schematic.settings = settings;
    // Um número de fio fixo prende a rede do seu fio; um não fixo é o
    // número que a rede carrega até ser renumerada.
    for n in &snap.wire_numbers {
        if let Some(w) = snap.schematic.wire_near(n.at, el::model::TOL * 10.0) {
            let wire = &mut snap.schematic.wires[w];
            if n.fixed {
                wire.fixed = Some(n.text.clone());
            } else if !n.text.is_empty() && wire.label.is_none() {
                wire.label = Some(n.text.clone());
            }
        }
    }
    // As setas de sinal levam redes de uma origem até seus destinos.
    if include_wires { super::signals::augment(doc, &mut snap); }
    snap
}

/// Uma entidade que carrega um registro de escada.
#[derive(Debug, Clone)]
pub(super) struct LadderPartRef {
    pub handle: Handle,
    pub record: Record,
    /// A entidade como primitiva (uma linha de trilho ou um texto de referência).
    pub prim: Option<Prim>,
    /// De qual escada ela faz parte (veja [`el::ladder::Ladder::locate_parts`]):
    /// a que distância ela está de onde seu registro posiciona a escada (não
    /// nula nas partes de uma cópia) e a instância. `None` quando nada da
    /// escada se encaixa nela.
    pub place: Option<el::ladder::PartPlace>,
}

impl LadderPartRef {
    pub fn offset(&self) -> P2 {
        self.place.map_or(p(0.0, 0.0), |q| q.offset)
    }

    /// Se a sua identidade não pode ser determinada: não posicionada, ou posicionada num empate.
    pub fn undecided(&self) -> bool {
        self.place.is_none_or(|q| q.ambiguous)
    }
}

/// A geometria de uma parte da escada, como a escada a desenha.
fn ladder_prim(e: &EntityType) -> Option<Prim> {
    match e {
        EntityType::Line(l) => Some(Prim::Line { a: pt(&l.start), b: pt(&l.end) }),
        EntityType::Text(t) => {
            let align = match t.horizontal_alignment {
                document::entities::TextHorizontalAlignment::Center => HAlign::Center,
                document::entities::TextHorizontalAlignment::Right => HAlign::Right,
                _ => HAlign::Left,
            };
            let at = match (align, &t.alignment_point) {
                (HAlign::Left, _) | (_, None) => pt(&t.insertion_point),
                (_, Some(a)) => pt(a),
            };
            Some(Prim::Text { at, h: t.height, text: t.value.clone(), align, rot: t.rotation.to_degrees() })
        }
        _ => None,
    }
}

/// Preenche o deslocamento de cada parte da escada em relação a onde seu
/// registro posiciona a escada (veja [`el::ladder::Ladder::locate_parts`]),
/// comparando as partes que carregam o mesmo registro.
pub(super) fn locate_ladder_parts(parts: &mut [LadderPartRef]) {
    let mut groups: Vec<(Record, Vec<usize>)> = Vec::new();
    for (k, part) in parts.iter().enumerate() {
        let mut r = part.record.clone();
        r.remove(el::record::NAME);
        match groups.iter_mut().find(|(g, _)| *g == r) {
            Some((_, v)) => v.push(k),
            None => groups.push((r, vec![k])),
        }
    }
    for (r, members) in groups {
        let Some(l) = el::ladder::Ladder::from_record(&r) else { continue };
        let located: Vec<usize> = members.iter().copied().filter(|k| parts[*k].prim.is_some()).collect();
        let found: Vec<(u64, Prim)> = located.iter().filter_map(|k| Some((parts[*k].handle.value(), parts[*k].prim.clone()?))).collect();
        for (k, place) in located.into_iter().zip(l.locate_parts(&found)) {
            parts[k].place = place;
        }
    }
}

// ── IDs estáveis ─────────────────────────────────────────────────────────

/// Um novo GUID da fonte aleatória do sistema operacional (a do navegador,
/// na web). Se isso falhar, um substituto único no processo mantém os ids
/// distintos dentro da sessão.
pub(super) fn new_guid() -> el::record::Guid {
    let mut bytes = [0u8; 16];
    if getrandom::fill(&mut bytes).is_err() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0x0CE5_E1EC);
        let mut rng = el::record::Seeded(COUNTER.fetch_add(1, Ordering::Relaxed) ^ (&bytes as *const _ as usize as u64));
        return rng.next_guid();
    }
    el::record::Guid::from_random(bytes)
}

/// O tipo de registro de uma entidade elétrica que ainda não tem registro:
/// `WIRE` (uma linha numa camada de fio), `WIRENO`, `DOT`, `ARROW` (setas
/// de sinal) ou `COMP` (um bloco que o leitor toma por componente). `None`
/// para qualquer outra coisa, inclusive o bloco de configurações `WD_M`.
pub(super) fn electrical_kind(e: &EntityType, settings: &Settings) -> Option<&'static str> {
    match e {
        EntityType::Line(l) if settings.is_wire_layer(&l.common.layer) => Some("WIRE"),
        EntityType::Insert(ins) => {
            let name = ins.block_name.to_ascii_uppercase();
            if name == WD_M {
                None
            } else if name.starts_with("WD_WN") {
                Some("WIRENO")
            } else if name == DOT {
                Some("DOT")
            } else if el::signals::signal_kind(&name).is_some() {
                Some("ARROW")
            } else {
                component(ins, settings).map(|_| "COMP")
            }
        }
        _ => None,
    }
}

/// Dá a uma nova entidade elétrica seu id estável: um registro novo
/// `ID=<GUID>` do tipo `kind`, a menos que ela já tenha um registro (uma
/// parte de escada mantém o da sua escada).
pub(super) fn stamp_id(e: &mut EntityType, kind: &str) {
    if record_of(e).is_none() {
        set_record(e, &Record::new(kind, &new_guid().to_string()));
    }
}

/// [`stamp_id`] para o que um comando elétrico adiciona: uma linha é um fio;
/// uma referência de bloco é o que [`electrical_kind`] considerar (as
/// camadas de fio não importam ali).
pub(super) fn stamp_added(e: &mut EntityType) {
    let kind = match e {
        EntityType::Line(_) => Some("WIRE"),
        EntityType::Insert(_) => electrical_kind(e, &Settings::default()),
        _ => None,
    };
    if let Some(kind) = kind {
        stamp_id(e, kind);
    }
}

/// Toda entidade que é, ou deveria ser, um objeto elétrico, com seu registro
/// atual, do jeito que a migração de ids (`AEASSIGNIDS`) as vê, e os
/// identificadores da entidade de cada posição. As partes de uma escada cuja instância
/// não pode ser determinada (veja [`LadderPartRef::undecided`]) ficam de fora,
/// junto com todas as partes que compartilham seu registro, e são listadas no
/// fim: seus ids não podem ser adivinhados.
pub(super) fn id_slots_checked(doc: &document::Document, settings: &Settings) -> (Vec<el::record::IdSlot>, Vec<Handle>, Vec<Handle>) {
    let mut ladder_parts: Vec<LadderPartRef> = Vec::new();
    let mut slots = Vec::new();
    let mut handles = Vec::new();
    for e in doc.entities() {
        let record = record_of(e);
        let kind = electrical_kind(e, settings);
        if record.is_none() && kind.is_none() {
            continue;
        }
        if let Some(r) = record.as_ref().filter(|r| r.kind == "LADDER") {
            ladder_parts.push(LadderPartRef { handle: e.common().handle, record: r.clone(), prim: ladder_prim(e), place: None });
        }
        handles.push(e.common().handle);
        slots.push(el::record::IdSlot { key: e.common().handle.value(), record, kind: kind.unwrap_or("COMP").to_string(), offset: None, instance: 0 });
    }
    locate_ladder_parts(&mut ladder_parts);
    // Registros com uma parte indefinida: o grupo inteiro fica como está.
    let without_name = |r: &Record| {
        let mut r = r.clone();
        r.remove(el::record::NAME);
        r
    };
    let doubtful: Vec<Record> = ladder_parts.iter().filter(|q| q.undecided()).map(|q| without_name(&q.record)).collect();
    let mut undecided: Vec<Handle> = Vec::new();
    let places: HashMap<Handle, &LadderPartRef> = ladder_parts.iter().map(|q| (q.handle, q)).collect();
    let mut kept_slots = Vec::new();
    let mut kept_handles = Vec::new();
    for (mut slot, h) in slots.into_iter().zip(handles) {
        if let Some(q) = places.get(&h) {
            if doubtful.contains(&without_name(&q.record)) {
                undecided.push(h);
                continue;
            }
            slot.offset = Some(q.offset());
            slot.instance = q.place.map_or(0, |pl| pl.instance);
        }
        kept_slots.push(slot);
        kept_handles.push(h);
    }
    (kept_slots, kept_handles, undecided)
}

/// Uma referência de bloco como componente, quando ela é um.
fn component(ins: &Insert, settings: &Settings) -> Option<Component> {
    let a = attributes(ins);
    let tag_attr = ["TAG1", "TAG1F", "TAG2"].into_iter().find(|t| attr(&a, t).is_some());
    let info = el::symbols::classify(&ins.block_name);
    let mut pins: Vec<(String, P2)> = a.iter().filter_map(|(t, _, at)| connection_index(t).map(|n| (n.to_string(), *at))).collect();
    if tag_attr.is_none() && !(info.is_some() && !pins.is_empty()) {
        return None;
    }
    let info = info.unwrap_or(el::symbols::BlockInfo {
        vertical: false,
        role: if tag_attr == Some("TAG2") { el::symbols::Role::Child } else { el::symbols::Role::Parent },
        contact: None,
        passthrough: false,
        type_code: String::new(),
    });
    pins.sort_by(|x, y| x.0.cmp(&y.0));
    let pin_numbers = pins.iter().map(|(n, _)| attr(&a, &format!("TERM{n}")).unwrap_or("").to_string()).collect();
    let tag = tag_attr.and_then(|t| attr(&a, t)).unwrap_or("").to_string();
    let lib = el::symbols::find(&ins.block_name).map(|(s, _)| s);
    let family = attr(&a, "FAMILY")
        .filter(|f| !f.is_empty())
        .map(String::from)
        .or_else(|| lib.map(|s| s.family(settings.standard == el::settings::Standard::Iec).to_string()))
        .unwrap_or_else(|| tag.chars().take_while(|c| c.is_ascii_alphabetic()).collect());
    let contact = match attr(&a, "CONTACT").map(|c| c.to_ascii_uppercase()) {
        Some(c) if c.contains("NC") => Some(el::symbols::Contact::Nc),
        Some(c) if c.contains("NO") => Some(el::symbols::Contact::No),
        Some(c) if c == "NULL" => None,
        _ => info.contact,
    };
    let d = |t: &str| attr(&a, t).unwrap_or("").to_string();
    Some(Component {
        key: ins.common.handle.value(),
        symbol: ins.block_name.clone(),
        family,
        role: info.role,
        contact,
        passthrough: info.passthrough,
        tag,
        at: pt(&ins.insert_point),
        pins: pins.iter().map(|(_, at)| *at).collect(),
        pin_numbers,
        desc: [d("DESC1"), d("DESC2"), d("DESC3")],
        mfg: d("MFG"),
        cat: d("CAT"),
        loc: d("LOC"),
        inst: d("INST"),
        rating: d("RATING1"),
        // O pai guarda as referências dos filhos em XREFNO/XREFNC (como o AEXREF
        // as desenha: NA, depois NF); o filho, a do pai em XREF.
        xref: ["XREF", "XREFNO", "XREFNC"].iter().map(|t| d(t)).filter(|v| !v.trim().is_empty()).collect::<Vec<_>>().join(" "),
        strip: d("TAGSTRIP"),
    })
}

// ── Escrita ──────────────────────────────────────────────────────────────

/// Cria as camadas de categoria que faltam. Retorna se alguma foi criada.
pub(super) fn ensure_layers(doc: &mut document::Document) -> bool {
    let mut made = false;
    for (name, color) in LAYERS {
        if !doc.layers.contains(name) {
            let mut layer = document::tables::Layer::new(*name);
            layer.handle = doc.allocate_handle();
            layer.color = Color::from_index(*color);
            layer.line_type = "Continuous".into();
            made |= doc.layers.add(layer).is_ok();
        }
    }
    made
}

fn v3(q: P2) -> Vector3 {
    Vector3::new(q.x, q.y, 0.0)
}

/// Uma primitiva como entidade do desenho na camada `layer`.
pub(super) fn entity(prim: &Prim, layer: &str) -> EntityType {
    let mut e = match prim {
        Prim::Line { a, b } => EntityType::Line(Line::from_points(v3(*a), v3(*b))),
        Prim::Circle { c, r } => EntityType::Circle(Circle::from_center_radius(v3(*c), *r)),
        Prim::Arc { c, r, start, end } => {
            let mut arc = DArc::new();
            arc.center = v3(*c);
            arc.radius = *r;
            arc.start_angle = start.to_radians();
            arc.end_angle = end.to_radians();
            EntityType::Arc(arc)
        }
        Prim::Poly { pts, filled } => {
            let mut pl = LwPolyline::new();
            pl.is_closed = true;
            pl.vertices = pts.iter().map(|q| LwVertex::new(Vector2::new(q.x, q.y))).collect();
            if *filled {
                // Um polígono preenchido é lido como sólido; polilinhas não têm preenchimento.
                pl.constant_width = 0.0;
            }
            EntityType::LwPolyline(pl)
        }
        Prim::Text { at, h, text, align, rot } => EntityType::Text(text_entity(*at, *h, text, *align, *rot)),
    };
    e.common_mut().layer = layer.to_string();
    e
}

pub(super) fn text_entity(at: P2, h: f64, value: &str, align: HAlign, rot_deg: f64) -> Text {
    let mut t = Text::with_value(value, v3(at)).with_height(h);
    t.rotation = rot_deg.to_radians();
    t.horizontal_alignment = match align {
        HAlign::Left => document::entities::TextHorizontalAlignment::Left,
        HAlign::Center => document::entities::TextHorizontalAlignment::Center,
        HAlign::Right => document::entities::TextHorizontalAlignment::Right,
    };
    if align != HAlign::Left {
        t.alignment_point = Some(v3(at));
    }
    t
}

/// A camada em que um atributo de um símbolo é desenhado.
fn attr_layer(tag: &str) -> &'static str {
    match tag {
        "TAG1" | "TAG2" | "TAG1F" => "TAGS",
        "DESC1" | "DESC2" | "DESC3" => "DESC",
        "XREF" | "XREFNO" | "XREFNC" => "XREF",
        t if t.starts_with("TERM") => "TERMS",
        _ => "MISC",
    }
}

pub(super) fn attdef(a: &AttrDef) -> AttributeDefinition {
    let mut d = AttributeDefinition::new(a.tag.clone(), a.tag.clone(), a.default.clone());
    d.insertion_point = v3(a.at);
    d.alignment_point = v3(a.at);
    d.height = a.h;
    d.horizontal_alignment = match a.align {
        HAlign::Left => document::entities::HorizontalAlignment::Left,
        HAlign::Center => document::entities::HorizontalAlignment::Center,
        HAlign::Right => document::entities::HorizontalAlignment::Right,
    };
    d.flags.invisible = !a.visible;
    d.common.layer = attr_layer(&a.tag).to_string();
    d
}

/// Define o bloco de um símbolo da biblioteca quando o desenho não o tem.
pub(super) fn ensure_symbol_block(scene: &mut crate::scene::Scene, sym: &Oriented) {
    if scene.session.document.block_records.get(&sym.block).is_some() {
        return;
    }
    let mut ents: Vec<EntityType> = sym.prims.iter().map(|q| entity(q, "0")).collect();
    ents.extend(sym.attrs.iter().map(|a| EntityType::AttributeDefinition(attdef(a))));
    scene.define_block_raw(&sym.block, Vector3::ZERO, ents);
}

/// Define os blocos de anotação (`WD_M`, números de fio, ponto de derivação).
pub(super) fn ensure_annotation_blocks(scene: &mut crate::scene::Scene, text_h: f64) {
    let doc = &scene.session.document;
    let need_wd_m = doc.block_records.get(WD_M).is_none();
    let need_h = doc.block_records.get(WIRENO_H).is_none();
    let need_v = doc.block_records.get(WIRENO_V).is_none();
    let need_dot = doc.block_records.get(DOT).is_none();
    if need_wd_m {
        let defs: Vec<EntityType> = Settings::default()
            .to_pairs()
            .into_iter()
            .map(|(k, v)| {
                let mut d = AttributeDefinition::invisible(k, v);
                d.height = 1.0;
                EntityType::AttributeDefinition(d)
            })
            .collect();
        scene.define_block_raw(WD_M, Vector3::ZERO, defs);
    }
    if need_h {
        let mut d = AttributeDefinition::new("WIRENO".into(), "Wire number".into(), String::new());
        d.height = text_h;
        d.horizontal_alignment = document::entities::HorizontalAlignment::Center;
        d.insertion_point = Vector3::new(0.0, text_h * 0.4, 0.0);
        d.alignment_point = d.insertion_point;
        // A origem fica sobre o fio: um pequeno traço invisível evita que o
        // bloco fique sem geometria.
        let mut tick = Line::from_points(Vector3::ZERO, Vector3::new(0.0, 0.01, 0.0));
        tick.common.invisible = true;
        scene.define_block_raw(WIRENO_H, Vector3::ZERO, vec![EntityType::Line(tick), EntityType::AttributeDefinition(d)]);
    }
    if need_v {
        let mut d = AttributeDefinition::new("WIRENO".into(), "Wire number".into(), String::new());
        d.height = text_h;
        d.horizontal_alignment = document::entities::HorizontalAlignment::Center;
        d.rotation = std::f64::consts::FRAC_PI_2;
        d.insertion_point = Vector3::new(-text_h * 0.4, 0.0, 0.0);
        d.alignment_point = d.insertion_point;
        let mut tick = Line::from_points(Vector3::ZERO, Vector3::new(0.01, 0.0, 0.0));
        tick.common.invisible = true;
        scene.define_block_raw(WIRENO_V, Vector3::ZERO, vec![EntityType::Line(tick), EntityType::AttributeDefinition(d)]);
    }
    if need_dot {
        // Um ponto preenchido: uma polilinha fechada de dois semicírculos cuja
        // largura o preenche até o centro.
        let r = 0.6;
        let mut pl = LwPolyline::new();
        pl.is_closed = true;
        pl.constant_width = r;
        let mut a = LwVertex::new(Vector2::new(-r / 2.0, 0.0));
        a.bulge = 1.0;
        let mut b = LwVertex::new(Vector2::new(r / 2.0, 0.0));
        b.bulge = 1.0;
        pl.vertices = vec![a, b];
        pl.common.layer = "0".into();
        scene.define_block_raw(DOT, Vector3::ZERO, vec![EntityType::LwPolyline(pl)]);
    }
}

/// Uma referência a `block` em `at` com valores de atributo vindos de `values`
/// (etiquetas em maiúsculas); atributos ausentes de `values` mantêm seus padrões.
pub(super) fn make_insert(doc: &document::Document, block: &str, at: P2, scale: f64, layer: &str, values: &HashMap<String, String>) -> Insert {
    let mut ins = Insert::new(block.to_string(), v3(at)).with_uniform_scale(scale);
    ins.common.layer = layer.to_string();
    ins.attributes = crate::scene::Scene::attributes_from_definitions(doc, &ins, |def| values.get(&def.tag.to_ascii_uppercase()).cloned());
    ins
}

/// Define valores de atributo numa inserção (adicionando o atributo, invisível,
/// quando o bloco não o tem). Retorna se algo mudou.
pub(super) fn set_attributes(ins: &mut Insert, values: &[(&str, String)]) -> bool {
    let mut changed = false;
    for (tag, value) in values {
        match ins.attributes.iter_mut().find(|a| a.tag.eq_ignore_ascii_case(tag)) {
            Some(a) => {
                if a.value != *value {
                    a.value = value.clone();
                    changed = true;
                }
            }
            None if !value.is_empty() => {
                let mut a = AttributeEntity::new(tag.to_string(), value.clone());
                a.flags.invisible = true;
                a.insertion_point = ins.insert_point;
                a.common.layer = "MISC".into();
                ins.attributes.push(a);
                changed = true;
            }
            None => {}
        }
    }
    changed
}

/// A inserção `WD_M` que guarda `settings`, nova ou atualizada.
pub(super) fn settings_insert(doc: &document::Document, existing: Option<Handle>, settings: &Settings) -> EntityType {
    let pairs = settings.to_pairs();
    let mut ins = match existing.and_then(|h| doc.get_entity(h)) {
        Some(EntityType::Insert(i)) => i.clone(),
        _ => {
            let values: HashMap<String, String> = pairs.iter().cloned().collect();
            make_insert(doc, WD_M, p(0.0, 0.0), 1.0, "0", &values)
        }
    };
    let values: Vec<(&str, String)> = pairs.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    set_attributes(&mut ins, &values);
    EntityType::Insert(ins)
}

/// Os fios a substituir para que um símbolo cujos pinos são `p1`, `p2` fique
/// sobre eles: o fio sob os dois pinos é cortado em volta do símbolo (o
/// AutoCAD Electrical quebra o fio sobre o qual um componente é inserido).
pub(super) fn break_wire(s: &Schematic, p1: P2, p2: P2) -> Option<(u64, Vec<(P2, P2)>, String)> {
    let w = s.wires.iter().find(|w| el::geom::on_segment(p1, w.a, w.b, el::model::TOL) && el::geom::on_segment(p2, w.a, w.b, el::model::TOL))?;
    Some((w.key, el::model::split_around(w.a, w.b, p1, p2), w.layer.clone()))
}

/// O fio que fecha a lacuna deixada por um símbolo removido: os dois fios que
/// terminam nos seus pinos, unidos quando correm ao longo de uma mesma linha.
pub(super) fn heal_wire(s: &Schematic, pins: &[P2]) -> Option<(u64, u64, Line)> {
    if pins.len() != 2 {
        return None;
    }
    let ends_at = |q: P2| s.wires.iter().find(|w| w.a.approx(q, el::model::TOL) || w.b.approx(q, el::model::TOL));
    let (w1, w2) = (ends_at(pins[0])?, ends_at(pins[1])?);
    if w1.key == w2.key {
        return None;
    }
    let far = |w: &Wire, q: P2| if w.a.approx(q, el::model::TOL) { w.b } else { w.a };
    let (a, b) = (far(w1, pins[0]), far(w2, pins[1]));
    // Colineares: a linha unida passa pelos dois pinos.
    if !(el::geom::on_segment(pins[0], a, b, 1e-6) && el::geom::on_segment(pins[1], a, b, 1e-6)) {
        return None;
    }
    let mut line = Line::from_points(v3(a), v3(b));
    line.common.layer = w1.layer.clone();
    Some((w1.key, w2.key, line))
}
