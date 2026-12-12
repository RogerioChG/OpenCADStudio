//! O lado interativo da guia Elétrica: caixas de diálogo, seleção de pontos e
//! objetos, pré-visualizações. Cada comando termina enfileirando um [`Request`].

use std::collections::HashMap;

use document::Handle;
use glam::DVec3;
use iced::Task;
use ocs_electrical as el;
use ocs_plugin_api::dialog::{
    ButtonStyle, DialogActionResponse, DialogControl, DialogDef, DialogEvent, DialogResponse, DialogRow, DialogValue, TextStyle,
};
use el::geom::{p, Prim, P2};
use el::settings::Settings;

use super::drawing::Snapshot;
use super::{DocQueue, Request};
use crate::app::{Message, OpenCADStudio};
use crate::command::result::DocumentEdit;
use crate::command::{CadCommand, CmdResult};
use crate::scene::model::wire_model::WireModel;

// ── Auxiliares de caixa de diálogo ───────────────────────────────────────

fn text(id: &str, label: &str, value: &str) -> DialogControl {
    DialogControl::Text { id: id.into(), label: label.into(), default: value.into() }
}

fn number(id: &str, label: &str, value: f64, min: f64) -> DialogControl {
    DialogControl::Number { id: id.into(), label: label.into(), default: value, min: Some(min), max: None, step: None }
}

fn check(id: &str, label: &str, value: bool) -> DialogControl {
    DialogControl::Checkbox { id: id.into(), label: label.into(), default: value }
}

fn choice(id: &str, label: &str, options: &[&str], index: usize) -> DialogControl {
    DialogControl::Choice { id: id.into(), label: label.into(), options: options.iter().map(|s| s.to_string()).collect(), default_index: index }
}

fn heading(t: &str) -> DialogControl {
    DialogControl::StyledText { text: t.into(), style: TextStyle::Heading, align_h: None }
}

fn fields(id: &str, title: &str, controls: Vec<DialogControl>) -> DialogRow {
    DialogRow::single(DialogControl::Fields { id: id.into(), title: Some(title.into()), controls, collapsed: false })
}

/// Uma caixa de diálogo da Elétrica com os botões no idioma da interface. O
/// `DialogDef::new` da API de plugins deixa "OK"/"Cancel" fixos em inglês.
pub(super) fn dialog_def(title: impl Into<String>) -> DialogDef {
    let mut d = DialogDef::new(title);
    d.submit_label = crate::tr!("electrical-cmd", "ok");
    d.cancel_label = crate::t!("Cancel").into_owned();
    d
}

fn dialog(title: &str, rows: Vec<DialogRow>, width: f32) -> DialogDef {
    let mut d = dialog_def(title);
    d.rows = rows;
    d.width = Some(width);
    d
}

/// As respostas de uma caixa de diálogo, achatadas (incluindo as seções de campos).
#[derive(Default)]
pub(super) struct Answers(HashMap<String, DialogValue>);

impl Answers {
    fn new(values: HashMap<String, DialogValue>) -> Answers {
        let mut out = HashMap::new();
        fn walk(map: HashMap<String, DialogValue>, out: &mut HashMap<String, DialogValue>) {
            for (k, v) in map {
                match v {
                    DialogValue::Fields(inner) => walk(inner, out),
                    v => {
                        out.insert(k, v);
                    }
                }
            }
        }
        walk(values, &mut out);
        Answers(out)
    }
    fn text(&self, id: &str) -> Option<String> {
        match self.0.get(id)? {
            DialogValue::Text(s) | DialogValue::FilePath(s) => Some(s.clone()),
            DialogValue::Number(n) => Some(el::settings::fmt_num(*n)),
            DialogValue::Choice { text, .. } => Some(text.clone()),
            DialogValue::Bool(b) => Some(if *b { "1".into() } else { "0".into() }),
            _ => None,
        }
    }
    fn num(&self, id: &str) -> Option<f64> {
        match self.0.get(id)? {
            DialogValue::Number(n) => Some(*n),
            DialogValue::Text(s) => s.trim().parse().ok(),
            _ => None,
        }
    }
    fn flag(&self, id: &str) -> Option<bool> {
        match self.0.get(id)? {
            DialogValue::Bool(b) => Some(*b),
            _ => None,
        }
    }
    fn index(&self, id: &str) -> Option<usize> {
        match self.0.get(id)? {
            DialogValue::Choice { index, .. } => Some(*index),
            DialogValue::MultiChoice { indices, .. } => indices.first().copied(),
            _ => None,
        }
    }
}

/// Um comando que é uma só caixa de diálogo: o que ela mostra e o que suas respostas pedem.
pub(super) trait OneDialog: Send {
    fn name(&self) -> &'static str;
    fn def(&self) -> DialogDef;
    /// As respostas, com a fila do documento em que a caixa de diálogo roda.
    fn answer(&mut self, q: &DocQueue, a: Answers) -> CmdResult;
    fn action(&mut self, _e: DialogEvent) -> DialogActionResponse {
        DialogActionResponse::None
    }
}

/// Executa um [`OneDialog`] como comando no documento de `q`.
pub(super) struct Dialog<D: OneDialog>(D, bool, DocQueue);

impl<D: OneDialog> Dialog<D> {
    fn new(q: DocQueue, d: D) -> Self {
        Dialog(d, false, q)
    }
}

impl<D: OneDialog> CadCommand for Dialog<D> {
    fn name(&self) -> &'static str {
        self.0.name()
    }
    fn prompt(&self) -> String {
        String::new()
    }
    fn on_point(&mut self, _pt: DVec3) -> CmdResult {
        CmdResult::NeedPoint
    }
    fn on_enter(&mut self) -> CmdResult {
        CmdResult::Cancel
    }
    fn dialog_command(&self) -> Option<&dyn crate::command::DialogCommand> {
        Some(self)
    }
    fn dialog_command_mut(&mut self) -> Option<&mut dyn crate::command::DialogCommand> {
        Some(self)
    }
}

impl<D: OneDialog> crate::command::DialogCommand for Dialog<D> {
    fn modal_dialog(&self) -> Option<DialogDef> {
        (!self.1).then(|| self.0.def())
    }
    fn on_dialog_response(&mut self, response: DialogResponse) -> CmdResult {
        self.1 = true;
        match response {
            DialogResponse::Submitted(values) => self.0.answer(&self.2, Answers::new(values)),
            DialogResponse::Cancelled => CmdResult::Cancel,
        }
    }
    fn on_dialog_action(&mut self, event: DialogEvent) -> DialogActionResponse {
        self.0.action(event)
    }
}

fn start_with(app: &mut OpenCADStudio, i: usize, cmd: Box<dyn CadCommand>) -> Option<Task<Message>> {
    app.reset_command_start_state(i);
    let prompt = cmd.prompt();
    app.set_active_command(i, cmd);
    if !prompt.is_empty() {
        app.command_line.push_info(&prompt);
    }
    Some(Task::none())
}

fn dv3(q: DVec3) -> P2 {
    p(q.x, q.y)
}

/// Contornos de pré-visualização das primitivas (textos deixados de fora).
fn preview(prims: &[Prim]) -> Vec<WireModel> {
    let mut out = Vec::new();
    let f = |q: P2| [q.x as f32, q.y as f32, 0.0f32];
    let arc_pts = |c: P2, r: f64, a0: f64, a1: f64| {
        let mut sweep = a1 - a0;
        if sweep <= 0.0 {
            sweep += 360.0;
        }
        let n = ((sweep / 10.0).ceil() as usize).max(4);
        (0..=n).map(|k| (a0 + sweep * k as f64 / n as f64).to_radians()).map(|t| f(p(c.x + r * t.cos(), c.y + r * t.sin()))).collect::<Vec<_>>()
    };
    for (k, q) in prims.iter().enumerate() {
        let pts = match q {
            Prim::Line { a, b } => vec![f(*a), f(*b)],
            Prim::Circle { c, r } => arc_pts(*c, *r, 0.0, 360.0),
            Prim::Arc { c, r, start, end } => arc_pts(*c, *r, *start, *end),
            Prim::Poly { pts, .. } => {
                let mut v: Vec<_> = pts.iter().map(|q| f(*q)).collect();
                if let Some(first) = v.first().copied() {
                    v.push(first);
                }
                v
            }
            Prim::Text { .. } => continue,
        };
        out.push(WireModel::solid(format!("ae_preview_{k}"), pts, WireModel::CYAN, false));
    }
    out
}

fn moved(prims: &[Prim], by: P2, scale: f64) -> Vec<Prim> {
    prims.iter().map(|q| q.transformed(0.0, scale, by, false)).collect()
}

// ── AEPROPERTIES ─────────────────────────────────────────────────────────

struct Properties(Settings);

impl OneDialog for Properties {
    fn name(&self) -> &'static str {
        "AEPROPERTIES"
    }
    fn def(&self) -> DialogDef {
        let s = &self.0;
        use el::settings::{Standard, TagMode, WireMode, WirePlacement};
        dialog(
            &crate::t!("Drawing Properties"),
            vec![
                fields(
                    "drawing",
                    &crate::tr!("electrical-cmd", "drawing"),
                    vec![
                        text("SHEET", &crate::tr!("electrical-cmd", "sheet"), &s.sheet),
                        text("SHEETDWGNAME", &crate::tr!("electrical-cmd", "drawing"), &s.drawing),
                        text("IEC_INST", &crate::t!("Installation"), &s.installation),
                        text("IEC_LOC", &crate::tr!("electrical-cmd", "location"), &s.location),
                        choice("OCS_STANDARD", &crate::tr!("electrical-cmd", "standard"), &["JIC", "IEC"], usize::from(s.standard == Standard::Iec)),
                    ],
                ),
                fields(
                    "ladder",
                    &crate::t!("Ladder defaults"),
                    vec![
                        number("RUNGDIST", &crate::t!("Rung spacing"), s.rung_spacing, 0.1),
                        number("DLADW", &crate::tr!("electrical-cmd", "width"), s.ladder_width, 1.0),
                        number("OCS_RUNGS", &crate::t!("Rungs"), s.rungs as f64, 1.0),
                        number("OCS_FIRSTREF", &crate::t!("First reference"), s.first_ref as f64, 0.0),
                        number("RUNGINC", &crate::t!("Reference increment"), s.ref_increment as f64, 1.0),
                        check("DRWRUNG", &crate::t!("Draw rungs"), s.draw_rungs),
                    ],
                ),
                fields(
                    "tags",
                    &crate::t!("Component tags"),
                    vec![
                        choice("TAGMODE", &crate::t!("Tag mode"), &[&*crate::t!("Line reference"), &*crate::t!("Sequential")], usize::from(s.tag_mode == TagMode::Sequential)),
                        text("TAGFMT", &crate::t!("Format (%F family, %N number, %S sheet, %D drawing)"), &s.tag_format),
                        text("TAG-RSUF", &crate::t!("Suffixes"), &s.tag_suffixes.join(",")),
                        text("XREFFMT", &crate::t!("Cross-reference format"), &s.xref_format),
                        number("FEATURE_SCL", &crate::t!("Symbol scale"), s.symbol_scale, 0.001),
                        number("OCS_TEXTH", &crate::tr!("electrical-cmd", "text-height"), s.text_height, 0.01),
                    ],
                ),
                fields(
                    "wires",
                    &crate::t!("Wire numbers"),
                    vec![
                        choice("WIREMODE", &crate::tr!("electrical-cmd", "mode"), &[&*crate::t!("Line reference"), &*crate::t!("Sequential")], usize::from(s.wire_mode == WireMode::Sequential)),
                        text("WIREFMT", &crate::tr!("electrical-cmd", "format"), &s.wire_format),
                        number("WIRE-START", &crate::tr!("electrical-cmd", "start"), s.wire_start as f64, 0.0),
                        number("WINC", &crate::tr!("electrical-cmd", "increment"), s.wire_increment as f64, 1.0),
                        text("WIRE-RSUF", &crate::t!("Suffixes"), &s.wire_suffixes.join(",")),
                        choice(
                            "OCS_WNUM_PLACE",
                            &crate::tr!("electrical-cmd", "placement"),
                            &[&*crate::tr!("electrical-cmd", "above"), &*crate::t!("In line"), &*crate::tr!("electrical-cmd", "below")],
                            match s.wire_placement {
                                WirePlacement::Above => 0,
                                WirePlacement::InLine => 1,
                                WirePlacement::Below => 2,
                            },
                        ),
                        text("WIRELAYS", &crate::t!("Wire layers"), &s.wire_layers.join(",")),
                    ],
                ),
            ],
            520.0,
        )
    }
    fn answer(&mut self, q: &DocQueue, a: Answers) -> CmdResult {
        let mut s = self.0.clone();
        let mut errors = Vec::new();
        let mut set = |k: &str, v: String| {
            if let Err(e) = s.set(k, &v) {
                errors.push(format!("{k}: {}", setting_error(&e)));
            }
        };
        for k in ["SHEET", "SHEETDWGNAME", "IEC_INST", "IEC_LOC", "TAGFMT", "TAG-RSUF", "XREFFMT", "WIREFMT", "WIRE-RSUF", "WIRELAYS"] {
            if let Some(v) = a.text(k) {
                set(k, v);
            }
        }
        for k in ["RUNGDIST", "DLADW", "OCS_RUNGS", "OCS_FIRSTREF", "RUNGINC", "FEATURE_SCL", "OCS_TEXTH", "WIRE-START", "WINC"] {
            if let Some(v) = a.num(k) {
                set(k, el::settings::fmt_num(v));
            }
        }
        if let Some(b) = a.flag("DRWRUNG") {
            set("DRWRUNG", if b { "1".into() } else { "0".into() });
        }
        if let Some(i) = a.index("OCS_STANDARD") {
            set("OCS_STANDARD", ["JIC", "IEC"][i.min(1)].into());
        }
        if let Some(i) = a.index("TAGMODE") {
            set("TAGMODE", ["R", "S"][i.min(1)].into());
        }
        if let Some(i) = a.index("WIREMODE") {
            set("WIREMODE", ["R", "S"][i.min(1)].into());
        }
        if let Some(i) = a.index("OCS_WNUM_PLACE") {
            set("OCS_WNUM_PLACE", ["ABOVE", "INLINE", "BELOW"][i.min(2)].into());
        }
        if !errors.is_empty() {
            return CmdResult::CancelWithMessage(errors.join("; "));
        }
        q.push(Request::Settings(s))
    }
}

fn start_properties(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    #[cfg(feature="electrical-project")]
    if let Some(task)=app.project_drawing_properties(i){return Some(task);}
    let s = app.electrical_snapshot(i).schematic.settings;
    let q = app.el_queue(i);
    start_with(app, i, Box::new(Dialog::new(q, Properties(s))))
}

// ── AELADDER ─────────────────────────────────────────────────────────────

struct LadderCmd {
    q: DocQueue,
    ladder: el::ladder::Ladder,
    text_h: f64,
    picking: bool,
}

impl LadderCmd {
    fn def(&self) -> DialogDef {
        let l = &self.ladder;
        dialog(
            &crate::t!("Insert Ladder"),
            vec![
                fields(
                    "ladder",
                    &crate::t!("Ladder"),
                    vec![
                        number("width", &crate::tr!("electrical-cmd", "width"), l.width, 1.0),
                        number("spacing", &crate::tr!("electrical-cmd", "spacing"), l.spacing, 0.1),
                        number("rungs", &crate::t!("Rungs"), l.rungs as f64, 1.0),
                        number("first", &crate::t!("First reference"), l.first_ref as f64, 0.0),
                        number("inc", &crate::tr!("electrical-cmd", "index"), l.increment as f64, 1.0),
                        choice("phases", &crate::t!("Phase"), &[&*crate::t!("1 phase"), &*crate::t!("3 phase")], usize::from(l.phases >= 3)),
                        check("rungs_drawn", &crate::t!("Draw rungs"), l.draw_rungs),
                        check("refs", &crate::t!("Reference numbers"), l.show_refs),
                    ],
                ),
                DialogRow::single(DialogControl::InfoText { text: crate::t!("After OK, pick the start of the ladder (top of the left rail).").into(), align_h: None }),
            ],
            380.0,
        )
    }
    fn at(&self, q: P2) -> el::ladder::Ladder {
        let mut l = self.ladder.clone();
        l.origin = q;
        l
    }
}

impl CadCommand for LadderCmd {
    fn name(&self) -> &'static str {
        "AELADDER"
    }
    fn prompt(&self) -> String {
        if self.picking { crate::t!("Start position of first rung:").into() } else { String::new() }
    }
    fn on_point(&mut self, pt: DVec3) -> CmdResult {
        if !self.picking {
            return CmdResult::NeedPoint;
        }
        self.q.push(Request::InsertLadder(self.at(dv3(pt))))
    }
    fn on_enter(&mut self) -> CmdResult {
        CmdResult::Cancel
    }
    fn on_preview_wires(&mut self, pt: DVec3) -> Vec<WireModel> {
        if !self.picking {
            return Vec::new();
        }
        let prims: Vec<Prim> = self.at(dv3(pt)).geometry(self.text_h).into_iter().map(|(_, q)| q).collect();
        preview(&prims)
    }
    fn dialog_command(&self) -> Option<&dyn crate::command::DialogCommand> {
        Some(self)
    }
    fn dialog_command_mut(&mut self) -> Option<&mut dyn crate::command::DialogCommand> {
        Some(self)
    }
}

impl crate::command::DialogCommand for LadderCmd {
    fn modal_dialog(&self) -> Option<DialogDef> {
        (!self.picking).then(|| self.def())
    }
    fn on_dialog_response(&mut self, response: DialogResponse) -> CmdResult {
        let DialogResponse::Submitted(values) = response else { return CmdResult::Cancel };
        let a = Answers::new(values);
        let l = &mut self.ladder;
        l.width = a.num("width").filter(|v| *v > 0.0).unwrap_or(l.width);
        l.spacing = a.num("spacing").filter(|v| *v > 0.0).unwrap_or(l.spacing);
        l.rungs = a.num("rungs").map(|v| v.max(1.0) as u32).unwrap_or(l.rungs);
        l.first_ref = a.num("first").map(|v| v.max(0.0) as u32).unwrap_or(l.first_ref);
        l.increment = a.num("inc").map(|v| v.max(1.0) as u32).unwrap_or(l.increment);
        l.phases = if a.index("phases") == Some(1) { 3 } else { 1 };
        l.draw_rungs = a.flag("rungs_drawn").unwrap_or(l.draw_rungs);
        l.show_refs = a.flag("refs").unwrap_or(l.show_refs);
        self.picking = true;
        CmdResult::NeedPoint
    }
}

fn start_ladder(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    let snap = app.electrical_snapshot(i);
    let s = &snap.schematic.settings;
    let first = el::ladder::next_first_ref(&snap.schematic.ladders, s.first_ref);
    let ladder = el::ladder::Ladder {
        origin: p(0.0, 0.0),
        width: s.ladder_width,
        spacing: s.rung_spacing,
        rungs: s.rungs,
        first_ref: first,
        increment: s.ref_increment,
        show_refs: true,
        // A última escolha da sessão; sem ela, a do desenho (marcada por padrão).
        draw_rungs: app.palettes.electrical.ladder_draw_rungs.unwrap_or(s.draw_rungs),
        phases: 1,
    };
    let q = app.el_queue(i);
    start_with(app, i, Box::new(LadderCmd { q, ladder, text_h: s.text_height, picking: false }))
}

// ── AECOMPONENT: o menu de ícones, depois o ponto de inserção ────────────

pub(super) struct ComponentPick {
    q: DocQueue,
    category: usize,
    vertical: bool,
    chosen: Option<&'static el::symbols::Symbol>,
    wires: Vec<el::model::Wire>,
    ladders: Vec<el::ladder::Ladder>,
    scale: f64,
    picking: bool,
}

impl ComponentPick {
    fn new(q: DocQueue, snap: &Snapshot, category: Option<el::symbols::Category>) -> ComponentPick {
        ComponentPick {
            q,
            category: category.and_then(|c| el::symbols::Category::ALL.iter().position(|x| *x == c)).unwrap_or(0),
            vertical: false,
            chosen: None,
            wires: snap.schematic.wires.clone(),
            ladders: snap.schematic.ladders.clone(),
            scale: snap.schematic.settings.symbol_scale,
            picking: false,
        }
    }

    fn menu(&self) -> DialogDef {
        let cats = el::symbols::Category::ALL;
        // As categorias em duas linhas de botões iguais, para que todas apareçam.
        let mut rows: Vec<DialogRow> = cats
            .iter()
            .enumerate()
            .collect::<Vec<_>>()
            .chunks(5)
            .map(|chunk| {
                DialogRow::new(
                    chunk
                        .iter()
                        .map(|(k, c)| DialogControl::StyledButton {
                            id: format!("cat{k}"),
                            label: category_title(**c),
                            style: if *k == self.category { ButtonStyle::Primary } else { ButtonStyle::Normal },
                            action: Some(format!("cat:{k}")),
                            align_h: None,
                            width: Some(168.0),
                        })
                        .collect(),
                )
            })
            .collect();
        let cat = cats[self.category];
        rows.push(DialogRow::single(heading(&category_title(cat))));
        let symbols: Vec<&el::symbols::Symbol> = el::symbols::library().iter().filter(|s| s.category == cat).collect();
        for chunk in symbols.chunks(5) {
            // Linhas curtas são completadas para que cada bloco mantenha a largura.
            let pad = (0..5 - chunk.len()).map(|_| DialogControl::InfoText { text: String::new(), align_h: None });
            rows.push(DialogRow::new(
                chunk
                    .iter()
                    .map(|s| {
                        let o = s.oriented(self.vertical);
                        DialogControl::ImageButton {
                            id: format!("sym_{}", s.name),
                            label: Some(symbol_title(s.title)),
                            svg: el::svg::render(&o.prims, &[], "#c00000", &el::svg::Style::tile(64.0)),
                            height: Some(64.0),
                            action: Some(format!("sym:{}", s.name)),
                        }
                    })
                    .chain(pad)
                    .collect(),
            ));
        }
        rows.push(DialogRow::single(DialogControl::RadioGroup {
            id: "orient".into(),
            label: crate::tr!("electrical-cmd", "orientation"),
            options: vec![crate::tr!("electrical-cmd", "horizontal"), crate::tr!("electrical-cmd", "vertical")],
            default_index: usize::from(self.vertical),
            horizontal: true,
        }));
        let mut d = dialog(&crate::t!("Insert Component"), rows, 880.0);
        d.submit_label = crate::tr!("electrical-cmd", "close");
        // Um botão fecha o menu.
        d.cancel_label = String::new();
        d
    }

    /// Onde o símbolo vai para o cursor em `q`: centrado nele, ou no
    /// fio mais próximo, girado na direção do fio.
    fn place(&self, q: P2) -> (el::symbols::Oriented, P2) {
        let Some(sym) = self.chosen else { unreachable!() };
        // Meio comprimento do símbolo (de pino a pino), o mesmo nas duas orientações.
        let pins = sym.oriented(false).pins;
        let half_len = pins[0].dist(pins[1]) * self.scale / 2.0;
        let (vertical, at) = snap_point(&self.wires, &self.ladders, q, 3.0 * self.scale, self.vertical, half_len);
        let o = sym.oriented(vertical);
        let half = o.pins[1].sub(o.pins[0]).scale(self.scale / 2.0);
        (o, at.sub(half))
    }
}

/// A orientação e o ponto (centro) de um símbolo com o cursor em `q`: no fio
/// mais próximo (até `tol`), girado na direção dele; longe de fios, em `q` com
/// a orientação escolhida no menu.
///
/// Um trilho vertical da escada só atrai o símbolo quando não há outro fio
/// por perto e o cursor não está na linha de um degrau: no degrau (desenhado ou
/// não) o componente fica alinhado a ele, na horizontal, como no AutoCAD
/// Electrical. Assim uma bobina posta no fim do degrau, perto do trilho, não
/// vira na vertical sobre o trilho. No degrau, o símbolo (de meio comprimento
/// `half`) também é afastado dos trilhos: ver [`off_rails`].
pub(super) fn snap_point(wires: &[el::model::Wire], ladders: &[el::ladder::Ladder], q: P2, tol: f64, vertical: bool, half: f64) -> (bool, P2) {
    let is_rail = |w: &el::model::Wire| w.rail && (w.a.x - w.b.x).abs() <= el::model::TOL;
    let nearest = |rails: bool| {
        wires
            .iter()
            .filter(|w| is_rail(w) == rails)
            .map(|w| (el::geom::seg_dist(q, w.a, w.b).0, w))
            .filter(|(d, _)| *d <= tol)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, w)| w)
    };
    if let Some(w) = nearest(false) {
        if (w.a.y - w.b.y).abs() <= el::model::TOL {
            return (false, off_rails(ladders, p(q.x, w.a.y), tol, half));
        }
        if (w.a.x - w.b.x).abs() <= el::model::TOL {
            return (true, p(w.a.x, q.y));
        }
        return (vertical, q);
    }
    // Na linha de um degrau de uma escada monofásica, entre os trilhos (com a
    // tolerância): o degrau manda, mesmo que ele ainda não tenha sido desenhado.
    let rung = ladders.iter().filter(|l| l.phases < 3).find_map(|l| {
        let inside = q.x >= l.origin.x - tol && q.x <= l.origin.x + l.width + tol;
        let i = l.rung_at(q)?;
        (inside && (q.y - l.rung_y(i)).abs() <= tol).then(|| l.rung_y(i))
    });
    if let Some(y) = rung {
        return (false, off_rails(ladders, p(q.x, y), tol, half));
    }
    match nearest(true) {
        Some(w) => (true, p(w.a.x, q.y)),
        None => (vertical, q),
    }
}

/// O centro `at` de um símbolo horizontal na linha de um degrau, afastado dos
/// trilhos da escada monofásica: como no AutoCAD Electrical, o componente entra
/// no degrau e interrompe o fio dele, nunca fica sobre o trilho. Um clique
/// colado ao trilho leva o símbolo para dentro do degrau, com o centro a pelo
/// menos um comprimento do símbolo (`2 * half`) do trilho: meio símbolo até o
/// pino e mais meio símbolo de fio até o trilho. Numa escada estreita demais
/// para isso, o símbolo fica no meio do degrau. Fora de um degrau, `at` não muda.
fn off_rails(ladders: &[el::ladder::Ladder], at: P2, tol: f64, half: f64) -> P2 {
    let on_rung = |l: &&el::ladder::Ladder| {
        l.phases < 3
            && at.x >= l.origin.x - tol
            && at.x <= l.origin.x + l.width + tol
            && l.rung_at(at).is_some_and(|i| (at.y - l.rung_y(i)).abs() <= el::model::TOL)
    };
    let Some(l) = ladders.iter().find(on_rung) else { return at };
    let clear = 2.0 * half;
    let (lo, hi) = (l.origin.x + clear, l.origin.x + l.width - clear);
    let x = if lo > hi { l.origin.x + l.width / 2.0 } else { at.x.clamp(lo, hi) };
    p(x, at.y)
}

impl CadCommand for ComponentPick {
    fn name(&self) -> &'static str {
        "AECOMPONENT"
    }
    fn prompt(&self) -> String {
        match (self.picking, self.chosen) {
            (true, Some(s)) => crate::t!("Insertion point for %{symbol} (on a wire to break it):", symbol = symbol_title(s.title)).into_owned(),
            _ => String::new(),
        }
    }
    fn on_point(&mut self, pt: DVec3) -> CmdResult {
        if !self.picking || self.chosen.is_none() {
            return CmdResult::NeedPoint;
        }
        let (o, at) = self.place(dv3(pt));
        self.q.push(Request::ComponentDialog { symbol: o.block, at })
    }
    fn on_enter(&mut self) -> CmdResult {
        CmdResult::Cancel
    }
    fn on_preview_wires(&mut self, pt: DVec3) -> Vec<WireModel> {
        if !self.picking || self.chosen.is_none() {
            return Vec::new();
        }
        let (o, at) = self.place(dv3(pt));
        preview(&moved(&o.prims, at, self.scale))
    }
    fn point_step_details(&self) -> Option<&dyn crate::command::PointStepDetails> {
        Some(self)
    }
    fn dialog_command(&self) -> Option<&dyn crate::command::DialogCommand> {
        Some(self)
    }
    fn dialog_command_mut(&mut self) -> Option<&mut dyn crate::command::DialogCommand> {
        Some(self)
    }
}

impl crate::command::PointStepDetails for ComponentPick {
    /// O ponto de inserção é o do cursor, sem o encaixe a objetos (OSNAP), o
    /// rastreamento e o Orto/Polar do AutoCAD: quem encaixa o componente no fio
    /// ou no degrau é [`snap_point`], como no AutoCAD Electrical. Com o OSNAP
    /// ligado, o Ponto médio do trilho (a reta inteira está na mira) levava o
    /// clique feito perto do trilho, na altura de um degrau, para o meio do
    /// trilho: a bobina entrava vertical, dezenas de unidades abaixo do clique.
    fn wants_raw_point(&self) -> bool {
        self.picking
    }
}

impl crate::command::DialogCommand for ComponentPick {
    fn modal_dialog(&self) -> Option<DialogDef> {
        (!self.picking).then(|| self.menu())
    }
    fn on_dialog_response(&mut self, response: DialogResponse) -> CmdResult {
        if let DialogResponse::Submitted(values) = response {
            if let Some(i) = Answers::new(values).index("orient") {
                self.vertical = i == 1;
            }
        }
        if self.chosen.is_none() {
            return CmdResult::Cancel;
        }
        self.picking = true;
        CmdResult::NeedPoint
    }
    fn on_dialog_action(&mut self, e: DialogEvent) -> DialogActionResponse {
        if e.control_id == "orient" {
            if let Some(DialogValue::Choice { index, .. }) = e.value {
                self.vertical = index == 1;
                return DialogActionResponse::ReplaceDialog(Box::new(self.menu()));
            }
        }
        let action = if e.action == "click" { e.control_id.replacen("sym_", "sym:", 1) } else { e.action.clone() };
        if let Some(k) = action.strip_prefix("cat:").and_then(|k| k.parse::<usize>().ok()) {
            self.category = k.min(el::symbols::Category::ALL.len() - 1);
            return DialogActionResponse::ReplaceDialog(Box::new(self.menu()));
        }
        if let Some(name) = action.strip_prefix("sym:") {
            if let Some((s, _)) = el::symbols::find(name) {
                self.chosen = Some(s);
                return DialogActionResponse::Submit;
            }
        }
        DialogActionResponse::None
    }
}

fn start_component_in(app: &mut OpenCADStudio, i: usize, category: Option<el::symbols::Category>) -> Option<Task<Message>> {
    let snap = app.electrical_snapshot(i);
    let q = app.el_queue(i);
    start_with(app, i, Box::new(ComponentPick::new(q, &snap, category)))
}

// ── Caixa de diálogo Inserir / Editar componente ─────────────────────────

pub(super) struct ComponentDialog {
    /// O bloco a inserir (`HPB11`), ou o componente editado.
    symbol: String,
    at: P2,
    edit: Option<u64>,
    title: String,
    role: el::symbols::Role,
    terminal: bool,
    family: String,
    values: HashMap<String, String>,
    /// Tags dos pais da família (os filhos escolhem uma).
    parents: Vec<String>,
}

impl ComponentDialog {
    pub(super) fn insert(q: DocQueue, snap: &Snapshot, block: &str, at: P2) -> Dialog<ComponentDialog> {
        let s = &snap.schematic;
        let (sym, vertical) = el::symbols::find(block).expect("library symbol");
        let o = sym.oriented(vertical);
        let scale = s.settings.symbol_scale;
        let mid = at.add(o.pins[0].add(o.pins[1]).scale(scale / 2.0));
        let family = sym.family(s.settings.standard == el::settings::Standard::Iec).to_string();
        let parents = parent_tags(s, &family);
        let tag = match sym.role {
            el::symbols::Role::Parent => {
                let taken = el::tags::taken(s.components.iter().filter(|c| c.role == el::symbols::Role::Parent).map(|c| c.tag.as_str()));
                if sym.category == el::symbols::Category::Terminals {
                    String::new()
                } else {
                    el::tags::allocate(&s.settings, &family, s.line_ref(mid), &taken)
                }
            }
            el::symbols::Role::Child => suggested_parent(s, &family, mid).or_else(|| parents.first().cloned()).unwrap_or_default(),
        };
        let mut values = HashMap::new();
        values.insert("TAG".to_string(), tag);
        let (n1, n2) = match (sym.category, sym.contact) {
            (el::symbols::Category::Terminals, _) => ("1", ""),
            (_, Some(el::symbols::Contact::No)) => ("13", "14"),
            (_, Some(el::symbols::Contact::Nc)) => ("11", "12"),
            (el::symbols::Category::RelaysContacts, None) | (el::symbols::Category::Timers, None) => ("A1", "A2"),
            _ => ("", ""),
        };
        values.insert("TERM01".into(), n1.into());
        values.insert("TERM02".into(), n2.into());
        values.insert("LOC".into(), s.settings.location.clone());
        values.insert("INST".into(), s.settings.installation.clone());
        Dialog::new(q, ComponentDialog {
            symbol: o.block,
            at,
            edit: None,
            title: crate::t!("Insert Component: %{symbol}", symbol = symbol_title(sym.title)).into_owned(),
            role: sym.role,
            terminal: sym.category == el::symbols::Category::Terminals,
            family,
            values,
            parents,
        })
    }

    pub(super) fn edit(q: DocQueue, snap: &Snapshot, key: u64) -> Option<Dialog<ComponentDialog>> {
        let s = &snap.schematic;
        let c = s.components.iter().find(|c| c.key == key)?;
        let mut values = HashMap::new();
        values.insert("TAG".to_string(), c.tag.clone());
        for (k, v) in [("DESC1", &c.desc[0]), ("DESC2", &c.desc[1]), ("DESC3", &c.desc[2]), ("MFG", &c.mfg), ("CAT", &c.cat), ("LOC", &c.loc), ("INST", &c.inst), ("RATING1", &c.rating), ("TAGSTRIP", &c.strip)] {
            values.insert(k.to_string(), v.clone());
        }
        for (k, n) in c.pin_numbers.iter().enumerate().take(2) {
            values.insert(format!("TERM0{}", k + 1), n.clone());
        }
        Some(Dialog::new(q, ComponentDialog {
            symbol: c.symbol.clone(),
            at: c.at,
            edit: Some(key),
            title: crate::t!("Edit Component: %{tag}", tag = if c.tag.is_empty() { c.symbol.as_str() } else { c.tag.as_str() }).into_owned(),
            role: c.role,
            terminal: c.is_terminal(),
            family: c.family.clone(),
            values,
            parents: parent_tags(s, &c.family),
        }))
    }

    fn v(&self, k: &str) -> &str {
        self.values.get(k).map(String::as_str).unwrap_or("")
    }
}

/// O pai sugerido a um contato novo: a bobina (pai da mesma família) no mesmo
/// degrau do ponto de inserção; com mais de uma no degrau, a mais próxima.
/// Fora de um degrau, ou sem pai nele, não há sugestão (fica o primeiro da lista).
pub(super) fn suggested_parent(s: &el::model::Schematic, family: &str, mid: P2) -> Option<String> {
    let rung = s.line_ref(mid)?;
    s.components
        .iter()
        .filter(|c| c.role == el::symbols::Role::Parent && !c.is_terminal() && c.family.eq_ignore_ascii_case(family) && !c.tag.is_empty())
        .filter(|c| s.component_ref(c) == Some(rung))
        .min_by(|a, b| a.at.dist(mid).total_cmp(&b.at.dist(mid)))
        .map(|c| c.tag.clone())
}

fn parent_tags(s: &el::model::Schematic, family: &str) -> Vec<String> {
    let mut v: Vec<String> = s
        .components
        .iter()
        .filter(|c| c.role == el::symbols::Role::Parent && !c.is_terminal() && c.family.eq_ignore_ascii_case(family) && !c.tag.is_empty())
        .map(|c| c.tag.clone())
        .collect();
    v.sort();
    v.dedup();
    v
}

impl OneDialog for ComponentDialog {
    fn name(&self) -> &'static str {
        if self.edit.is_some() { "AEEDITCOMPONENT" } else { "AECOMPONENT" }
    }
    fn def(&self) -> DialogDef {
        let mut tag = vec![text("TAG", &if self.terminal { crate::t!("Terminal number").into_owned() } else { crate::tr!("electrical-cmd", "tag") }, self.v("TAG"))];
        if self.role == el::symbols::Role::Child && !self.parents.is_empty() {
            let opts: Vec<&str> = self.parents.iter().map(String::as_str).collect();
            let at = self.parents.iter().position(|t| t == self.v("TAG")).unwrap_or(0);
            tag.push(choice("parent", &crate::t!("Parent"), &opts, at));
        }
        if self.terminal {
            tag.push(text("TAGSTRIP", &crate::t!("Terminal strip"), self.v("TAGSTRIP")));
        }
        tag.push(DialogControl::Label { id: "family".into(), text: crate::t!("Family: %{family}", family = self.family).into_owned(), align_h: None });
        let mut rows = vec![
            fields("tag", &crate::t!("Component tag"), tag),
            fields(
                "desc",
                &crate::tr!("electrical-cmd", "description"),
                vec![text("DESC1", &crate::t!("Line 1"), self.v("DESC1")), text("DESC2", &crate::t!("Line 2"), self.v("DESC2")), text("DESC3", &crate::t!("Line 3"), self.v("DESC3"))],
            ),
            fields(
                "catalog",
                &crate::t!("Catalog data"),
                vec![text("MFG", &crate::t!("Manufacturer"), self.v("MFG")), text("CAT", &crate::t!("Catalog"), self.v("CAT")), text("RATING1", &crate::t!("Rating"), self.v("RATING1"))],
            ),
            fields(
                "location",
                &crate::t!("Installation / Location"),
                vec![text("INST", &crate::t!("Installation"), self.v("INST")), text("LOC", &crate::tr!("electrical-cmd", "location"), self.v("LOC"))],
            ),
        ];
        if !self.terminal {
            rows.push(fields("pins", &crate::t!("Pins"), vec![text("TERM01", &crate::t!("Pin 1"), self.v("TERM01")), text("TERM02", &crate::t!("Pin 2"), self.v("TERM02"))]));
        }
        dialog(&self.title, rows, 460.0)
    }
    fn action(&mut self, e: DialogEvent) -> DialogActionResponse {
        if e.control_id == "parent" {
            if let Some(DialogValue::Choice { text, .. }) = e.value {
                return DialogActionResponse::UpdateValues([("TAG".to_string(), DialogValue::Text(text))].into_iter().collect());
            }
        }
        DialogActionResponse::None
    }
    fn answer(&mut self, q: &DocQueue, a: Answers) -> CmdResult {
        let tag_attr = match self.role {
            el::symbols::Role::Parent => "TAG1",
            el::symbols::Role::Child => "TAG2",
        };
        let mut values: Vec<(String, String)> = Vec::new();
        let tag = a.text("TAG").unwrap_or_default().trim().to_string();
        if self.terminal {
            // O número de um borne também é o seu número de pino.
            values.push(("TERM01".into(), tag.clone()));
        }
        values.push((tag_attr.into(), tag));
        for k in ["DESC1", "DESC2", "DESC3", "MFG", "CAT", "RATING1", "INST", "LOC", "TAGSTRIP", "TERM01", "TERM02"] {
            if self.terminal && k == "TERM01" {
                continue;
            }
            if let Some(v) = a.text(k) {
                values.push((k.into(), v));
            }
        }
        match self.edit {
            Some(key) => q.push(Request::EditComponent { key, values }),
            None => {
                values.push(("FAMILY".into(), self.family.clone()));
                q.push(Request::InsertComponent { symbol: self.symbol.clone(), at: self.at, values })
            }
        }
    }
}

// ── Seleção de objetos ───────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq)]
enum PickFor {
    Edit,
    Erase,
    Toggle,
    FixTag,
    EditWireNo,
    FixWireNo,
    EraseWireNo,
}

struct PickCmd {
    q: DocQueue,
    what: PickFor,
    picked: Vec<u64>,
}

impl PickCmd {
    fn many(&self) -> bool {
        matches!(self.what, PickFor::Erase | PickFor::EraseWireNo)
    }
}

impl CadCommand for PickCmd {
    fn name(&self) -> &'static str {
        match self.what {
            PickFor::Edit => "AEEDITCOMPONENT",
            PickFor::Erase => "AEERASECOMP",
            PickFor::Toggle => "AETOGGLENONC",
            PickFor::FixTag => "AEFIXTAG",
            PickFor::EditWireNo => "AEEDITWIRENO",
            PickFor::FixWireNo => "AEFIXWIRENO",
            PickFor::EraseWireNo => "AEERASEWIRENUM",
        }
    }
    fn prompt(&self) -> String {
        match self.what {
            PickFor::Edit => crate::t!("Select component:").into(),
            PickFor::Erase => crate::t!("Select components to erase (%{count} selected, Enter to finish):", count = self.picked.len()).into(),
            PickFor::Toggle => crate::t!("Select a contact to toggle NO/NC:").into(),
            PickFor::FixTag => crate::t!("Select a component to fix or release its tag:").into(),
            PickFor::EditWireNo => crate::t!("Select wire number:").into(),
            PickFor::FixWireNo => crate::t!("Select a wire number to fix or release:").into(),
            PickFor::EraseWireNo => crate::t!("Select wire numbers to erase (%{count} selected, Enter to finish, A for all):", count = self.picked.len()).into(),
        }
    }
    fn needs_entity_pick(&self) -> bool {
        true
    }
    fn on_point(&mut self, _pt: DVec3) -> CmdResult {
        CmdResult::NeedPoint
    }
    fn on_entity_pick(&mut self, handle: Handle, _pt: DVec3) -> CmdResult {
        if handle == Handle::NULL {
            return CmdResult::NeedPoint;
        }
        let key = handle.value();
        match self.what {
            PickFor::Edit => self.q.push(Request::EditDialog(key)),
            PickFor::Toggle => self.q.push(Request::ToggleNoNc(key)),
            PickFor::FixTag => self.q.push(Request::FixTag(key)),
            PickFor::EditWireNo => self.q.push(Request::EditWireNumberDialog(key)),
            PickFor::FixWireNo => self.q.push(Request::FixWireNumber(key)),
            PickFor::Erase | PickFor::EraseWireNo => {
                if !self.picked.contains(&key) {
                    self.picked.push(key);
                }
                CmdResult::NeedPoint
            }
        }
    }
    fn on_enter(&mut self) -> CmdResult {
        if !self.many() || self.picked.is_empty() {
            return CmdResult::Cancel;
        }
        let keys = std::mem::take(&mut self.picked);
        match self.what {
            PickFor::Erase => self.q.push(Request::EraseComponents(keys)),
            _ => self.q.push(Request::EraseWireNumbers(Some(keys))),
        }
    }
    fn on_text_input(&mut self, t: &str) -> Option<CmdResult> {
        let all = |t: &str| t.eq_ignore_ascii_case("A") || t.eq_ignore_ascii_case(&crate::tr!("electrical-cmd", "all-keyword"));
        if self.what == PickFor::EraseWireNo && all(t.trim()) {
            return Some(self.q.push(Request::EraseWireNumbers(None)));
        }
        None
    }
}

fn pick(app: &mut OpenCADStudio, i: usize, what: PickFor) -> Option<Task<Message>> {
    // Um componente já selecionado é tomado de imediato.
    let selected: Vec<u64> = app.tabs[i].scene.session.selection_set.selected.iter().map(|h| h.value()).collect();
    if !selected.is_empty() {
        let snap = app.electrical_snapshot(i);
        let comps: Vec<u64> = selected.iter().copied().filter(|k| snap.schematic.components.iter().any(|c| c.key == *k)).collect();
        let nums: Vec<u64> = selected.iter().copied().filter(|k| snap.wire_numbers.iter().any(|n| n.handle.value() == *k)).collect();
        let r = match what {
            PickFor::Erase if !comps.is_empty() => Some(Request::EraseComponents(comps)),
            PickFor::EraseWireNo if !nums.is_empty() => Some(Request::EraseWireNumbers(Some(nums))),
            PickFor::Edit if comps.len() == 1 => Some(Request::EditDialog(comps[0])),
            _ => None,
        };
        if let Some(r) = r {
            app.tabs[i].scene.session.selection_set.selected.clear();
            app.electrical(i, r);
            return Some(Task::none());
        }
    }
    let q = app.el_queue(i);
    start_with(app, i, Box::new(PickCmd { q, what, picked: Vec::new() }))
}

// ── AERUNG ───────────────────────────────────────────────────────────────

struct RungCmd(DocQueue, Vec<el::ladder::Ladder>);

impl CadCommand for RungCmd {
    fn name(&self) -> &'static str {
        "AERUNG"
    }
    fn prompt(&self) -> String {
        crate::t!("Pick the rung position inside a ladder:").into()
    }
    fn on_point(&mut self, pt: DVec3) -> CmdResult {
        self.0.push(Request::AddRung(dv3(pt)))
    }
    fn on_enter(&mut self) -> CmdResult {
        CmdResult::Cancel
    }
    fn on_preview_wires(&mut self, pt: DVec3) -> Vec<WireModel> {
        let q = dv3(pt);
        self.1
            .iter()
            .find_map(|l| l.rung_at(q).map(|r| (l, r)))
            .map(|(l, r)| {
                let y = l.rung_y(r);
                preview(&[Prim::Line { a: p(l.origin.x, y), b: p(l.origin.x + l.width, y) }])
            })
            .unwrap_or_default()
    }
}

// ── AEWIRE ───────────────────────────────────────────────────────────────

struct WireCmd {
    q: DocQueue,
    last: Option<P2>,
    targets: Vec<P2>,
    /// Segmentos de fio sobre os quais um ponto cai.
    segments: Vec<(P2, P2)>,
    drawn: bool,
    layer: String,
}

impl WireCmd {
    /// Um pino ou ponta de fio próximo; senão, o ponto mais próximo de um fio sob
    /// o cursor; senão, o próprio cursor.
    fn snap(&self, q: P2) -> P2 {
        if let Some(t) = self.targets.iter().copied().filter(|t| t.dist(q) <= 1.5).min_by(|a, b| a.dist(q).total_cmp(&b.dist(q))) {
            return t;
        }
        self.segments
            .iter()
            .filter_map(|(a, b)| {
                let (d, t) = el::geom::seg_dist(q, *a, *b);
                (d <= 1.0).then(|| (d, a.add(b.sub(*a).scale(t))))
            })
            .min_by(|x, y| x.0.total_cmp(&y.0))
            .map(|(_, at)| at)
            .unwrap_or(q)
    }
    /// O trajeto ortogonal de `a` até `b`: na horizontal, depois para cima ou para baixo.
    fn run(a: P2, b: P2) -> Vec<(P2, P2)> {
        let corner = p(b.x, a.y);
        [(a, corner), (corner, b)].into_iter().filter(|(x, y)| !x.approx(*y, el::model::TOL)).collect()
    }
    fn finish(&mut self) -> CmdResult {
        // Os pontos entram no passo de desfazer dos fios.
        if self.drawn { self.q.push_following(Request::DotTees) } else { CmdResult::Cancel }
    }
}

impl CadCommand for WireCmd {
    fn name(&self) -> &'static str {
        "AEWIRE"
    }
    fn prompt(&self) -> String {
        if self.last.is_none() { crate::t!("Start wire at:").into() } else { crate::t!("To point (Enter to finish):").into() }
    }
    fn on_point(&mut self, pt: DVec3) -> CmdResult {
        let q = self.snap(dv3(pt));
        let Some(a) = self.last.replace(q) else { return CmdResult::NeedPoint };
        let lines: Vec<document::EntityType> = Self::run(a, q)
            .into_iter()
            .map(|(x, y)| {
                let mut l = document::entities::Line::from_points(document::types::Vector3::new(x.x, x.y, 0.0), document::types::Vector3::new(y.x, y.y, 0.0));
                l.common.layer = self.layer.clone();
                let mut e = document::EntityType::Line(l);
                super::drawing::stamp_id(&mut e, "WIRE");
                e
            })
            .collect();
        if lines.is_empty() {
            return CmdResult::NeedPoint;
        }
        self.drawn = true;
        self.targets.push(q);
        self.segments.extend(Self::run(a, q));
        CmdResult::Edit(DocumentEdit::CommitEntities(lines))
    }
    fn on_preview_wires(&mut self, pt: DVec3) -> Vec<WireModel> {
        let q = self.snap(dv3(pt));
        let mut prims: Vec<Prim> = self.last.map(|a| Self::run(a, q).into_iter().map(|(a, b)| Prim::Line { a, b }).collect()).unwrap_or_default();
        if self.targets.iter().any(|t| t.approx(q, 1e-9)) {
            prims.push(Prim::Circle { c: q, r: 1.0 });
        }
        preview(&prims)
    }
    fn on_enter(&mut self) -> CmdResult {
        self.finish()
    }
    fn on_escape(&mut self) -> CmdResult {
        self.finish()
    }
    fn commit_preferences(&self) -> Option<&dyn crate::command::CommitPreferences> {
        Some(self)
    }
}

impl crate::command::CommitPreferences for WireCmd {
    fn preserve_commit_layer(&self) -> bool {
        true
    }
}

fn start_wire(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    if super::drawing::ensure_layers(&mut app.tabs[i].scene.session.document) {
        app.sync_layer_panel(i);
    }
    let snap = app.electrical_snapshot(i);
    let s = &snap.schematic;
    let mut targets: Vec<P2> = s.components.iter().flat_map(|c| c.pins.iter().copied()).collect();
    targets.extend(s.wires.iter().flat_map(|w| [w.a, w.b]));
    let segments = s.wires.iter().map(|w| (w.a, w.b)).collect();
    let layer = s.settings.wire_layers.first().cloned().unwrap_or_else(|| "WIRES".into());
    let q = app.el_queue(i);
    start_with(app, i, Box::new(WireCmd { q, last: None, targets, segments, drawn: false, layer }))
}

// ── AEWIRENO ─────────────────────────────────────────────────────────────

struct WireNumbers;

impl OneDialog for WireNumbers {
    fn name(&self) -> &'static str {
        "AEWIRENO"
    }
    fn def(&self) -> DialogDef {
        dialog(
            &crate::t!("Sequential Wire Numbers"),
            vec![
                DialogRow::single(DialogControl::RadioGroup {
                    id: "scope".into(),
                    label: crate::tr!("electrical-cmd", "wires"),
                    options: vec![crate::t!("New wires only").into(), crate::t!("All wires (renumber)").into()],
                    default_index: 0,
                    horizontal: false,
                }),
                DialogRow::single(check("fixed", &crate::t!("Insert as fixed"), false)),
                DialogRow::single(DialogControl::InfoText {
                    text: crate::t!("Numbering follows the drawing properties (line reference or sequential, format, suffixes).").into(),
                    align_h: None,
                }),
            ],
            380.0,
        )
    }
    fn answer(&mut self, q: &DocQueue, a: Answers) -> CmdResult {
        q.push(Request::WireNumbers { all: a.index("scope") == Some(1), fixed: a.flag("fixed").unwrap_or(false) })
    }
}

pub(super) struct WireNumberDialog {
    key: u64,
    text: String,
    fixed: bool,
}

impl WireNumberDialog {
    pub(super) fn new(q: DocQueue, key: u64, text: &str, fixed: bool) -> Dialog<WireNumberDialog> {
        Dialog::new(q, WireNumberDialog { key, text: text.into(), fixed })
    }
}

impl OneDialog for WireNumberDialog {
    fn name(&self) -> &'static str {
        "AEEDITWIRENO"
    }
    fn def(&self) -> DialogDef {
        dialog(
            &crate::t!("Edit Wire Number"),
            vec![fields("wire", &crate::t!("Wire number"), vec![text("text", &crate::t!("Wire number"), &self.text), check("fixed", &crate::t!("Fixed"), self.fixed)])],
            320.0,
        )
    }
    fn answer(&mut self, q: &DocQueue, a: Answers) -> CmdResult {
        q.push(Request::EditWireNumber { key: self.key, text: a.text("text").unwrap_or_else(|| self.text.clone()), fixed: a.flag("fixed").unwrap_or(self.fixed) })
    }
}

// ── Relatórios e auditoria ───────────────────────────────────────────────

struct ReportOptions(Option<el::reports::ReportKind>);

impl OneDialog for ReportOptions {
    fn name(&self) -> &'static str {
        if self.0 == Some(el::reports::ReportKind::MissingCatalog) { "AEMISSINGCATREPORT" } else { "AESCHEMATICREPORT" }
    }
    fn def(&self) -> DialogDef {
        let kinds = el::reports::ReportKind::ALL;
        let mut rows = Vec::new();
        if self.0.is_none() {
            rows.push(DialogRow::single(DialogControl::ListBox {
                id: "kind".into(),
                label: crate::tr!("electrical-cmd", "report"),
                options: kinds.iter().map(|k| report_title(*k)).collect(),
                default_selected: vec![0],
                multi_select: false,
                height: Some(130.0),
            }));
        }
        rows.push(DialogRow::single(DialogControl::FilePicker {
            id: "csv".into(),
            label: crate::t!("Save as CSV (optional)").into(),
            default_path: String::new(),
            filter_name: "CSV".into(),
            extensions: vec!["csv".into()],
            save: true,
        }));
        let title = if self.0.is_none() { crate::t!("Schematic Reports") } else { crate::t!("Missing Catalog Data") };
        let mut d = dialog(&title, rows, 420.0);
        d.submit_label = crate::tr!("electrical-cmd", "display");
        d
    }
    fn answer(&mut self, q: &DocQueue, a: Answers) -> CmdResult {
        let kind = self.0.unwrap_or_else(|| el::reports::ReportKind::ALL[a.index("kind").unwrap_or(0).min(4)]);
        q.push(Request::Report { kind, csv: a.text("csv") })
    }
}

/// Um relatório ou as ocorrências da auditoria, mostrados numa caixa de diálogo.
pub(super) struct ReportView {
    title: String,
    rows: Vec<DialogRow>,
    keys: Vec<Option<u64>>,
    chosen: Option<u64>,
    /// Larguras relativas das colunas da tabela e a largura da caixa (relatórios).
    columns: Option<(Vec<u16>, f32)>,
}

/// O id da tabela de um relatório na caixa de diálogo.
pub(super) const REPORT_TABLE: &str = "report";
/// Largura média estimada de um caractere numa célula da tabela (texto 12).
const REPORT_CHAR_W: f32 = 8.0;
/// Preenchimento, borda e folga de uma célula.
const REPORT_CELL_PAD: f32 = 22.0;

/// As larguras relativas das colunas de um relatório, pelo texto mais longo de
/// cada uma (cabeçalho ou célula), e a largura da caixa que dá a cada coluna o
/// espaço desse texto. A caixa fica entre 560 e 1500 px; nos relatórios muito
/// largos as colunas dividem o espaço na mesma proporção.
pub(super) fn report_columns(headers: &[String], rows: &[Vec<String>]) -> (Vec<u16>, f32) {
    let chars: Vec<usize> = (0..headers.len())
        .map(|k| {
            std::iter::once(&headers[k])
                .chain(rows.iter().filter_map(|r| r.get(k)))
                .map(|t| t.chars().count())
                .max()
                .unwrap_or(0)
                .clamp(3, 48)
        })
        .collect();
    let need: Vec<f32> = chars.iter().map(|&n| n as f32 * REPORT_CHAR_W + REPORT_CELL_PAD).collect();
    // O pixel de cada coluna vira o seu peso: a proporção é a das larguras necessárias.
    let widths = need.iter().map(|w| w.round() as u16).collect();
    // 28 px do preenchimento da caixa (14 de cada lado).
    let dialog = (need.iter().sum::<f32>() + 28.0).clamp(560.0, 1500.0);
    (widths, dialog)
}

impl ReportView {
    pub(super) fn report(q: DocQueue, r: &el::reports::Report) -> Dialog<ReportView> {
        // A coluna TYPE do relatório Componentes contém o papel, uma palavra a traduzir.
        let role = r.header.iter().position(|h| h == "TYPE");
        let rows: Vec<Vec<String>> = r
            .rows
            .iter()
            .map(|row| {
                row.iter()
                    .enumerate()
                    .map(|(k, cell)| match (Some(k) == role, cell.as_str()) {
                        (true, "Parent") => crate::tr!("electrical-cmd", "role-parent"),
                        (true, "Child") => crate::tr!("electrical-cmd", "role-child"),
                        _ => cell.clone(),
                    })
                    .collect()
            })
            .collect();
        let headers: Vec<String> = r.header.iter().map(|h| report_header(h)).collect();
        // Cada coluna na largura do seu texto, para nada se sobrepor.
        let columns = report_columns(&headers, &rows);
        let rows = vec![
            DialogRow::single(DialogControl::StyledText { text: crate::t!("%{count} row(s)", count = r.rows.len()).into(), style: TextStyle::Muted, align_h: None }),
            DialogRow::single(DialogControl::Table {
                id: REPORT_TABLE.into(),
                label: None,
                headers,
                rows,
                allow_add: false,
                allow_delete: false,
            }),
        ];
        Dialog::new(q, ReportView { title: report_title(r.kind), rows, keys: Vec::new(), chosen: None, columns: Some(columns) })
    }

    pub(super) fn audit(q: DocQueue, issues: &[el::audit::Issue]) -> Dialog<ReportView> {
        let label = |i: &el::audit::Issue| {
            let sev = match i.severity {
                el::audit::Severity::Error => crate::tr!("electrical-cmd", "error"),
                el::audit::Severity::Warning => crate::tr!("electrical-cmd", "warning"),
                el::audit::Severity::Info => crate::t!("Info").into_owned(),
            };
            audit_label(&sev, i)
        };
        let mut rows = vec![DialogRow::single(DialogControl::StyledText {
            text: if issues.is_empty() { crate::t!("No problems found.").into() } else { crate::t!("%{count} issue(s). Double-click one to zoom to it.", count = issues.len()).into() },
            style: if issues.is_empty() { TextStyle::Success } else { TextStyle::Warning },
            align_h: None,
        })];
        if !issues.is_empty() {
            rows.push(DialogRow::single(DialogControl::ListBox {
                id: "issues".into(),
                label: crate::t!("Issues").into(),
                options: issues.iter().map(label).collect(),
                default_selected: Vec::new(),
                multi_select: false,
                height: Some(320.0),
            }));
        }
        Dialog::new(q, ReportView { title: crate::t!("Electrical Audit").into(), rows, keys: issues.iter().map(|i| i.key).collect(), chosen: None, columns: None })
    }
}

impl OneDialog for ReportView {
    fn name(&self) -> &'static str {
        "AEAUDIT"
    }
    fn def(&self) -> DialogDef {
        // Relatórios são tabelas largas, do tamanho das colunas; a auditoria é uma lista.
        let width = match &self.columns {
            Some((_, w)) => *w,
            None if self.keys.is_empty() => 1100.0,
            None => 760.0,
        };
        let mut d = dialog(&self.title, self.rows.clone(), width);
        if let Some((widths, _)) = &self.columns {
            d.column_widths.insert(REPORT_TABLE.into(), widths.clone());
        }
        if self.keys.is_empty() {
            d.submit_label = crate::tr!("electrical-cmd", "ok");
            d.cancel_label = String::new();
        } else {
            d.submit_label = crate::t!("Zoom to").into();
            d.cancel_label = crate::tr!("electrical-cmd", "close");
        }
        d
    }
    fn action(&mut self, e: DialogEvent) -> DialogActionResponse {
        if e.control_id == "issues" {
            if let Some(DialogValue::Choice { index, .. }) = e.value {
                self.chosen = self.keys.get(index).copied().flatten();
                if e.action == "double_click" {
                    return DialogActionResponse::Submit;
                }
            }
        }
        DialogActionResponse::None
    }
    fn answer(&mut self, q: &DocQueue, a: Answers) -> CmdResult {
        if let Some(i) = a.index("issues") {
            self.chosen = self.keys.get(i).copied().flatten().or(self.chosen);
        }
        match self.chosen {
            Some(k) => q.push(Request::ZoomTo(k)),
            None => CmdResult::Done,
        }
    }
}

// ── Tradução, na exibição, dos textos em inglês do motor ─────────────────
//
// O `ocs_electrical` nomeia suas categorias, símbolos, relatórios e constatações em
// inglês; eles são traduzidos aqui, na hora de mostrar, e o que for desconhecido é
// mostrado como está.

/// O título de uma categoria de símbolos.
pub(super) fn category_title(c: el::symbols::Category) -> String {
    match c.title() {
        "Push Buttons" => crate::tr!("electrical-cmd", "cat-push-buttons"),
        "Selector Switches" => crate::tr!("electrical-cmd", "cat-selector-switches"),
        "Limit Switches" => crate::tr!("electrical-cmd", "cat-limit-switches"),
        "Relays/Contacts" => crate::tr!("electrical-cmd", "cat-relays-contacts"),
        "Timers" => crate::tr!("electrical-cmd", "cat-timers"),
        "Motor Control" => crate::tr!("electrical-cmd", "cat-motor-control"),
        "Pilot Lights" => crate::tr!("electrical-cmd", "cat-pilot-lights"),
        "Fuses/Circuit Breakers" => crate::tr!("electrical-cmd", "cat-protection"),
        "Terminals/Connectors" => crate::tr!("electrical-cmd", "cat-terminals"),
        "Miscellaneous" => crate::tr!("electrical-cmd", "cat-miscellaneous"),
        other => other.to_string(),
    }
}

/// O título de um símbolo da biblioteca.
pub(super) fn symbol_title(title: &str) -> String {
    match title {
        "Push Button NO" => crate::tr!("electrical-cmd", "sym-pb-no"),
        "Push Button NC" => crate::tr!("electrical-cmd", "sym-pb-nc"),
        "Push Button NC (child)" => crate::tr!("electrical-cmd", "sym-pb-nc-child"),
        "Push Button NO (child)" => crate::tr!("electrical-cmd", "sym-pb-no-child"),
        "Emergency Stop NC" => crate::tr!("electrical-cmd", "sym-estop"),
        "Selector Switch NO" => crate::tr!("electrical-cmd", "sym-ss-no"),
        "Selector Switch NC" => crate::tr!("electrical-cmd", "sym-ss-nc"),
        "Selector Switch NO (child)" => crate::tr!("electrical-cmd", "sym-ss-no-child"),
        "Selector Switch NC (child)" => crate::tr!("electrical-cmd", "sym-ss-nc-child"),
        "Limit Switch NO" => crate::tr!("electrical-cmd", "sym-ls-no"),
        "Limit Switch NC" => crate::tr!("electrical-cmd", "sym-ls-nc"),
        "Relay Coil" => crate::tr!("electrical-cmd", "sym-relay-coil"),
        "Relay Contact NO" => crate::tr!("electrical-cmd", "sym-relay-no"),
        "Relay Contact NC" => crate::tr!("electrical-cmd", "sym-relay-nc"),
        "Timer Coil (on delay)" => crate::tr!("electrical-cmd", "sym-timer-coil"),
        "Timer Contact NO (timed close)" => crate::tr!("electrical-cmd", "sym-timer-no"),
        "Timer Contact NC (timed open)" => crate::tr!("electrical-cmd", "sym-timer-nc"),
        "Motor Starter Coil" => crate::tr!("electrical-cmd", "sym-ms-coil"),
        "Motor Starter Contact NO" => crate::tr!("electrical-cmd", "sym-ms-no"),
        "Motor Starter Contact NC" => crate::tr!("electrical-cmd", "sym-ms-nc"),
        "Overload Heater" => crate::tr!("electrical-cmd", "sym-ol-heater"),
        "Overload Contact NC" => crate::tr!("electrical-cmd", "sym-ol-nc"),
        "Motor" => crate::tr!("electrical-cmd", "sym-motor"),
        "Pilot Light" => crate::tr!("electrical-cmd", "sym-pilot"),
        "Fuse" => crate::tr!("electrical-cmd", "sym-fuse"),
        "Circuit Breaker" => crate::tr!("electrical-cmd", "sym-breaker"),
        "Horn / Buzzer" => crate::tr!("electrical-cmd", "sym-horn"),
        "Resistor" => crate::tr!("electrical-cmd", "sym-resistor"),
        "Generic Device" => crate::tr!("electrical-cmd", "sym-generic"),
        "Terminal (round)" => crate::tr!("electrical-cmd", "sym-terminal-round"),
        "Terminal (square)" => crate::tr!("electrical-cmd", "sym-terminal-square"),
        other => other.to_string(),
    }
}

/// O título de um relatório.
pub(super) fn report_title(kind: el::reports::ReportKind) -> String {
    use el::reports::ReportKind;
    match kind {
        ReportKind::BillOfMaterials => crate::tr!("electrical-cmd", "rpt-bom"),
        ReportKind::Component => crate::tr!("electrical-cmd", "rpt-component"),
        ReportKind::WireFromTo => crate::tr!("electrical-cmd", "rpt-wire-from-to"),
        ReportKind::Terminal => crate::tr!("electrical-cmd", "rpt-terminal"),
        ReportKind::MissingCatalog => crate::tr!("electrical-cmd", "missing-catalog-data"),
    }
}

/// O cabeçalho de uma coluna de relatório na tela (o CSV mantém o em inglês).
fn report_header(h: &str) -> String {
    match h {
        "ITEM" => crate::tr!("electrical-cmd", "hdr-item"),
        "QTY" => crate::tr!("electrical-cmd", "hdr-qty"),
        "MFG" => crate::tr!("electrical-cmd", "hdr-mfg"),
        "CATALOG" => crate::tr!("electrical-cmd", "hdr-catalog"),
        "DESCRIPTION" => crate::tr!("electrical-cmd", "hdr-description"),
        "TAGS" => crate::tr!("electrical-cmd", "hdr-tags"),
        "SYMBOL" => crate::tr!("electrical-cmd", "hdr-symbol"),
        "TYPE" => crate::tr!("electrical-cmd", "hdr-type"),
        "XREF" => crate::tr!("electrical-cmd", "hdr-xref"),
        "WIRENO" => crate::tr!("electrical-cmd", "hdr-wireno"),
        "FROM" => crate::tr!("electrical-cmd", "hdr-from"),
        "TO" => crate::tr!("electrical-cmd", "hdr-to"),
        "WIRE LAYER" => crate::tr!("electrical-cmd", "hdr-wire-layer"),
        "STRIP" => crate::tr!("electrical-cmd", "hdr-strip"),
        "TERMINAL" => crate::tr!("electrical-cmd", "hdr-terminal"),
        "CONNECTS TO" => crate::tr!("electrical-cmd", "hdr-connects-to"),
        other => other.to_string(),
    }
}

/// Uma linha da Auditoria elétrica: gravidade, descrição traduzida e, no fim e
/// entre parênteses, o código (útil para quem conhece os códigos do AutoCAD Electrical).
fn audit_label(severity: &str, i: &el::audit::Issue) -> String {
    format!("{severity}: {} ({})", audit_message(i), i.code)
}

/// A mensagem de uma constatação da auditoria, refeita a partir do seu código e
/// dos valores que o texto em inglês carrega.
fn audit_message(i: &el::audit::Issue) -> String {
    let m = i.message.as_str();
    let localized = match i.code {
        "NO_TAG" => m.strip_suffix(" has no tag").map(|s| crate::t!("%{symbol} has no tag", symbol = s)),
        "DUP_TAG" => m.strip_prefix("Duplicate tag ").map(|t| crate::t!("Duplicate tag %{tag}", tag = t)),
        "NO_PARENT" => m.strip_suffix(" has no parent").and_then(|s| s.split_once(' ')).map(|(symbol, tag)| {
            let tag = if tag == "(untagged)" { crate::t!("(untagged)").into_owned() } else { tag.to_string() };
            crate::t!("%{symbol} %{tag} has no parent", symbol = symbol, tag = tag)
        }),
        "NO_CHILD" => m.strip_suffix(" has no contacts").map(|t| crate::t!("%{tag} has no contacts", tag = t)),
        "DUP_TERMINAL" => m.strip_prefix("Duplicate terminal ").map(|t| crate::t!("Duplicate terminal %{terminal}", terminal = t)),
        "OPEN_PIN" => m
            .strip_suffix(" is not connected")
            .and_then(|s| s.rsplit_once(" pin "))
            .map(|(name, pin)| crate::t!("%{name} pin %{pin} is not connected", name = name, pin = pin)),
        "DANGLING_WIRE" if m == "Wire end connects to nothing" => Some(crate::t!("Wire end connects to nothing")),
        "ZERO_WIRE" if m == "Zero-length wire" => Some(crate::t!("Zero-length wire")),
        "MIXED_WIRENO" => m
            .strip_prefix("One wire network carries several fixed numbers: ")
            .map(|n| crate::t!("One wire network carries several fixed numbers: %{numbers}", numbers = n)),
        "DUP_WIRENO" => m.strip_prefix("Wire number ").and_then(|s| s.strip_suffix(" networks")).and_then(|s| {
            if let Some((number, count)) = s.rsplit_once(" is fixed on ") {
                Some(crate::t!("Wire number %{number} is fixed on %{count} networks", number = number, count = count))
            } else {
                s.rsplit_once(" is on ").map(|(number, count)| crate::t!("Wire number %{number} is on %{count} networks", number = number, count = count))
            }
        }),
        _ => None,
    };
    localized.map(|s| s.into_owned()).unwrap_or_else(|| i.message.clone())
}

/// Um erro de `Settings::set`, traduzido.
fn setting_error(e: &str) -> String {
    if let Some(key) = e.strip_prefix("unknown setting '").and_then(|s| s.strip_suffix('\'')) {
        return crate::t!("unknown setting '%{key}'", key = key).into_owned();
    }
    let Some((key, rest)) = e.split_once(": ") else { return e.to_string() };
    let quoted = |s: &str| s.strip_suffix('\'').map(str::to_string);
    let localized = if let Some(v) = rest.strip_prefix("a positive number is expected, got '").and_then(quoted) {
        crate::t!("%{key}: a positive number is expected, got '%{value}'", key = key, value = v)
    } else if let Some(v) = rest.strip_prefix("a whole number is expected, got '").and_then(quoted) {
        crate::t!("%{key}: a whole number is expected, got '%{value}'", key = key, value = v)
    } else {
        match rest {
            "IEC or JIC" => crate::t!("%{key}: IEC or JIC", key = key),
            "R (line reference) or S (sequential)" => crate::t!("%{key}: R (line reference) or S (sequential)", key = key),
            "the format must contain %N" => crate::t!("%{key}: the format must contain %N", key = key),
            "ABOVE, INLINE or BELOW" => crate::t!("%{key}: ABOVE, INLINE or BELOW", key = key),
            _ => return e.to_string(),
        }
    };
    localized.into_owned()
}

// ── Registro ─────────────────────────────────────────────────────────────

fn start_component(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    start_component_in(app, i, None)
}

macro_rules! menu {
    ($f:ident, $name:literal, $cat:ident) => {
        fn $f(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
            start_component_in(app, i, Some(el::symbols::Category::$cat))
        }
        inventory::submit!(crate::app::commands::AppCommandStart::new(&[$name], $f));
    };
}

menu!(start_relays, "AERELAYMENU", RelaysContacts);
menu!(start_pushbuttons, "AEPUSHBUTTONSMENU", PushButtons);
menu!(start_selectors, "AESELECTORSWITCHMENU", SelectorSwitches);
menu!(start_limits, "AELIMITSWITCHMENU", LimitSwitches);
menu!(start_pilots, "AEPILOTLIGHTSMENU", PilotLights);
menu!(start_terminals, "AETERMINALMENU", Terminals);

macro_rules! picks {
    ($f:ident, $name:literal, $what:ident) => {
        fn $f(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
            pick(app, i, PickFor::$what)
        }
        inventory::submit!(crate::app::commands::AppCommandStart::new(&[$name], $f));
    };
}

picks!(start_edit, "AEEDITCOMPONENT", Edit);
picks!(start_erase, "AEERASECOMP", Erase);
picks!(start_toggle, "AETOGGLENONC", Toggle);
picks!(start_fixtag, "AEFIXTAG", FixTag);
picks!(start_edit_wireno, "AEEDITWIRENO", EditWireNo);
picks!(start_fix_wireno, "AEFIXWIRENO", FixWireNo);
picks!(start_erase_wireno, "AEERASEWIRENUM", EraseWireNo);

macro_rules! now {
    ($f:ident, $name:literal, $req:expr) => {
        fn $f(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
            app.electrical(i, $req);
            Some(Task::none())
        }
        inventory::submit!(crate::app::commands::AppCommandStart::new(&[$name], $f));
    };
}

now!(start_retag, "AERETAG", Request::Retag);
fn start_xref(app:&mut OpenCADStudio,_t:&str,i:usize)->Option<Task<Message>> {
    #[cfg(feature="electrical-project")]
    if let Some(task)=app.project_references(false){return Some(task);}
    app.electrical(i,Request::Xref);Some(Task::none())
}
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEXREF"], start_xref));
now!(start_dots, "AEDOTTEE", Request::DotTees);
now!(start_audit, "AEAUDIT", Request::Audit);

fn start_rung(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    let ladders = app.electrical_snapshot(i).schematic.ladders;
    if ladders.is_empty() {
        app.command_line.push_error(&crate::t!("No ladder in this drawing. Insert one with AELADDER first."));
        return Some(Task::none());
    }
    let q = app.el_queue(i);
    start_with(app, i, Box::new(RungCmd(q, ladders)))
}

fn start_wireno(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    let q = app.el_queue(i);
    start_with(app, i, Box::new(Dialog::new(q, WireNumbers)))
}

fn start_report(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    let q = app.el_queue(i);
    start_with(app, i, Box::new(Dialog::new(q, ReportOptions(None))))
}

fn start_missing_cat(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    let q = app.el_queue(i);
    start_with(app, i, Box::new(Dialog::new(q, ReportOptions(Some(el::reports::ReportKind::MissingCatalog)))))
}

inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEPROPERTIES"], start_properties));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AELADDER"], start_ladder));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AECOMPONENT"], start_component));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEWIRE"], start_wire));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AERUNG"], start_rung));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEWIRENO"], start_wireno));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AESCHEMATICREPORT"], start_report));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEMISSINGCATREPORT"], start_missing_cat));

#[cfg(test)]
mod interface_tests {
    use super::*;

    #[test]
    fn audit_line_shows_the_description_before_the_code() {
        let issue = el::audit::Issue {
            severity: el::audit::Severity::Warning,
            code: "DANGLING_WIRE",
            message: "Wire end connects to nothing".into(),
            at: None,
            key: None,
        };
        assert_eq!(audit_label("Warning", &issue), "Warning: Wire end connects to nothing (DANGLING_WIRE)");
    }

    fn wire(a: P2, b: P2, rail: bool) -> el::model::Wire {
        el::model::Wire { key: 0, a, b, rail, fixed: None, label: None, layer: "WIRES".into() }
    }

    /// Uma escada de 200 x 20 com topo em (0, 0): trilhos em x = 0 e x = 200.
    fn ladder(draw_rungs: bool) -> (Vec<el::model::Wire>, Vec<el::ladder::Ladder>) {
        let l = el::ladder::Ladder { origin: p(0.0, 0.0), width: 200.0, spacing: 20.0, rungs: 4, first_ref: 100, increment: 1, show_refs: true, draw_rungs, phases: 1 };
        let mut wires = vec![wire(p(0.0, 10.0), p(0.0, -70.0), true), wire(p(200.0, 10.0), p(200.0, -70.0), true)];
        if draw_rungs {
            wires.extend((0..4).map(|i| wire(p(0.0, l.rung_y(i)), p(200.0, l.rung_y(i)), false)));
        }
        (wires, vec![l])
    }

    /// A3: perto do trilho direito, no degrau 101, a bobina fica na horizontal,
    /// com ou sem o degrau desenhado; entre degraus o trilho ainda a atrai.
    #[test]
    fn a_component_near_the_rail_on_a_rung_stays_horizontal() {
        for drawn in [false, true] {
            let (wires, ladders) = ladder(drawn);
            // Mais perto do trilho (1) que da linha do degrau (2): horizontal, no
            // degrau, afastada do trilho (ver o teste seguinte).
            assert_eq!(snap_point(&wires, &ladders, p(199.0, -18.0), 3.0, false, 5.0), (false, p(190.0, -20.0)), "rungs drawn: {drawn}");
            // No meio do degrau, como antes.
            assert_eq!(snap_point(&wires, &ladders, p(100.0, -21.0), 3.0, false, 5.0), (false, p(100.0, -20.0)), "rungs drawn: {drawn}");
            // Entre dois degraus, sobre o trilho: vertical no trilho (um fusível no trilho).
            assert_eq!(snap_point(&wires, &ladders, p(199.0, -30.0), 3.0, false, 5.0), (true, p(200.0, -30.0)), "rungs drawn: {drawn}");
            // Longe de tudo: a orientação do menu.
            assert_eq!(snap_point(&wires, &ladders, p(100.0, -30.0), 3.0, true, 5.0), (true, p(100.0, -30.0)));
        }
        // Um fio vertical comum continua girando o símbolo.
        let (mut wires, ladders) = ladder(true);
        wires.push(wire(p(150.0, -20.0), p(150.0, -40.0), false));
        assert_eq!(snap_point(&wires, &ladders, p(151.0, -30.0), 3.0, false, 5.0), (true, p(150.0, -30.0)));
    }

    /// Bug 3 da revalidação de 12/12: um clique colado ao trilho, na linha de um
    /// degrau, punha a bobina no cruzamento, com o trilho passando por dentro
    /// dela. Como no AutoCAD Electrical, o componente entra no degrau: o centro
    /// fica a um comprimento do símbolo do trilho (meio símbolo até o pino, mais
    /// meio símbolo de fio), dos dois lados, com ou sem o degrau desenhado.
    #[test]
    fn a_click_against_the_rail_puts_the_component_inside_the_rung() {
        // Bobina de 10 de comprimento (meio comprimento 5): centro a 10 do trilho.
        for drawn in [false, true] {
            let (wires, ladders) = ladder(drawn);
            for (q, x) in [(0.5, 10.0), (-2.0, 10.0), (4.0, 10.0), (199.5, 190.0), (202.0, 190.0), (196.0, 190.0)] {
                let (vertical, at) = snap_point(&wires, &ladders, p(q, -41.0), 3.0, false, 5.0);
                assert_eq!((vertical, at), (false, p(x, -40.0)), "click at x = {q}, rungs drawn: {drawn}");
                // Nenhuma parte do símbolo (de at.x - 5 a at.x + 5) toca um trilho.
                assert!(at.x - 5.0 > 0.0 && at.x + 5.0 < 200.0);
            }
            // Já dentro do degrau, longe dos trilhos: fica onde foi clicado.
            assert_eq!(snap_point(&wires, &ladders, p(10.5, -40.0), 3.0, false, 5.0), (false, p(10.5, -40.0)));
            assert_eq!(snap_point(&wires, &ladders, p(150.0, -39.0), 3.0, false, 5.0), (false, p(150.0, -40.0)));
        }
        // A escala do símbolo conta: com o dobro do tamanho, o dobro da distância.
        let (wires, ladders) = ladder(false);
        assert_eq!(snap_point(&wires, &ladders, p(1.0, -20.0), 6.0, false, 10.0), (false, p(20.0, -20.0)));
        // Escada estreita demais para a folga: o símbolo fica no meio do degrau.
        let narrow = vec![el::ladder::Ladder { width: 15.0, ..ladders[0].clone() }];
        let rails = vec![wire(p(0.0, 10.0), p(0.0, -70.0), true), wire(p(15.0, 10.0), p(15.0, -70.0), true)];
        assert_eq!(snap_point(&rails, &narrow, p(1.0, -20.0), 3.0, false, 5.0), (false, p(7.5, -20.0)));
    }

    /// A12: cada coluna do relatório tem o espaço do seu texto mais longo.
    #[test]
    fn report_columns_fit_their_longest_text() {
        let headers: Vec<String> = ["TAG", "SÍMBOLO", "TIPO", "FABRICANTE", "CATÁLOGO", "REF. CRUZADA"].iter().map(|s| s.to_string()).collect();
        let rows = vec![["K101", "HCR1", "Filho", "-", "-", "2-103,3-104 4-105"].iter().map(|s| s.to_string()).collect::<Vec<_>>()];
        let (widths, dialog) = report_columns(&headers, &rows);
        assert_eq!(widths.len(), headers.len());
        let total: f32 = widths.iter().map(|w| *w as f32).sum();
        // 28 px de preenchimento da caixa; o resto vai para as colunas na proporção dos pesos.
        let inner = dialog - 28.0;
        for (k, h) in headers.iter().enumerate() {
            let longest = std::iter::once(h).chain(rows.iter().map(|r| &r[k])).map(|t| t.chars().count()).max().unwrap();
            let px = inner * widths[k] as f32 / total;
            assert!(px >= longest as f32 * REPORT_CHAR_W, "column {h}: {px} px for {longest} chars");
        }
        assert!(widths[3] > widths[0], "FABRICANTE is wider than TAG");
        assert!((560.0..=1500.0).contains(&dialog));
    }

    #[test]
    fn electrical_dialog_buttons_come_from_the_catalog() {
        let d = dialog_def("X");
        assert_eq!(d.cancel_label, crate::t!("Cancel"));
        assert_eq!(d.submit_label, crate::tr!("electrical-cmd", "ok"));
    }
}
