//! DRAFT: scratch-only saved-content identity; not compiled or accepted.
//! Revisions still guard concurrency. These tokens identify reachable content.
use super::{HistorySnapshot, OpenCADStudio};
use rustc_hash::FxHashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

// Allocation is monotonic; current content is not. Replay restores an old
// token. Process-unique allocation also prevents ABA after HistoryState reset.
fn new_content_token() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.try_update(Ordering::Relaxed, Ordering::Relaxed, |value| {
        value.checked_add(1)
    })
    .expect("content-state identity exhausted")
}

#[derive(Clone, Copy)]
pub(in crate::app) struct Transition {
    pub(super) before: u64,
    pub(super) after: u64,
    persistent: bool,
}

impl Default for Transition {
    fn default() -> Self {
        Self {
            before: 0,
            after: 0,
            persistent: true,
        }
    }
}

#[derive(Clone, Debug)]
pub(in crate::app) struct ContentVersion {
    pub(in crate::app) tab_id: u64,
    pub(in crate::app) generation: u64,
    pub(in crate::app) path: PathBuf,
    source_path: Option<PathBuf>,
    state: u64,
    stable: bool,
    revision: u64,
    geometry: u64,
    camera: u64,
}

pub(in crate::app) struct Checkpoint {
    initialized: bool,
    current: u64,
    bootstrap_saved: Option<u64>,
    pub(super) undo: Vec<Transition>,
    pub(super) redo: Vec<Transition>,
}

/// Belongs to the document, not to the currently active history graph. BEDIT
/// may move/swap that graph while a writer and its confirmed baseline live on.
#[derive(Default)]
pub(in crate::app) struct SavedContent {
    initialized: bool,
    saved: Option<u64>,
    saved_path: Option<PathBuf>,
    generation: Option<u64>,
    pub(in crate::app) native_saves: FxHashMap<u64, ContentVersion>,
}

impl Default for Checkpoint {
    fn default() -> Self {
        Self {
            initialized: false,
            current: new_content_token(),
            bootstrap_saved: None,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }
}

impl Checkpoint {
    fn fresh(&mut self) -> u64 {
        new_content_token()
    }
    fn seed(&mut self, dirty: bool) {
        if !self.initialized {
            self.initialized = true;
            self.bootstrap_saved = (!dirty).then_some(self.current);
        }
    }
    pub(in crate::app) fn current_token(&self) -> u64 {
        self.current
    }

    pub(in crate::app) fn continue_at(&mut self, state: u64, invalidate_history: bool) {
        self.initialized = true;
        self.current = state;
        if invalidate_history {
            self.invalidate_transition_lineage();
        }
    }

    /// BSAVE records the already-current editor content in its parent graph.
    /// Both after-images identify the same editable content, not a new edit.
    pub(in crate::app) fn bind_latest_after(&mut self, state: u64) {
        if let Some(last) = self.undo.last_mut() {
            last.after = state;
        }
        self.current = state;
    }
    pub(super) fn record(&mut self, snapshot: &HistorySnapshot, old_len: usize, persistent: bool) {
        self.undo.resize(old_len, Transition::default());
        let before = self.current;
        if let HistorySnapshot::Delta(delta) = snapshot {
            self.seed(delta.dirty_before);
        }
        let after = if persistent { self.fresh() } else { before };
        self.undo.push(Transition {
            before,
            after,
            persistent,
        });
        self.current = after;
    }
    pub(super) fn pop_undo(&mut self, old_len: usize) {
        self.undo.resize(old_len, Transition::default());
        self.current = self.undo.pop().unwrap_or_default().before;
    }
    pub(super) fn take_replay(&mut self, undo: bool, old_len: usize) -> Transition {
        let states = if undo { &mut self.undo } else { &mut self.redo };
        states.resize(old_len, Transition::default());
        states.pop().unwrap_or_default()
    }
    pub(super) fn finish_replay(&mut self, undo: bool, mut state: Transition, old_len: usize) {
        if state.persistent {
            self.current = if undo { state.before } else { state.after };
        } else {
            // Session-only replay cannot change the current document identity,
            // even if a stable save was confirmed after this entry was made.
            state.before = self.current;
            state.after = self.current;
        }
        let destination = if undo { &mut self.redo } else { &mut self.undo };
        destination.resize(old_len, Transition::default());
        destination.push(state);
    }
    /// A source image changed in place (live editing), or an intermediate
    /// source was withdrawn. Rewrite the affected suffix's identities, keeping
    /// the original predecessor. Old saved points in that suffix are unreachable.
    pub(super) fn reidentify_suffix(&mut self, first: usize, before: u64) {
        let mut previous = before;
        for index in first..self.undo.len() {
            let persistent = self.undo[index].persistent;
            let after = if persistent { self.fresh() } else { previous };
            self.undo[index] = Transition {
                before: previous,
                after,
                persistent,
            };
            previous = after;
        }
        self.current = previous;
    }
    pub(super) fn remove_undo(&mut self, index: usize, old_len: usize) {
        self.undo.resize(old_len, Transition::default());
        let before = self.undo.remove(index).before;
        self.reidentify_suffix(index, before);
    }
    /// Coalescing has observed and appended real persistent material to the
    /// source's after-image. Its old session-only kind is no longer accurate.
    pub(super) fn changed_persistent_source(&mut self, index: usize, len: usize) {
        self.undo.resize(len, Transition::default());
        if let Some(state) = self.undo.get_mut(index) {
            state.persistent = true;
        }
        self.changed_source(index, len);
    }
    pub(super) fn changed_source(&mut self, index: usize, len: usize) {
        self.undo.resize(len, Transition::default());
        if let Some(state) = self.undo.get(index) {
            self.reidentify_suffix(index, state.before);
        }
    }
    fn invalidate_transition_lineage(&mut self) {
        // Losing the content lineage does not change the snapshot's real kind.
        // A known session-only entry stays transparent after source rewrites.
        for transition in self.undo.iter_mut().chain(self.redo.iter_mut()) {
            transition.before = 0;
            transition.after = 0;
        }
    }
    fn invalidate_unrecorded_content(&mut self) {
        // Explicit fallback for a real persistent write outside a recorded
        // transition. Navigation or a known Undo/Redo roundtrip is not one.
        self.invalidate_transition_lineage();
        self.current = self.fresh();
    }
}

impl OpenCADStudio {
    pub(super) fn snapshot_changes_persisted_content(
        &self,
        i: usize,
        snapshot: &HistorySnapshot,
    ) -> bool {
        let HistorySnapshot::Delta(delta) = snapshot else {
            return false;
        };
        if !delta.entities.is_empty()
            || delta.structure.is_some()
            || delta.active_layer.is_some()
            || delta.current_layout_before != delta.current_layout_after
            || delta.visibility_states.is_some()
            || !delta.parametric_constraints.is_empty()
            || !delta.reference_designations.is_empty()
            || delta.graph.is_some()
            || delta.named_parameters.is_some()
        {
            return true;
        }
        // Image loadedness and stat baselines are session-only. Root DWG XREF
        // unloaded flags are written by document_for_save and are material.
        delta
            .reference_session
            .as_ref()
            .is_some_and(|(before, after)| {
                self.tabs[i]
                    .scene
                    .session
                    .document
                    .block_records
                    .iter()
                    .any(|block| {
                        (block.flags.is_xref || block.flags.is_xref_overlay)
                            && before.xref_unloaded.is_unloaded(block.handle.value())
                                != after.xref_unloaded.is_unloaded(block.handle.value())
                    })
            })
    }

    pub(super) fn preserve_unknown_dirty_before(&mut self, i: usize) {
        // The legacy dirty-before flag reports prior unknown work. It cannot
        // be certified clean merely because a bootstrap token still matches.
        self.tabs[i]
            .history
            .checkpoint
            .invalidate_unrecorded_content();
        self.tabs[i].dirty = true;
    }
    pub(in crate::app) fn ensure_saved_content(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        tab.history.checkpoint.seed(tab.dirty);
        if !tab.saved_content.initialized {
            tab.saved_content.initialized = true;
            tab.saved_content.saved = tab.history.checkpoint.bootstrap_saved;
            tab.saved_content.generation = Some(tab.document_generation);
        }
    }
    /// Capture beside the exact document snapshot sent to a writer.
    pub(in crate::app) fn capture_content_version(
        &mut self,
        i: usize,
        path: &Path,
    ) -> ContentVersion {
        self.ensure_saved_content(i);
        let tab = &mut self.tabs[i];
        let stable =
            tab.history.pending.is_none() && !tab.history.commit_hook.has_unfinalized_live();
        let state = &mut tab.history.checkpoint;
        let known_clean = tab.saved_content.saved == Some(state.current);
        if stable && (state.current == 0 || (tab.dirty && known_clean)) {
            state.current = state.fresh();
        }
        // Open/held scopes cannot certify a reachable saved boundary yet.
        // Never claim equality for them: use an opaque saved point, and stay
        // conservatively dirty until a stable save establishes one.
        let content = if stable { state.current } else { state.fresh() };
        ContentVersion {
            tab_id: tab.id,
            generation: tab.document_generation,
            path: path.to_owned(),
            source_path: tab.current_path.clone(),
            state: content,
            stable,
            revision: tab.edit_revision,
            geometry: tab.scene.epochs.geometry_epoch,
            camera: tab.scene.epochs.camera_generation,
        }
    }

    /// Content equivalence alone does not authorize an old save continuation
    /// (e.g. close, or install a F1 replacement after Undo then Redo).
    pub(in crate::app) fn content_capture_still_exact(&self, version: &ContentVersion) -> bool {
        self.tabs
            .iter()
            .find(|tab| tab.id == version.tab_id)
            .is_some_and(|tab| {
                tab.document_generation == version.generation
                    && tab.edit_revision == version.revision
                    && tab.history.checkpoint.current == version.state
                    && (tab.current_path == version.source_path
                        || tab.current_path.as_deref() == Some(version.path.as_path()))
                    && tab.scene.epochs.geometry_epoch == version.geometry
                    && tab.scene.epochs.camera_generation == version.camera
            })
    }

    /// Confirm only after durable success, using the writer's captured version,
    /// not the then-current revision. B becomes baseline even when C is current.
    pub(in crate::app) fn confirm_persisted_content(
        &mut self,
        version: ContentVersion,
        path: &Path,
    ) -> bool {
        if version.path != path {
            return false;
        }
        let Some(i) = self.tabs.iter().position(|tab| {
            tab.id == version.tab_id && tab.document_generation == version.generation
        }) else {
            return false;
        };
        let tab = &mut self.tabs[i];
        // The caller must first adopt a confirmed Save As destination. Project
        // callers use their durable drawing path, never a temporary export.
        if tab.current_path.as_deref() != Some(path) {
            return false;
        }
        tab.saved_content.initialized = true;
        tab.saved_content.saved = Some(version.state);
        tab.saved_content.saved_path = Some(path.to_owned());
        tab.saved_content.generation = Some(tab.document_generation);
        tab.dirty = !version.stable || tab.history.checkpoint.current != version.state;
        true
    }

    #[cfg(test)]
    pub(in crate::app) fn content_matches_persisted(&self, i: usize) -> bool {
        self.restored_content_is_saved(i) && !self.tabs[i].dirty
    }

    /// A known persistent write without a history transition must declare that
    /// loss of lineage explicitly. Do not infer it from revision/camera guards.
    pub(in crate::app) fn note_unrecorded_persistent_content(&mut self, i: usize) {
        self.tabs[i]
            .history
            .checkpoint
            .invalidate_unrecorded_content();
        self.tabs[i].dirty = true;
    }

    pub(in crate::app) fn restored_content_is_saved(&self, i: usize) -> bool {
        let tab = &self.tabs[i];
        let state = &tab.saved_content;
        state.initialized
            && state.generation == Some(tab.document_generation)
            && tab.history.checkpoint.current != 0
            && state.saved == Some(tab.history.checkpoint.current)
            && state
                .saved_path
                .as_ref()
                .is_none_or(|path| tab.current_path.as_ref() == Some(path))
    }

    /// Explicit lifecycle hook after a real open, or after F1 has validated its
    /// full captured identity and installed the document actually written. This
    /// does not authorize installation; the existing race/CAS guards still do.
    fn reset_installed_content_checkpoint(&mut self, i: usize, path: &Path, clean: bool) -> bool {
        if self.tabs[i].current_path.as_deref() != Some(path) {
            return false;
        }
        let tab = &mut self.tabs[i];
        let state = &mut tab.history.checkpoint;
        state.initialized = true;
        state.current = state.fresh();
        state.invalidate_transition_lineage();
        tab.saved_content.initialized = true;
        tab.saved_content.saved = clean.then_some(state.current);
        tab.saved_content.saved_path = Some(path.to_owned());
        tab.saved_content.generation = Some(tab.document_generation);
        tab.saved_content.native_saves.clear();
        tab.dirty = !clean;
        true
    }

    pub(in crate::app) fn adopt_loaded_content(&mut self, i: usize, path: &Path) -> bool {
        // Repairs/recovery that deliberately opened dirty remain unsaved.
        let clean = !self.tabs[i].dirty;
        self.reset_installed_content_checkpoint(i, path, clean)
    }

    pub(in crate::app) fn adopt_fresh_untitled_content(&mut self, i: usize) -> bool {
        let tab = &mut self.tabs[i];
        if tab.current_path.is_some() || tab.dirty {
            return false;
        }
        tab.saved_content.initialized = true;
        tab.saved_content.saved = Some(tab.history.checkpoint.current);
        tab.saved_content.saved_path = None;
        tab.saved_content.generation = Some(tab.document_generation);
        true
    }

    #[cfg(feature = "electrical-project")]
    pub(in crate::app) fn adopt_confirmed_replacement(&mut self, i: usize, path: &Path) -> bool {
        // PRECONDITION: caller validated the captured identity before replacing
        // the document and installed the version actually written, not current C.
        self.reset_installed_content_checkpoint(i, path, true)
    }

    /// A project writer published a new image, rather than the captured
    /// resident image. Until that image is installed, no reachable history
    /// point is known to equal the new persisted content.
    #[cfg(feature = "electrical-project")]
    pub(in crate::app) fn confirm_persisted_replacement(
        &mut self,
        before: &ContentVersion,
        path: &Path,
    ) -> bool {
        if before.path != path {
            return false;
        }
        let Some(tab) = self.tabs.iter_mut().find(|tab| {
            tab.id == before.tab_id
                && tab.document_generation == before.generation
                && tab.current_path.as_deref() == Some(path)
        }) else {
            return false;
        };
        tab.saved_content.initialized = true;
        tab.saved_content.saved = Some(new_content_token());
        tab.saved_content.saved_path = Some(path.to_owned());
        tab.saved_content.generation = Some(tab.document_generation);
        tab.dirty = true;
        true
    }

    /// A completion observed that its published file is no longer current.
    /// Forget the saved point without pretending the resident content changed.
    #[cfg(feature = "electrical-project")]
    pub(in crate::app) fn invalidate_persisted_content(&mut self, i: usize) {
        let tab = &mut self.tabs[i];
        tab.saved_content.initialized = true;
        tab.saved_content.saved = None;
        tab.saved_content.saved_path = tab.current_path.clone();
        tab.saved_content.generation = Some(tab.document_generation);
        tab.dirty = true;
    }
}
