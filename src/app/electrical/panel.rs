//! A paleta Componentes elétricos (`AECOMPONENTVIEW`) sobre os desenhos:
//! lê os componentes de cada desenho para a paleta que a interface desenha
//! (`ui::window::electrical_panel`), guarda o estado da paleta por guia de
//! documento e executa suas ações no desenho para o qual foram desenhadas.
//!
//! # Por documento
//!
//! A paleta está aberta ou fechada para o programa inteiro, e sempre mostra
//! o desenho com o qual é desenhada (o atual). Seu filtro, agrupamento,
//! ramos recolhidos, ramo escolhido e componente escolhido ficam na
//! guia de documento ([`super::TabState`]), então vão embora com a guia quando ela
//! fecha e nunca aparecem em outro desenho. Toda mensagem que a paleta
//! envia indica o ID da guia para a qual foi desenhada: uma edição de estado cai
//! nessa guia; Zoom para e Editar componente trazem essa guia à frente e rodam lá;
//! uma mensagem para uma guia que já fechou é descartada. Enquanto uma caixa de
//! diálogo está aberta (de qualquer desenho) as ações são recusadas, para nunca a substituírem.
//!
//! # Atualização
//!
//! As linhas são lidas do desenho quando a paleta é desenhada e guardadas
//! até o desenho mudar: o cache é indexado pela geração do documento da guia
//! (um documento inteiro substituiu o conteúdo da guia) e por um contador
//! que o observador pós-commit abaixo incrementa quando um passo fechado (também
//! UNDO e REDO) tocou num objeto elétrico. Abrir a paleta e desenhá-la
//! para um desenho diferente do da última vez faz lê-lo de novo.

use std::cell::Cell;
use std::rc::Rc;

use iced::{Element, Task};

use super::{drawing, live, Request};
use crate::app::history::commit_hook::{CommitDelta, CommitObserver};
use crate::app::tab_document::DocumentTab;
use crate::app::{Message, OpenCADStudio};
use crate::ui::dock::{ElectricalPanelKind, PanelId};
use crate::ui::window::electrical_panel::{self as ui, ComponentRow, DocState, ElectricalPanelMsg};

/// A paleta Componentes elétricos.
pub(in crate::app) const COMPONENTS: PanelId = PanelId::Electrical(ElectricalPanelKind::Components);

/// As paletas elétricas do programa inteiro: se cada uma está aberta, e
/// para qual desenho a paleta Componentes foi desenhada por último.
#[derive(Debug, Default)]
pub(in crate::app) struct Pallets {
    pub(in crate::app) components: bool,
    /// O ID da guia para a qual a paleta foi desenhada por último: desenhada para
    /// outra, ela lê esse desenho de novo.
    last_doc: Cell<Option<u64>>,
    #[cfg(feature="electrical-project")]
    pub(in crate::app) project: super::project::Host,
    #[cfg(not(feature="electrical-project"))]
    pub(in crate::app) project: ProjectDevelopment,
    /// A última escolha de "Desenhar degraus" nesta sessão (AELADDER ou
    /// Propriedades do desenho). Sem escolha, vale a do desenho (`DRWRUNG`).
    pub(in crate::app) ladder_draw_rungs: Option<bool>,
}

#[cfg(not(feature="electrical-project"))]
#[derive(Debug,Default)]
pub(in crate::app) struct ProjectDevelopment {pub open:bool,pub recents:Vec<String>}

/// O estado da paleta de uma guia de documento.
#[derive(Debug, Default)]
pub(in crate::app) struct PanelTab {
    pub(in crate::app) state: DocState,
    /// Passos fechados que tocaram num objeto elétrico deste desenho.
    changes: u64,
}

impl PanelTab {
    /// Ler o desenho de novo na próxima vez que a paleta for desenhada.
    fn invalidate(&self) {
        self.state.rows.borrow_mut().take();
    }
}

/// Os componentes de `doc`, como a paleta os lista.
pub(in crate::app) fn rows(doc: &document::Document) -> Vec<ComponentRow> {
    drawing::read(doc)
        .schematic
        .components
        .into_iter()
        .map(|c| ComponentRow {
            key: c.key,
            description: c
                .desc
                .iter()
                .map(|line| line.trim())
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>()
                .join(" "),
            tag: c.tag,
            family: c.family,
            symbol: c.symbol,
            installation: c.inst,
            location: c.loc,
            manufacturer: c.mfg,
            catalog: c.cat,
        })
        .collect()
}

/// As linhas do desenho de `tab`, lidas de novo só quando ele mudou.
fn tab_rows(tab: &DocumentTab) -> Rc<Vec<ComponentRow>> {
    let panel = &tab.electrical.panel;
    panel
        .state
        .rows_at((tab.document_generation, panel.changes), || rows(&tab.scene.session.document))
}

/// Observador pós-commit: um passo fechado que tocou num objeto elétrico
/// (ou nas tabelas do desenho) faz a paleta ler esse desenho de novo.
/// Somente leitura: nunca edita o desenho.
fn observe(app: &mut OpenCADStudio, delta: &CommitDelta) {
    let open = app.palettes.electrical.components;
    let Some(tab) = app.tabs.get_mut(delta.tab).filter(|tab| tab.id == delta.tab_id) else {
        return;
    };
    // Uma paleta fechada lê todos os desenhos de novo quando abre, então a
    // contagem não precisa ser exata nesse caso: pula o exame das entidades.
    let touched = !open
        || delta.structure_changed
        || delta.touched().any(|handle| {
            tab.scene.session.document.get_entity(handle).is_some_and(live::is_electrical)
                || delta.before(handle).is_some_and(|e| live::is_electrical(e))
        });
    if touched {
        let panel = &mut tab.electrical.panel;
        panel.changes = panel.changes.wrapping_add(1);
    }
}

inventory::submit!(CommitObserver { name: "electrical-panel", notify: observe });

impl OpenCADStudio {
    /// A paleta elétrica `kind` desenhada para `tab`.
    pub(in crate::app) fn electrical_panel_view<'a>(
        &'a self,
        kind: ElectricalPanelKind,
        tab: &'a DocumentTab,
        width: f32,
        chrome: crate::ui::dock::Chrome,
    ) -> Element<'a, Message> {
        if kind==ElectricalPanelKind::Project {
            #[cfg(feature="electrical-project")]
            return self.electrical_project_view(width,chrome);
            #[cfg(not(feature="electrical-project"))]
            return crate::ui::kit::empty_state(crate::t!("Electrical project integration is under development.").into_owned());
        }
        let panel = &tab.electrical.panel;
        // Desenhada para um desenho diferente do da última vez: lê de novo, do
        // jeito que a paleta se atualiza quando chega a um desenho.
        if self.palettes.electrical.last_doc.replace(Some(tab.id)) != Some(tab.id) {
            panel.invalidate();
        }
        let rows = tab_rows(tab);
        ui::view(kind, tab.id, &rows, &panel.state, width, chrome)
    }

    /// Abre ou fecha a paleta elétrica `id` (o caminho de abrir/fechar do
    /// encaixe). Abrir lê todos os desenhos de novo.
    pub(in crate::app) fn set_electrical_panel(&mut self, kind: ElectricalPanelKind, open: bool) {
        match kind {
            ElectricalPanelKind::Project => {
                self.palettes.electrical.project.open=open;
                if open {self.dock_open_at_default(PanelId::Electrical(kind));}
            }
            ElectricalPanelKind::Components => {
                if open {
                    for tab in &self.tabs {
                        tab.electrical.panel.invalidate();
                    }
                    self.palettes.electrical.components = true;
                    self.dock_open_at_default(PanelId::Electrical(kind));
                } else {
                    self.palettes.electrical.components = false;
                }
            }
        }
    }

    /// Se a paleta elétrica `kind` está aberta.
    pub(in crate::app) fn electrical_panel_open(&self, kind: ElectricalPanelKind) -> bool {
        match kind {
            ElectricalPanelKind::Project => self.palettes.electrical.project.open,
            ElectricalPanelKind::Components => self.palettes.electrical.components,
        }
    }

    /// Uma mensagem da paleta Componentes elétricos, para a guia de documento
    /// para a qual ela foi desenhada.
    pub(in crate::app) fn on_electrical_panel(&mut self, msg: ElectricalPanelMsg) -> Task<Message> {
        let doc = msg.doc();
        // O desenho para o qual a mensagem foi desenhada fechou: nada a fazer.
        let Some(j) = self.tabs.iter().position(|tab| tab.id == doc) else {
            return Task::none();
        };
        if self.tabs[j].electrical.panel.state.edit(&msg) {
            return Task::none();
        }
        let (key, edit) = match msg {
            ElectricalPanelMsg::ZoomTo { key, .. } => (key, false),
            ElectricalPanelMsg::Edit { key, .. } => (key, true),
            _ => return Task::none(),
        };
        // O componente pode ter sumido desde que a paleta foi desenhada.
        let rows = tab_rows(&self.tabs[j]);
        let state = &mut self.tabs[j].electrical.panel.state;
        state.retain_selection(&rows);
        if !rows.iter().any(|row| row.key == key) {
            self.el_error(crate::t!("That component is no longer in the drawing."));
            return Task::none();
        }
        state.selected = Some(key);
        // Uma caixa de diálogo está aberta (deste desenho ou de outro): a paleta
        // continua clicável sob ela, mas suas ações tomariam o lugar da caixa de
        // diálogo (há uma só caixa de diálogo para o programa inteiro) ou trocariam
        // o desenho sob ela, e seus valores se perderiam. Em vez disso, recusa.
        if self.plugins.plugin_dialog_state.is_some() || self.active_modal.is_some() {
            self.el_error(crate::t!("Finish or cancel the open dialog first."));
            return Task::none();
        }
        // A ação roda no desenho dono do componente, trazido
        // à frente para que o resultado seja visto.
        let mut task = Task::none();
        if j != self.active_tab {
            task = self.update(Message::Tab(crate::ui::messages::TabMsg::Switch(j)));
            if self.active_tab != j || self.tabs.get(j).is_none_or(|tab| tab.id != doc) {
                return task;
            }
        }
        if !edit {
            self.electrical(j, Request::ZoomTo(key));
        } else if self.tabs[j].active_cmd.is_some() {
            self.el_error(crate::t!("Finish the current command first"));
        } else {
            self.electrical(j, Request::EditDialog(key));
        }
        task
    }
}

/// AECOMPONENTVIEW: abre a paleta Componentes elétricos.
fn start_component_view(app: &mut OpenCADStudio, text: &str, _i: usize) -> Option<Task<Message>> {
    let open = app.dock_set_open(COMPONENTS, true);
    let raise = app.raise_pallet_window(COMPONENTS).unwrap_or_else(Task::none);
    Some(Task::batch([open, raise, app.finish_dispatch(text)]))
}

inventory::submit!(crate::app::commands::AppCommandStart::new(&["AECOMPONENTVIEW"], start_component_view));

#[cfg(test)]
mod tests;
