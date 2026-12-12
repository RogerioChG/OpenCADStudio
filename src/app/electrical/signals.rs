//! AESOURCE, AEDESTINATION, AEUPDATESIGREF e AEMULTIBUS executados no
//! desenho.
//!
//! Estes comandos rodam ao lado do resto da guia Elétrica: um passo
//! interativo enfileira um [`SigRequest`] no [`DocQueue`] do seu documento e
//! despacha o oculto `_AESIGAPPLY`, que tem a aplicação inteira à
//! mão.

use std::collections::HashMap;

use document::entities::Line;
use document::types::Vector3;
use document::EntityType;
use glam::DVec3;
use iced::Task;
use ocs_electrical as el;
use ocs_plugin_api::dialog::{DialogActionResponse, DialogControl, DialogDef, DialogEvent, DialogResponse, DialogRow, DialogValue};
use el::geom::{p, Prim, P2};
use el::signals::{Arrow, SignalKind};

use super::{drawing, DocQueue};
use crate::app::{Message, OpenCADStudio};
use crate::command::result::DocumentEdit;
use crate::command::{CadCommand, CmdResult};
use crate::scene::model::wire_model::WireModel;

/// O que um comando de sinal ou de barramento pede ao desenho.
#[derive(Debug, Clone)]
pub(super) enum SigRequest {
    /// Abre o diálogo de código de sinal para uma seta na ponta de fio `at`.
    Dialog { kind: SignalKind, at: P2, side: u8 },
    Insert { kind: SignalKind, at: P2, side: u8, code: String, desc: String },
    /// Atualiza o `XREF` e o `WIRENO` de todas as setas. `report` avisa quando
    /// nada muda; uma atualização que segue outro comando (AEWIRENO)
    /// fica quieta nesse caso, deixando a mensagem desse comando por último.
    Update { report: bool },
}

fn start_apply(app: &mut OpenCADStudio, _text: &str, _i: usize) -> Option<Task<Message>> {
    // Cada pedido roda no documento que o enfileirou.
    super::apply_queued(app);
    Some(Task::none())
}

inventory::submit!(crate::app::commands::AppCommandStart::internal(&["_AESIGAPPLY"], start_apply));

/// As setas de sinal de um desenho.
pub(super) fn read_arrows(doc: &document::Document) -> Vec<Arrow> {
    let mut out = Vec::new();
    for e in doc.entities() {
        let EntityType::Insert(ins) = e else { continue };
        let Some(kind) = el::signals::signal_kind(&ins.block_name) else { continue };
        let a = drawing::attributes(ins);
        let get = |t: &str| a.iter().find(|(k, _, _)| k == t).map(|(_, v, _)| v.clone()).unwrap_or_default();
        let at = a
            .iter()
            .find(|(k, _, _)| k.len() == 8 && k.starts_with('X') && k.ends_with("TERM01"))
            .map(|(_, _, q)| *q)
            .unwrap_or(p(ins.insert_point.x, ins.insert_point.y));
        out.push(Arrow { key: ins.common.handle.value(), kind, code: get("SIGCODE"), at, desc: get("DESC1"), xref: get("XREF"), wireno: get("WIRENO") });
    }
    out
}

/// Adiciona as ligações de sinal do desenho a um instantâneo, para que as redes de fio
/// continuem de cada seta de origem até seus destinos.
pub(super) fn augment(doc: &document::Document, snap: &mut drawing::Snapshot) {
    let links = el::signals::links(&read_arrows(doc));
    if snap.schematic.links != links {
        // Uma projeção externa pode alterar os sinais depois de ler a aba.
        // O índice será atualizado com as ligações deste instantâneo na consulta.
        snap.live_networks.take();
    }
    snap.schematic.links = links;
}

fn v3(q: P2) -> Vector3 {
    Vector3::new(q.x, q.y, 0.0)
}

fn dv3(q: DVec3) -> P2 {
    p(q.x, q.y)
}

fn preview(prims: &[Prim]) -> Vec<WireModel> {
    let f = |q: P2| [q.x as f32, q.y as f32, 0.0f32];
    prims
        .iter()
        .enumerate()
        .filter_map(|(k, q)| {
            let pts = match q {
                Prim::Line { a, b } => vec![f(*a), f(*b)],
                Prim::Poly { pts, .. } => pts.iter().chain(pts.first()).map(|q| f(*q)).collect(),
                _ => return None,
            };
            Some(WireModel::solid(format!("ae_sig_preview_{k}"), pts, WireModel::CYAN, false))
        })
        .collect()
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

fn text_of(v: Option<&DialogValue>) -> Option<String> {
    match v? {
        DialogValue::Text(s) => Some(s.clone()),
        DialogValue::Number(n) => Some(el::settings::fmt_num(*n)),
        DialogValue::Choice { text, .. } => Some(text.clone()),
        _ => None,
    }
}

fn num_of(v: Option<&DialogValue>) -> Option<f64> {
    match v? {
        DialogValue::Number(n) => Some(*n),
        DialogValue::Text(s) => s.trim().parse().ok(),
        _ => None,
    }
}

// ── AESOURCE / AEDESTINATION: a ponta do fio ─────────────────────────────

struct SignalPick {
    q: DocQueue,
    kind: SignalKind,
    wires: Vec<el::model::Wire>,
    scale: f64,
}

impl SignalPick {
    fn end(&self, q: P2) -> Option<(P2, u8)> {
        el::signals::wire_end(&self.wires, q, 3.0 * self.scale.max(0.5))
    }
}

impl CadCommand for SignalPick {
    fn name(&self) -> &'static str {
        match self.kind {
            SignalKind::Source => "AESOURCE",
            SignalKind::Destination => "AEDESTINATION",
        }
    }
    fn prompt(&self) -> String {
        match self.kind {
            SignalKind::Source => crate::t!("Select the wire end for the source arrow:").into_owned(),
            SignalKind::Destination => crate::t!("Select the wire end for the destination arrow:").into_owned(),
        }
    }
    fn on_point(&mut self, pt: DVec3) -> CmdResult {
        match self.end(dv3(pt)) {
            Some((at, side)) => self.q.push_signal(SigRequest::Dialog { kind: self.kind, at, side }),
            None => CmdResult::NeedPoint,
        }
    }
    fn on_enter(&mut self) -> CmdResult {
        CmdResult::Cancel
    }
    fn on_preview_wires(&mut self, pt: DVec3) -> Vec<WireModel> {
        let Some((at, side)) = self.end(dv3(pt)) else { return Vec::new() };
        let o = el::signals::arrow(self.kind, side);
        let prims: Vec<Prim> = o.prims.iter().map(|q| q.transformed(0.0, self.scale, at, true)).collect();
        preview(&prims)
    }
}

fn start_signal(app: &mut OpenCADStudio, i: usize, kind: SignalKind) -> Option<Task<Message>> {
    let snap = app.electrical_snapshot(i);
    if snap.schematic.wires.iter().all(|w| w.rail) {
        app.command_line.push_error(&crate::t!("No wire to put a signal arrow on. Draw one with AEWIRE first."));
        return Some(Task::none());
    }
    let scale = snap.schematic.settings.symbol_scale;
    let q = app.el_queue(i);
    start_with(app, i, Box::new(SignalPick { q, kind, wires: snap.schematic.wires, scale }))
}

fn start_source(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    start_signal(app, i, SignalKind::Source)
}

fn start_destination(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    start_signal(app, i, SignalKind::Destination)
}

// ── O diálogo de código de sinal ─────────────────────────────────────────

pub(super) struct SignalDialog {
    q: DocQueue,
    kind: SignalKind,
    at: P2,
    side: u8,
    code: String,
    desc: String,
    /// Códigos de origem oferecidos a um destino.
    codes: Vec<String>,
    chosen: usize,
    answered: bool,
}

impl SignalDialog {
    fn new(q: DocQueue, arrows: &[Arrow], kind: SignalKind, at: P2, side: u8) -> SignalDialog {
        let (codes, code) = match kind {
            SignalKind::Source => (Vec::new(), el::signals::next_code(arrows)),
            SignalKind::Destination => {
                let mut codes = el::signals::unmatched_sources(arrows);
                // Origens já em uso podem alimentar mais destinos.
                for a in arrows.iter().filter(|a| a.kind == SignalKind::Source && !a.code.trim().is_empty()) {
                    if !codes.iter().any(|c| c.eq_ignore_ascii_case(a.code.trim())) {
                        codes.push(a.code.trim().to_string());
                    }
                }
                let first = codes.first().cloned().unwrap_or_default();
                (codes, first)
            }
        };
        let desc = arrows.iter().find(|a| a.kind == SignalKind::Source && a.code.eq_ignore_ascii_case(&code)).map(|a| a.desc.clone()).unwrap_or_default();
        SignalDialog { q, kind, at, side, code, desc, codes, chosen: 0, answered: false }
    }

    fn def(&self) -> DialogDef {
        let text = |id: &str, label: &str, value: &str| DialogControl::Text { id: id.into(), label: label.into(), default: value.into() };
        let mut rows = Vec::new();
        if self.kind == SignalKind::Destination {
            if self.codes.is_empty() {
                rows.push(DialogRow::single(DialogControl::InfoText { text: crate::t!("No source arrow in this drawing yet: type the code the source will use.").into(), align_h: None }));
            } else {
                rows.push(DialogRow::single(DialogControl::Choice {
                    id: "codes".into(),
                    label: crate::t!("Source codes (unmatched first)").into(),
                    options: self.codes.clone(),
                    default_index: self.chosen,
                }));
            }
        }
        rows.push(DialogRow::single(text("code", &crate::t!("Code"), &self.code)));
        rows.push(DialogRow::single(text("desc", &crate::t!("Description"), &self.desc)));
        let title = match self.kind {
            SignalKind::Source => crate::t!("Signal - Source Code"),
            SignalKind::Destination => crate::t!("Signal - Destination Code"),
        };
        let mut d = super::commands::dialog_def(title);
        d.rows = rows;
        d.width = Some(380.0);
        d
    }
}

impl CadCommand for SignalDialog {
    fn name(&self) -> &'static str {
        match self.kind {
            SignalKind::Source => "AESOURCE",
            SignalKind::Destination => "AEDESTINATION",
        }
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

impl crate::command::DialogCommand for SignalDialog {
    fn modal_dialog(&self) -> Option<DialogDef> {
        (!self.answered).then(|| self.def())
    }
    fn on_dialog_response(&mut self, response: DialogResponse) -> CmdResult {
        self.answered = true;
        let DialogResponse::Submitted(values) = response else { return CmdResult::Cancel };
        let mut code = text_of(values.get("code")).unwrap_or_default().trim().to_string();
        if code.is_empty() {
            if let Some(DialogValue::Choice { text, .. }) = values.get("codes") {
                code = text.trim().to_string();
            }
        }
        let desc = text_of(values.get("desc")).unwrap_or_default();
        self.q.push_signal(SigRequest::Insert { kind: self.kind, at: self.at, side: self.side, code, desc })
    }
    fn on_dialog_action(&mut self, e: DialogEvent) -> DialogActionResponse {
        if e.control_id == "codes" {
            if let Some(DialogValue::Choice { index, text }) = e.value {
                self.chosen = index;
                self.code = text;
                if let Some(d) = text_of(e.current_values.get("desc")) {
                    self.desc = d;
                }
                return DialogActionResponse::ReplaceDialog(Box::new(self.def()));
            }
        }
        DialogActionResponse::None
    }
}

// ── AEMULTIBUS ───────────────────────────────────────────────────────────

struct BusCmd {
    q: DocQueue,
    wires: usize,
    spacing: f64,
    layer: String,
    /// O diálogo foi respondido e os pontos estão sendo escolhidos.
    picking: bool,
    /// O primeiro ponto escolhido, antes de se saber a direção do barramento.
    start: Option<P2>,
    /// Onde cada fio do barramento está agora.
    ends: Vec<P2>,
    drawn: bool,
}

impl BusCmd {
    fn run(&self, q: P2) -> Option<(Vec<(P2, P2)>, Vec<P2>)> {
        if !self.ends.is_empty() {
            return Some(el::signals::bus_run(&self.ends, q));
        }
        let s = self.start?;
        if s.approx(q, el::model::TOL) {
            return None;
        }
        Some(el::signals::bus_run(&el::signals::bus_starts(s, q, self.wires, self.spacing), q))
    }
    fn finish(&mut self) -> CmdResult {
        // Os pontos entram no passo de desfazer do barramento.
        if self.drawn { self.q.push_following(super::Request::DotTees) } else { CmdResult::Cancel }
    }
    fn def(&self) -> DialogDef {
        let num = |id: &str, label: &str, v: f64, min: f64| DialogControl::Number { id: id.into(), label: label.into(), default: v, min: Some(min), max: None, step: None };
        let mut d = super::commands::dialog_def(crate::t!("Multiple Wire Bus"));
        d.rows = vec![
            DialogRow::single(num("wires", &crate::t!("Number of wires"), self.wires as f64, 1.0)),
            DialogRow::single(num("spacing", &crate::t!("Spacing"), self.spacing, 0.01)),
            DialogRow::single(DialogControl::InfoText { text: crate::t!("After OK, pick the start of the first wire, then each corner; Enter ends the bus.").into(), align_h: None }),
        ];
        d.width = Some(360.0);
        d
    }
}

impl CadCommand for BusCmd {
    fn name(&self) -> &'static str {
        "AEMULTIBUS"
    }
    fn prompt(&self) -> String {
        match (self.picking, self.start) {
            (false, _) => String::new(),
            (true, None) => crate::t!("Start of the bus (first wire):").into(),
            (true, Some(_)) => crate::t!("To point (Enter to finish):").into(),
        }
    }
    fn on_point(&mut self, pt: DVec3) -> CmdResult {
        if !self.picking {
            return CmdResult::NeedPoint;
        }
        let q = dv3(pt);
        if self.start.is_none() {
            self.start = Some(q);
            return CmdResult::NeedPoint;
        }
        let Some((segs, ends)) = self.run(q) else { return CmdResult::NeedPoint };
        if segs.is_empty() {
            return CmdResult::NeedPoint;
        }
        self.ends = ends;
        self.drawn = true;
        let lines = segs
            .into_iter()
            .map(|(a, b)| {
                let mut l = Line::from_points(v3(a), v3(b));
                l.common.layer = self.layer.clone();
                let mut e = EntityType::Line(l);
                super::drawing::stamp_id(&mut e, "WIRE");
                e
            })
            .collect();
        CmdResult::Edit(DocumentEdit::CommitEntities(lines))
    }
    fn on_preview_wires(&mut self, pt: DVec3) -> Vec<WireModel> {
        if !self.picking {
            return Vec::new();
        }
        let prims: Vec<Prim> = self.run(dv3(pt)).map(|(segs, _)| segs.into_iter().map(|(a, b)| Prim::Line { a, b }).collect()).unwrap_or_default();
        preview(&prims)
    }
    fn on_enter(&mut self) -> CmdResult {
        self.finish()
    }
    fn on_escape(&mut self) -> CmdResult {
        self.finish()
    }
    fn dialog_command(&self) -> Option<&dyn crate::command::DialogCommand> {
        Some(self)
    }
    fn dialog_command_mut(&mut self) -> Option<&mut dyn crate::command::DialogCommand> {
        Some(self)
    }
    fn commit_preferences(&self) -> Option<&dyn crate::command::CommitPreferences> {
        Some(self)
    }
}

impl crate::command::CommitPreferences for BusCmd {
    fn preserve_commit_layer(&self) -> bool {
        true
    }
}

impl crate::command::DialogCommand for BusCmd {
    fn modal_dialog(&self) -> Option<DialogDef> {
        (!self.picking).then(|| self.def())
    }
    fn on_dialog_response(&mut self, response: DialogResponse) -> CmdResult {
        let DialogResponse::Submitted(values) = response else { return CmdResult::Cancel };
        if let Some(n) = num_of(values.get("wires")) {
            self.wires = (n.round() as usize).clamp(1, 64);
        }
        if let Some(s) = num_of(values.get("spacing")).filter(|s| *s > 0.0) {
            self.spacing = s;
        }
        self.picking = true;
        CmdResult::NeedPoint
    }
}

fn start_multibus(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    if drawing::ensure_layers(&mut app.tabs[i].scene.session.document) {
        app.sync_layer_panel(i);
    }
    let s = app.electrical_snapshot(i).schematic.settings;
    let layer = s.wire_layers.first().cloned().unwrap_or_else(|| "WIRES".into());
    // Barramentos trifásicos usam, por padrão, metade do espaçamento entre degraus.
    let spacing = if s.rung_spacing > 0.0 { s.rung_spacing / 2.0 } else { 10.0 };
    let q = app.el_queue(i);
    start_with(app, i, Box::new(BusCmd { q, wires: 3, spacing, layer, picking: false, start: None, ends: Vec::new(), drawn: false }))
}

fn start_update(app: &mut OpenCADStudio, _t: &str, i: usize) -> Option<Task<Message>> {
    #[cfg(feature="electrical-project")]
    if let Some(task)=app.project_references(true){return Some(task);}
    app.signal(i, SigRequest::Update { report: true });
    Some(Task::none())
}

inventory::submit!(crate::app::commands::AppCommandStart::new(&["AESOURCE"], start_source));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEDESTINATION"], start_destination));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEUPDATESIGREF"], start_update));
inventory::submit!(crate::app::commands::AppCommandStart::new(&["AEMULTIBUS"], start_multibus));

// ── Execução ─────────────────────────────────────────────────────────────

impl OpenCADStudio {
    /// O instantâneo com as ligações de sinal incluídas.
    pub(super) fn signal_snapshot(&self, i: usize) -> drawing::Snapshot {
        let mut snap = self.electrical_snapshot(i);
        augment(&self.tabs[i].scene.session.document, &mut snap);
        snap
    }

    /// Executa um pedido de sinal: um passo de desfazer.
    pub(super) fn signal(&mut self, i: usize, r: SigRequest) {
        self.el_request(i, |app| app.signal_one(i, r));
    }

    fn signal_one(&mut self, i: usize, r: SigRequest) {
        match r {
            SigRequest::Dialog { kind, at, side } => {
                let arrows = read_arrows(&self.tabs[i].scene.session.document);
                self.set_active_command(i, Box::new(SignalDialog::new(self.el_queue(i), &arrows, kind, at, side)));
            }
            SigRequest::Insert { kind, at, side, code, desc } => self.signal_insert(i, kind, at, side, code.trim(), &desc),
            SigRequest::Update { report } => {
                if read_arrows(&self.tabs[i].scene.session.document).is_empty() {
                    if report {
                        self.el_say(crate::t!("No signal arrows in this drawing."));
                    }
                    return;
                }
                let changes = self.signal_changes(i);
                if changes.is_empty() {
                    if report {
                        self.el_say(crate::t!("Signal references are up to date."));
                    }
                    return;
                }
                self.el_undo(i, "AEUPDATESIGREF");
                let n = changes.len();
                for e in changes {
                    self.el_update(i, e);
                }
                self.el_say(crate::t!("Signal references updated on %{count} arrow(s).", count = n));
            }
        }
    }

    fn signal_insert(&mut self, i: usize, kind: SignalKind, at: P2, side: u8, code: &str, desc: &str) {
        if code.is_empty() {
            self.el_error(crate::t!("A signal arrow needs a code."));
            return;
        }
        if code.chars().count() > el::signals::MAX_CODE {
            self.el_error(crate::t!("A signal code has at most %{max} characters.", max = el::signals::MAX_CODE));
            return;
        }
        let arrows = read_arrows(&self.tabs[i].scene.session.document);
        if kind == SignalKind::Source && el::signals::source_exists(&arrows, code) {
            self.el_error(crate::t!("Signal %{code} already has a source arrow.", code = code));
            return;
        }
        let scale = self.electrical_snapshot(i).schematic.settings.symbol_scale;
        let o = el::signals::arrow(kind, side);
        self.el_undo(i, if kind == SignalKind::Source { "AESOURCE" } else { "AEDESTINATION" });
        self.electrical_prepare(i);
        drawing::ensure_symbol_block(&mut self.tabs[i].scene, &o);
        let values: HashMap<String, String> = [("SIGCODE".to_string(), code.to_string()), ("DESC1".to_string(), desc.to_string())].into_iter().collect();
        let ins = drawing::make_insert(&self.tabs[i].scene.session.document, &o.block, at, scale, "SYMS", &values);
        let handles = self.el_add(i, vec![EntityType::Insert(ins)]);
        for e in self.signal_changes(i) {
            self.el_update(i, e);
        }
        let partner = match kind {
            SignalKind::Source => arrows.iter().any(|a| a.kind == SignalKind::Destination && a.code.trim().eq_ignore_ascii_case(code)),
            SignalKind::Destination => el::signals::source_exists(&arrows, code),
        };
        self.el_say(match (kind, partner) {
            (SignalKind::Source, true) => crate::t!("Source arrow %{code} inserted.", code = code),
            (SignalKind::Source, false) => crate::t!("Source arrow %{code} inserted (no matching arrow yet).", code = code),
            (SignalKind::Destination, true) => crate::t!("Destination arrow %{code} inserted.", code = code),
            (SignalKind::Destination, false) => crate::t!("Destination arrow %{code} inserted (no matching arrow yet).", code = code),
        });
        self.tabs[i].scene.select_entities(&handles);
    }

    /// As setas cujo `XREF` ou `WIRENO` deve mudar, já atualizadas.
    fn signal_changes(&self, i: usize) -> Vec<EntityType> {
        let doc = &self.tabs[i].scene.session.document;
        let arrows = read_arrows(doc);
        if arrows.is_empty() {
            return Vec::new();
        }
        let snap = self.signal_snapshot(i);
        let s = &snap.schematic;
        let xrefs = el::signals::xref_texts(&arrows, s);
        let nets = snap.networks();
        let number_of = |q: P2| -> String {
            let Some(w) = s.wires_at(q).first().copied() else { return String::new() };
            let Some(net) = nets.iter().find(|n| n.wires.contains(&w)) else { return String::new() };
            snap.wire_numbers
                .iter()
                .find(|n| net.wires.iter().any(|w| el::geom::on_segment(n.at, s.wires[*w].a, s.wires[*w].b, 0.05)))
                .map(|n| n.text.clone())
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        for (a, x) in arrows.iter().zip(xrefs) {
            let Some(EntityType::Insert(mut ins)) = doc.get_entity(document::Handle::new(a.key)).cloned() else { continue };
            if drawing::set_attributes(&mut ins, &[("XREF", x), ("WIRENO", number_of(a.at))]) {
                out.push(EntityType::Insert(ins));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> (OpenCADStudio, usize) {
        let mut app = OpenCADStudio::new_for_test();
        let _ = app.automation_op(r#"{"op":"new"}"#);
        let i = app.active_tab;
        (app, i)
    }

    fn ladder() -> el::ladder::Ladder {
        el::ladder::Ladder { origin: p(0.0, 0.0), width: 200.0, spacing: 20.0, rungs: 4, first_ref: 100, increment: 1, show_refs: true, draw_rungs: false, phases: 1 }
    }

    fn wire(app: &mut OpenCADStudio, i: usize, a: P2, b: P2) {
        let mut l = Line::from_points(v3(a), v3(b));
        l.common.layer = "WIRES".into();
        app.el_add(i, vec![EntityType::Line(l)]);
    }

    fn attr(app: &OpenCADStudio, i: usize, key: u64, tag: &str) -> String {
        match app.tabs[i].scene.session.document.get_entity(document::Handle::new(key)) {
            Some(EntityType::Insert(ins)) => ins.attributes.iter().find(|a| a.tag == tag).map(|a| a.value.clone()).unwrap_or_default(),
            _ => panic!("no insert {key}"),
        }
    }

    #[test]
    fn source_and_destination_link_their_networks() {
        let (mut app, i) = app();
        app.electrical(i, super::super::Request::InsertLadder(ladder()));
        // Uma bobina no degrau 100 cujo fio da direita termina numa seta de origem; uma
        // lâmpada no degrau 102 alimentada por uma seta de destino.
        app.electrical(i, super::super::Request::InsertComponent { symbol: "HCR1".into(), at: p(20.0, 0.0), values: vec![("TAG1".into(), "K100".into())] });
        app.electrical(i, super::super::Request::InsertComponent { symbol: "HLT1".into(), at: p(150.0, -40.0), values: vec![("TAG1".into(), "H102".into())] });
        let snap = app.electrical_snapshot(i);
        let coil = snap.schematic.components.iter().find(|c| c.tag == "K100").unwrap().pins[1];
        let lamp = snap.schematic.components.iter().find(|c| c.tag == "H102").unwrap().pins[0];
        wire(&mut app, i, coil, p(80.0, 0.0));
        wire(&mut app, i, p(100.0, -40.0), lamp);
        assert_eq!(app.signal_snapshot(i).schematic.networks().len(), 2 + 2, "rails and two loose networks");

        let _ = app.el_queue(i).push_signal(SigRequest::Insert { kind: SignalKind::Source, at: p(80.0, 0.0), side: 4, code: "SIG1".into(), desc: "TO LAMP".into() });
        let _ = app.dispatch_command("_AESIGAPPLY");
        // Uma segunda origem com o mesmo código é recusada.
        app.signal(i, SigRequest::Insert { kind: SignalKind::Source, at: p(100.0, -40.0), side: 1, code: "sig1".into(), desc: String::new() });
        let arrows = read_arrows(&app.tabs[i].scene.session.document);
        assert_eq!(arrows.len(), 1);
        assert_eq!(app.electrical_snapshot(i).schematic.components.len(), 2, "an arrow is not a component");

        // O diálogo de destino oferece a origem sem par.
        let d = SignalDialog::new(app.el_queue(i), &arrows, SignalKind::Destination, p(100.0, -40.0), 1);
        assert_eq!(d.code, "SIG1");
        assert_eq!(d.desc, "TO LAMP");
        let before = app.tabs[i].history.undo_stack.step_labels(None).len();
        app.signal(i, SigRequest::Insert { kind: SignalKind::Destination, at: p(100.0, -40.0), side: 1, code: "SIG1".into(), desc: String::new() });
        assert_eq!(app.tabs[i].history.undo_stack.step_labels(None).len(), before + 1, "one undo step");
        let arrows = read_arrows(&app.tabs[i].scene.session.document);
        assert_eq!(arrows.len(), 2);
        let src = arrows.iter().find(|a| a.kind == SignalKind::Source).unwrap();
        let dst = arrows.iter().find(|a| a.kind == SignalKind::Destination).unwrap();
        assert_eq!(attr(&app, i, src.key, "XREF"), "to 102");
        assert_eq!(attr(&app, i, dst.key, "XREF"), "from 100");
        assert_eq!(dst.at, p(100.0, -40.0));

        // As duas redes soltas agora são uma, numerada a partir da linha 100.
        let snap = app.signal_snapshot(i);
        let s = &snap.schematic;
        let nets = s.networks();
        assert_eq!(nets.len(), 3, "rails and one linked network");
        let linked = nets.iter().position(|n| n.pins.len() == 2 && n.wires.iter().all(|w| !s.wires[*w].rail)).unwrap();
        let number = s.wire_numbers(&nets)[linked].clone().unwrap_or_default();
        assert!(number.starts_with("100"), "{number}");
        assert!(s.dangling_ends().is_empty(), "{:?}", s.dangling_ends());

        let labels = app.tabs[i].history.undo_stack.step_labels(None).len();
        // Atualizado: AEUPDATESIGREF não muda nada.
        app.signal(i, SigRequest::Update { report: true });
        assert_eq!(app.tabs[i].history.undo_stack.step_labels(None).len(), labels);
    }

    #[test]
    fn multibus_draws_parallel_wires() {
        let (mut app, i) = app();
        let _ = app.dispatch_command("AEMULTIBUS");
        let tab = &mut app.tabs[i];
        let cmd = tab.active_cmd.as_mut().expect("AEMULTIBUS runs");
        assert_eq!(cmd.name(), "AEMULTIBUS");
        let mut values = HashMap::new();
        values.insert("wires".to_string(), DialogValue::Number(3.0));
        values.insert("spacing".to_string(), DialogValue::Number(5.0));
        let r = cmd.dialog_command_mut().unwrap().on_dialog_response(DialogResponse::Submitted(values));
        assert!(matches!(r, CmdResult::NeedPoint));
        assert!(matches!(cmd.on_point(DVec3::new(0.0, 0.0, 0.0)), CmdResult::NeedPoint));
        let CmdResult::Edit(DocumentEdit::CommitEntities(lines)) = cmd.on_point(DVec3::new(50.0, -30.0, 0.0)) else { panic!("no wires") };
        assert_eq!(lines.len(), 6);
        assert!(lines.iter().all(|e| e.common().layer == "WIRES"));
        // Enter encerra o barramento e põe os pontos nas suas derivações em T.
        assert!(matches!(cmd.on_enter(), CmdResult::Dispatch(_)));
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn a_component_on_a_rung_audits_clean() {
        let mut app = OpenCADStudio::new_for_test();
        let _ = app.automation_op(r#"{"op":"new"}"#);
        let i = app.active_tab;
        let l = el::ladder::Ladder { origin: p(0.0, 0.0), width: 200.0, spacing: 20.0, rungs: 4, first_ref: 100, increment: 1, show_refs: true, draw_rungs: true, phases: 1 };
        app.electrical(i, super::super::Request::InsertLadder(l));
        for (sym, x) in [("HCR1", 150.0), ("HLT1", 150.0), ("HMO1", 150.0), ("HPB11", 40.0)] {
            let y = match sym { "HCR1" => 0.0, "HLT1" => -20.0, "HMO1" => -40.0, _ => -60.0 };
            app.electrical(i, super::super::Request::InsertComponent { symbol: sym.into(), at: p(x, y), values: vec![("TAG1".into(), format!("X{}", -y))] });
        }
        app.electrical(i, super::super::Request::InsertComponent { symbol: "HCR21".into(), at: p(100.123456, -60.0), values: vec![("TAG2".into(), "X0".into())] });
        let check = |app: &OpenCADStudio, i: usize, how: &str| {
            let snap = app.electrical_snapshot(i);
            assert_eq!(snap.schematic.components.len(), 5, "{how}");
            for c in &snap.schematic.components {
                eprintln!("{how}: {} at {:?} pins {:?}", c.symbol, c.at, c.pins);
            }
            let issues = el::audit::run(&snap.schematic);
            let bad: Vec<_> = issues.iter().filter(|x| x.code == "DANGLING_WIRE" || x.code == "OPEN_PIN").collect();
            assert!(bad.is_empty(), "{how}: {bad:#?}\n{:#?}", snap.schematic.wires);
        };
        check(&app, i, "drawn");
        let dir = std::env::temp_dir().join(format!("ocs_ae_audit_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        for ext in ["dxf", "dwg"] {
            let path = dir.join(format!("audit.{ext}"));
            let path = path.to_string_lossy().replace('\\', "/");
            let _ = app.automation_op(&format!(r#"{{"op":"save","path":"{path}"}}"#));
            let mut back = OpenCADStudio::new_for_test();
            let _ = back.automation_op(&format!(r#"{{"op":"open","path":"{path}"}}"#));
            let j = back.active_tab;
            check(&back, j, ext);
            // Símbolos inseridos depois da ida e volta usam os blocos lidos de volta.
            back.electrical(j, super::super::Request::InsertComponent { symbol: "HCR21".into(), at: p(150.0, -60.0), values: vec![("TAG2".into(), "X0".into())] });
            let snap = back.electrical_snapshot(j);
            let issues = el::audit::run(&snap.schematic);
            let bad: Vec<_> = issues.iter().filter(|x| x.code == "DANGLING_WIRE" || x.code == "OPEN_PIN").collect();
            let pins: Vec<_> = snap.schematic.components.iter().map(|c| c.pins.clone()).collect();
            assert!(bad.is_empty(), "{ext} after: {bad:#?}\n{pins:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
