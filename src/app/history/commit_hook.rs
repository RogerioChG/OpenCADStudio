//! Gancho pós-commit: observadores internos (Rust) que ficam sabendo, depois
//! que um passo do histórico foi fechado, quais entidades ele adicionou,
//! modificou e removeu, e em qual desenho.
//!
//! # Ciclo de vida
//!
//! 1. **Registro.** Toda nova entrada de desfazer passa por
//!    [`OpenCADStudio::push_undo_entry`]; [`OpenCADStudio::note_commit`]
//!    copia as mudanças de entidades da entrada (identificador + tipo, mais a imagem
//!    anterior compartilhada do que foi modificado ou removido — um clone de
//!    `Arc`, nunca uma cópia profunda) para a [`CommitQueue`] da aba. UNDO e
//!    REDO registram as entradas que reaplicam por meio de
//!    [`OpenCADStudio::note_history_replay`].
//! 2. **Despacho.** Na fronteira de mensagem, depois que
//!    [`OpenCADStudio::finish_all_pending_history`] fechou todo escopo que
//!    pode fechar, [`OpenCADStudio::dispatch_commit_observers`] entrega o
//!    delta consolidado de cada aba a todo [`CommitObserver`] registrado. Uma
//!    aba cujo escopo de histórico ainda está aberto (um escopo de plugin, um
//!    comando que agrupa, um grupo retido, uma avaliação do grafo de nós)
//!    guarda seu aviso até o escopo fechar: observadores nunca rodam *durante*
//!    um commit.
//!
//! # Desfazer / refazer
//!
//! UNDO e REDO também entregam seu delta, com [`CommitOrigin::Undo`] ou
//! [`CommitOrigin::Redo`], para que caches (um índice de conectividade, uma
//! tabela de referências cruzadas) acompanhem o estado restaurado. Os
//! observadores NÃO podem editar o desenho nessas origens: o que um observador
//! derivou da edição original foi fundido no passo dessa edição (veja abaixo),
//! então a reaplicação já o restaura; uma edição aqui também limparia a pilha
//! de refazer. Uma edição seguida de UNDO/REDO antes do despacho na fronteira
//! é incorporada ao aviso da reaplicação (seu passo pode já não estar no topo
//! da pilha), então é entregue com a origem da reaplicação, nunca como um
//! [`CommitOrigin::Edit`] editável.
//!
//! # Edições de observadores e recursão
//!
//! Um observador que reage a [`CommitOrigin::Edit`] pode editar o desenho
//! com as chamadas de histórico de sempre (`push_undo_snapshot` /
//! `finish_pending_history`, `begin_undo` / `commit_undo_delta`, ou uma
//! requisição que faça isso). Enquanto uma aba despacha:
//! - entradas empilhadas em QUALQUER aba não registram aviso novo, então um
//!   observador nunca vê (nem reage de novo a) edições derivadas suas ou de
//!   outro observador — sem laços, também entre desenhos;
//! - entradas empilhadas na aba que despacha são contadas e, quando todos os
//!   observadores retornam, formam um único *átomo* com as entradas de onde o
//!   delta veio (`fuse_newest_into_atom` de [`super::memory`]). O histórico
//!   nunca desmonta um átomo: UNDO (também dentro de um comando ainda em
//!   execução, onde senão desfaz uma entrada por vez), REDO e a opção
//!   Desfazer do próprio comando (o `U` do COPY) desfazem ou refazem a edição
//!   e suas atualizações derivadas juntas. Um escopo que um observador deixou
//!   aberto é fechado antes, para entrar no mesmo átomo. O corte do histórico
//!   aos seus limites espera o átomo se formar, e o átomo mais novo nunca é
//!   partido pelos limites (um limite em bytes pode descartar o átomo
//!   inteiro).
//!
//! Átomos apenas se somam às regras de passo existentes: REDO encerra um
//! comando em execução (`finish_history_apply` o limpa), então, depois de um
//! REDO dentro do COPY, o UNDO seguinte desfaz toda a execução concluída do
//! COPY, edições derivadas incluídas.
//!
//! Um delta normalmente cobre uma entrada, já que toda fronteira de mensagem
//! despacha. Quando várias entradas fecharam antes de uma fronteira (um
//! script, uma chamada direta), a edição derivada é fundida com todas elas:
//! foi calculada a partir de todas elas.
//!
//! A entrada de criação de uma entidade ao vivo fica temporariamente sem
//! imagem posterior final. Seu aviso de Edit espera o identificador/entrada
//! explícito ser finalizado. Isso também pode reter fontes anteriores
//! consolidadas; o cancelamento retira só a entrada ao vivo, então essas
//! fontes ainda são entregues. Segmentos de LINE e entradas do COPY sem
//! imagem ao vivo adiada mantêm o tempo normal. Uma escrita não notificada
//! vinda de outro desenho, que fica acima de uma fonte pendente, entra no
//! átomo desse alvo enquanto a fonte sobrevive. Retirar a fonte provisória
//! preserva o histórico próprio da entrada estrangeira; uma contribuição só
//! de contagem não vira uma notificação de Edit fantasma.
//!
//! # Custo
//!
//! O registro é O(k) nas k entidades que o passo mudou — o próprio passo já
//! alocou uma tupla por mudança — com um clone de `Arc` por entidade
//! modificada/removida. O despacho ordena os k identificadores uma vez
//! (O(k log k)); sem observador registrado nada é registrado, e uma
//! fronteira sem aviso pendente custa uma verificação de vazio por aba.

use std::sync::Arc;

use document::{EntityType, Handle};

use super::OpenCADStudio;
use crate::app::tab_document::{DeltaSnapshot, HistorySnapshot};
use crate::scene::ChangeKind;

/// O que originou o delta.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum CommitOrigin {
    /// Um novo passo do histórico: um comando, uma edição por alça, uma
    /// mudança de propriedade. Observadores podem editar; suas edições entram neste passo.
    Edit,
    /// UNDO voltou passos. Somente leitura para os observadores.
    Undo,
    /// REDO refez passos. Somente leitura para os observadores.
    Redo,
}

/// O delta de um passo de histórico fechado (ou dos passos consolidados,
/// fechados desde a última fronteira) em um desenho.
#[derive(Debug, Clone)]
pub(in crate::app) struct CommitDelta {
    /// O id estável da aba do desenho.
    pub tab_id: u64,
    /// O índice da aba do desenho no momento do despacho.
    pub tab: usize,
    pub origin: CommitOrigin,
    /// Ausentes antes, presentes depois. Em ordem crescente, sem repetição.
    pub added: Vec<Handle>,
    /// Presentes nos dois lados com dados alterados. Em ordem crescente, sem repetição.
    pub modified: Vec<Handle>,
    /// Presentes antes, ausentes depois. Em ordem crescente, sem repetição.
    pub removed: Vec<Handle>,
    /// O estado, antes do delta, de toda entidade modificada ou removida,
    /// em ordem crescente de identificador (compartilhado com a entrada do histórico, não copiado).
    pub before: Vec<(Handle, Arc<EntityType>)>,
    /// O passo também mudou tabelas ou objetos (camadas, blocos, grupos) ou
    /// restaurou o estado do documento inteiro: um observador que depende
    /// deles precisa relê-los.
    pub structure_changed: bool,
}

impl CommitDelta {
    /// A entidade como era antes do delta, quando foi modificada ou removida.
    pub fn before(&self, handle: Handle) -> Option<&Arc<EntityType>> {
        self.before
            .binary_search_by_key(&handle, |(h, _)| *h)
            .ok()
            .map(|index| &self.before[index].1)
    }

    /// Todo identificador que o delta tocou.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn touched(&self) -> impl Iterator<Item = Handle> + '_ {
        self.added
            .iter()
            .chain(&self.modified)
            .chain(&self.removed)
            .copied()
    }
}

/// Um observador interno de passos fechados do histórico. Registre um com
/// `inventory::submit!(CommitObserver { name, notify })` junto ao seu código.
pub(in crate::app) struct CommitObserver {
    pub name: &'static str,
    pub notify: fn(&mut OpenCADStudio, &CommitDelta),
}

inventory::collect!(CommitObserver);

fn has_observers() -> bool {
    inventory::iter::<CommitObserver>.into_iter().next().is_some()
}

/// Um aviso não entregue: mudanças brutas por entrada, consolidadas no despacho.
#[derive(Debug)]
struct Notice {
    origin: CommitOrigin,
    /// Entradas de desfazer empilhadas desde que este aviso de edição abriu (0 para reaplicações).
    entries: usize,
    changes: Vec<(Handle, ChangeKind)>,
    before: Vec<(Handle, Arc<EntityType>)>,
    structure_changed: bool,
    /// Um ponto de reversão por entrada física de desfazer coberta por este aviso.
    edits: Vec<EditCheckpoint>,
}

#[derive(Debug)]
struct EditCheckpoint {
    undo_index: usize,
    changes: usize,
    before: usize,
    entry_structure_changed: bool,
}

impl Notice {
    fn begin_entry(&mut self, undo_index: usize, entry_structure_changed: bool) {
        self.edits.push(EditCheckpoint {
            undo_index,
            changes: self.changes.len(),
            before: self.before.len(),
            entry_structure_changed,
        });
        self.entries += 1;
    }
}

/// Estado do gancho por aba, guardado no histórico da aba.
#[derive(Default)]
pub(in crate::app) struct CommitQueue {
    notices: Vec<Notice>,
    /// Esta aba está entregando seus avisos aos observadores.
    dispatching: bool,
    /// Entradas empilhadas nesta aba enquanto ela despacha.
    pushed_while_dispatching: usize,
    /// Um corte de fonte adiado até a entrega, mesmo que um desfazer no meio
    /// transforme seu aviso de Edit em um aviso de reaplicação somente leitura.
    trim_deferred: bool,
    /// Imagens posteriores adiadas, ligadas à sua entrada-fonte real, não ao topo.
    live_sources: Vec<(Handle, usize)>,
}

impl CommitQueue {
    pub(super) fn has_unfinalized_live(&self) -> bool { !self.live_sources.is_empty() }
    /// Retira só a contribuição enfileirada de uma entrada que foi removida.
    /// O índice também distingue uma derivação suprimida entre documentos,
    /// acima de uma fonte enfileirada, da própria fonte.
    fn discard_entry(&mut self, undo_index: usize) {
        self.live_sources.retain(|(_, index)| *index != undo_index);
        for (_, index) in &mut self.live_sources {
            if *index > undo_index { *index -= 1; }
        }
        for notice in &mut self.notices {
            if let Some(position) = notice.edits.iter().position(|entry| entry.undo_index == undo_index) {
                let entry = notice.edits.remove(position);
                let changes_end = notice.edits.get(position).map_or(notice.changes.len(), |next| next.changes);
                let before_end = notice.edits.get(position).map_or(notice.before.len(), |next| next.before);
                let changes_removed = changes_end - entry.changes;
                let before_removed = before_end - entry.before;
                notice.changes.drain(entry.changes..changes_end);
                notice.before.drain(entry.before..before_end);
                for later in &mut notice.edits[position..] {
                    later.changes -= changes_removed;
                    later.before -= before_removed;
                }
                notice.structure_changed = false;
                for remaining in &notice.edits {
                    notice.structure_changed |= remaining.entry_structure_changed;
                }
                notice.entries = notice.edits.len();
            }
            for entry in &mut notice.edits {
                if entry.undo_index > undo_index { entry.undo_index -= 1; }
            }
        }
        // Entradas estrangeiras só de contagem continuam desfazíveis por si,
        // mas não viram notificações novas quando sua fonte provisória saiu.
        self.notices.retain(|notice| notice.origin != CommitOrigin::Edit
            || (notice.entries != 0 && (!notice.changes.is_empty() || notice.structure_changed)));
    }

    /// A fonte e eventuais edições derivadas futuras ainda não formaram seu átomo.
    pub(in crate::app) fn defer_trimming(&mut self) -> bool {
        let defer = self.dispatching || self.notices.iter().any(|notice| notice.origin == CommitOrigin::Edit);
        self.trim_deferred |= defer;
        defer
    }

    fn record(
        &mut self,
        origin: CommitOrigin,
        undo_index: Option<usize>,
        entries: impl Iterator<Item = (Handle, Option<Arc<EntityType>>, bool)>,
        structure_changed: bool,
    ) {
        // Uma edição seguida de uma reaplicação: o passo da edição pode já não
        // estar no topo, então nada pode ser fundido nele — incorpora todo
        // aviso ao da reaplicação.
        if origin != CommitOrigin::Edit {
            self.live_sources.clear();
            if let Some(first) = self.notices.first_mut() {
                first.origin = origin;
            }
            if self.notices.len() > 1 {
                let rest: Vec<Notice> = self.notices.drain(1..).collect();
                let first = &mut self.notices[0];
                first.entries = 0;
                for notice in rest {
                    first.changes.extend(notice.changes);
                    first.before.extend(notice.before);
                    first.structure_changed |= notice.structure_changed;
                }
            }
        }
        if self.notices.last().is_none_or(|last| last.origin != origin) {
            self.notices.push(Notice {
                origin,
                entries: 0,
                changes: Vec::new(),
                before: Vec::new(),
                structure_changed: false,
                edits: Vec::new(),
            });
        }
        let Some(notice) = self.notices.last_mut() else {
            return;
        };
        if origin == CommitOrigin::Edit {
            notice.begin_entry(undo_index.expect("an edit has an undo entry"), structure_changed);
        } else {
            notice.entries = 0;
            notice.edits.clear();
        }
        notice.structure_changed |= structure_changed;
        for (handle, before, after) in entries {
            let kind = match (&before, after) {
                (None, true) => ChangeKind::Added,
                (Some(_), true) => ChangeKind::Modified,
                (Some(_), false) => ChangeKind::Removed,
                (None, false) => continue,
            };
            notice.changes.push((handle, kind));
            if let Some(before) = before {
                notice.before.push((handle, before));
            }
        }
    }
}

/// Separa mudanças classificadas em listas crescentes e sem repetição de
/// adicionados / modificados / removidos. A fronteira de plugin
/// (`DocumentChangedDelta`, API v27) e o gancho de commit classificam por esta única função.
pub(in crate::app) fn split_changes(
    changes: impl IntoIterator<Item = (Handle, ChangeKind)>,
) -> (Vec<Handle>, Vec<Handle>, Vec<Handle>) {
    let (mut added, mut modified, mut removed) = (Vec::new(), Vec::new(), Vec::new());
    for (handle, kind) in changes {
        match kind {
            ChangeKind::Added => added.push(handle),
            ChangeKind::Modified => modified.push(handle),
            ChangeKind::Removed => removed.push(handle),
        }
    }
    for list in [&mut added, &mut modified, &mut removed] {
        list.sort_unstable();
        list.dedup();
    }
    (added, modified, removed)
}

fn delta_structure_changed(delta: &DeltaSnapshot) -> bool {
    delta.structure.is_some()
}

impl OpenCADStudio {
    pub(super) fn defer_commit_live(&mut self, i: usize, handle: Handle, undo_index: usize) {
        let sources = &mut self.tabs[i].history.commit_hook.live_sources;
        sources.retain(|(existing, _)| *existing != handle);
        sources.push((handle, undo_index));
    }

    pub(super) fn live_commit_index(&self, i: usize, handle: Handle) -> Option<usize> {
        self.tabs[i].history.commit_hook.live_sources.iter()
            .find_map(|(existing, index)| (*existing == handle).then_some(*index))
    }

    pub(super) fn release_commit_live(&mut self, i: usize, handle: Handle) {
        self.tabs[i].history.commit_hook.live_sources.retain(|(existing, _)| *existing != handle);
    }

    /// Uma reaplicação precisa levar a imagem atual real mesmo quando
    /// interrompe um gesto ao vivo antes de Enter/Esc. Continua sendo uma notificação somente leitura.
    pub(super) fn finish_deferred_live_history(&mut self, i: usize) {
        let handles: Vec<_> = self.tabs[i].history.commit_hook.live_sources.iter()
            .map(|(handle, _)| *handle).collect();
        for handle in handles {
            self.finish_live_entity_history(i, handle);
        }
    }

    fn any_tab_dispatching(&self) -> bool {
        self.tabs
            .iter()
            .any(|tab| tab.history.commit_hook.dispatching)
    }

    /// Registra uma nova entrada de desfazer da aba `i` para os observadores
    /// (chamado por `push_undo_entry` logo antes de a entrada ir para a pilha).
    pub(in crate::app) fn note_commit(&mut self, i: usize, snapshot: &HistorySnapshot) {
        let undo_index = self.tabs[i].history.undo_stack.len();
        if self.any_tab_dispatching() {
            // Uma edição derivada: nunca notificada de novo; contada para a
            // fusão na aba que despacha.
            let queue = &mut self.tabs[i].history.commit_hook;
            if queue.dispatching {
                queue.pushed_while_dispatching += 1;
            } else if let Some(last) = queue.notices.last_mut() {
                if last.origin == CommitOrigin::Edit {
                    // Esta derivação não notificada fica entre a fonte de B e
                    // o que os próprios observadores de B vão acrescentar. Inclui
                    // a entrada nesse átomo futuro sem notificá-la recursivamente.
                    last.begin_entry(undo_index, false);
                }
            }
            return;
        }
        let changed = match snapshot {
            HistorySnapshot::Delta(delta) => (!delta.entities.is_empty()
                || delta_structure_changed(delta))
            .then_some(delta),
            _ => None,
        };
        let Some(delta) = changed.filter(|_| has_observers()) else {
            // Uma entrada sem nada a relatar ainda fica entre a edição e o
            // que seus observadores vão derivar: ela entra no átomo.
            if let Some(last) = self.tabs[i].history.commit_hook.notices.last_mut() {
                if last.origin == CommitOrigin::Edit {
                    last.begin_entry(undo_index, false);
                }
            }
            return;
        };
        let structure_changed = delta_structure_changed(delta);
        let entries = delta
            .entities
            .iter()
            .map(|(handle, before, after)| (*handle, before.clone(), after.is_some()));
        self.tabs[i]
            .history
            .commit_hook
            .record(CommitOrigin::Edit, Some(undo_index), entries, structure_changed);
    }

    /// Chamado logo depois que uma entrada fechada foi descartada ou
    /// substituída, ao contrário da reaplicação (relatada por `note_history_replay`).
    pub(super) fn forget_discarded_commit(&mut self, i: usize) {
        let undo_index = self.tabs[i].history.undo_stack.len();
        self.forget_discarded_commit_at(i, undo_index);
    }

    pub(super) fn forget_discarded_commit_at(&mut self, i: usize, undo_index: usize) {
        let trim = {
            let queue = &mut self.tabs[i].history.commit_hook;
            if queue.dispatching {
                queue.pushed_while_dispatching = queue.pushed_while_dispatching.saturating_sub(1);
                return;
            }
            queue.discard_entry(undo_index);
            if queue.notices.is_empty() {
                std::mem::take(&mut queue.trim_deferred)
            } else {
                false
            }
        };
        if trim {
            self.trim_history(i);
        }
    }

    /// Registra uma entrada que UNDO (`undo` true) ou REDO reaplicou na aba `i`.
    pub(in crate::app) fn note_history_replay(
        &mut self,
        i: usize,
        snapshot: &HistorySnapshot,
        undo: bool,
    ) {
        let HistorySnapshot::Delta(delta) = snapshot else {
            return;
        };
        if self.any_tab_dispatching() || !has_observers() {
            return;
        }
        let structure_changed = delta_structure_changed(delta);
        if delta.entities.is_empty() && !structure_changed {
            return;
        }
        // Desfazer vai do lado posterior da entrada para o lado anterior.
        let origin = if undo { CommitOrigin::Undo } else { CommitOrigin::Redo };
        let entries = delta.entities.iter().map(|(handle, before, after)| {
            if undo {
                (*handle, after.clone(), before.is_some())
            } else {
                (*handle, before.clone(), after.is_some())
            }
        });
        self.tabs[i]
            .history
            .commit_hook
            .record(origin, None, entries, structure_changed);
    }

    /// Entrega o delta do passo fechado de cada aba aos observadores
    /// registrados. Roda no fim de [`Self::finish_all_pending_history`]; veja a
    /// documentação do módulo para o contrato.
    pub(in crate::app) fn dispatch_commit_observers(&mut self) {
        if self.graph_undo_open || self.plugins.plugin_request_active || self.any_tab_dispatching() {
            return;
        }
        for i in 0..self.tabs.len() {
            let history = &self.tabs[i].history;
            if history.commit_hook.notices.is_empty()
                || history.commit_hook.dispatching
                || history.pending.is_some()
            {
                continue;
            }
            // Mantém avisos posteriores visíveis à guarda de corte. Uma
            // reaplicação pode preceder um novo Edit na mesma fronteira; entregar
            // essa reaplicação não pode expulsar a fonte posterior antes de seus observadores rodarem.
            while i < self.tabs.len() && !self.tabs[i].history.commit_hook.notices.is_empty() {
                let queue = &self.tabs[i].history.commit_hook;
                if queue.notices[0].origin == CommitOrigin::Edit && !queue.live_sources.is_empty() {
                    break;
                }
                let notice = self.tabs[i].history.commit_hook.notices.remove(0);
                let entries = notice.entries;
                let delta = self.build_commit_delta(i, notice);
                self.deliver_commit_delta(i, &delta, entries);
            }
        }
    }

    fn build_commit_delta(&self, i: usize, notice: Notice) -> CommitDelta {
        let Notice {
            origin,
            entries: _,
            changes,
            mut before,
            structure_changed,
            ..
        } = notice;
        let net = super::net_entity_changes(&changes);
        let (added, modified, removed) = split_changes(net);
        // A primeira imagem anterior de cada identificador vence (o estado antes de
        // todo o delta consolidado); guarda só identificadores modificados e removidos.
        before.sort_by_key(|(handle, _)| *handle);
        before.dedup_by_key(|(handle, _)| *handle);
        before.retain(|(handle, _)| {
            modified.binary_search(handle).is_ok() || removed.binary_search(handle).is_ok()
        });
        CommitDelta {
            tab_id: self.tabs[i].id,
            tab: i,
            origin,
            added,
            modified,
            removed,
            before,
            structure_changed,
        }
    }

    /// `entries`: as entradas de desfazer de onde o delta veio, no topo da pilha.
    fn deliver_commit_delta(&mut self, i: usize, delta: &CommitDelta, entries: usize) {
        {
            let queue = &mut self.tabs[i].history.commit_hook;
            queue.dispatching = true;
            queue.pushed_while_dispatching = 0;
        }
        let tab_id = self.tabs[i].id;
        for observer in inventory::iter::<CommitObserver> {
            log::trace!("commit observer {} on drawing {tab_id}", observer.name);
            (observer.notify)(self, delta);
            // Um observador não pode fechar nem reordenar desenhos; para se o fez.
            if self.tabs.get(i).is_none_or(|tab| tab.id != tab_id) {
                break;
            }
        }
        // Segue o desenho pelo id, caso um observador o tenha movido mesmo assim.
        let Some(i) = self.tabs.iter().position(|tab| tab.id == tab_id) else {
            return;
        };
        // Um escopo que um observador abriu e deixou aberto entra no mesmo passo.
        if self.tabs[i].history.pending.is_some() {
            self.finish_pending_history_inner(i);
        }
        let queue = &mut self.tabs[i].history.commit_hook;
        queue.dispatching = false;
        let pushed = std::mem::take(&mut queue.pushed_while_dispatching);
        let deferred_trim = std::mem::take(&mut queue.trim_deferred);
        if pushed > 0 && delta.origin == CommitOrigin::Edit {
            self.tabs[i]
                .history
                .fuse_newest_into_atom(pushed + entries.max(1));
        } else if pushed > 0 {
            debug_assert!(
                false,
                "a commit observer edited the drawing during {:?}",
                delta.origin
            );
            log::warn!(
                "commit observer edited drawing {} during {:?}; the edit is a step of its own",
                tab_id,
                delta.origin
            );
        }
        // Libera exatamente o corte que adiamos, inclusive com zero escritas ou
        // com uma fonte desfeita antes da entrega. Uma reaplicação comum somente
        // leitura não adiou nada; cortá-la agora expulsaria seu átomo de refazer.
        if deferred_trim || pushed > 0 {
            self.trim_history(i);
        }
    }
}

#[cfg(test)]
mod tests;
