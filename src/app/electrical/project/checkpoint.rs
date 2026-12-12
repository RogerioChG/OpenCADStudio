//! Vincula as publicações do projeto ao conteúdo e ao caminho capturados pelo seu gravador.
use super::*;
use super::drawings::{SavedIdentity, Snapshot};
use std::path::Path;

impl OpenCADStudio {
    pub(super) fn project_capture_identity(&mut self, i: usize) -> SavedIdentity {
        let path = self.tabs[i].current_path.clone();
        let content = path.as_ref().map(|path| self.capture_content_version(i, path));
        let tab = &self.tabs[i];
        SavedIdentity {
            tab: tab.id, generation: tab.document_generation,
            revision: tab.edit_revision, geometry: tab.scene.epochs.geometry_epoch,
            camera: tab.scene.epochs.camera_generation, path, content,
        }
    }

    pub(super) fn project_capture_still_exact(&self, identity: &SavedIdentity) -> bool {
        identity.content.as_ref().is_some_and(|content| {
            self.content_capture_still_exact(content)
                && self.tabs.iter().any(|tab| {
                    tab.id == identity.tab && tab.document_generation == identity.generation
                        && tab.edit_revision == identity.revision
                        && tab.scene.epochs.geometry_epoch == identity.geometry
                        && tab.scene.epochs.camera_generation == identity.camera
                        && tab.current_path == identity.path
                })
        })
    }

    pub(super) fn project_capture_identities(&mut self, session: &Session) -> Result<Vec<SavedIdentity>, String> {
        self.project_capture_snapshots(session)
            .map(|snapshots| snapshots.into_iter().map(|snapshot| snapshot.identity).collect())
    }

    pub(super) fn project_capture_snapshots(&mut self, session: &Session) -> Result<Vec<Snapshot>, String> {
        let result = self.project_collect_snapshots(session);
        if let Err(error) = &result {
            // Falhas síncronas da verificação prévia aparecem no mesmo painel que
            // os erros devolvidos pelo worker assíncrono do projeto.
            self.palettes.electrical.project.error = Some(error.clone());
        }
        result
    }

    fn project_collect_snapshots(&mut self, session: &Session) -> Result<Vec<Snapshot>, String> {
        let mut snapshots = self.project_snapshots(session);
        for snapshot in &mut snapshots {
            let Some(i) = self.tabs.iter().position(|tab| {
                tab.id == snapshot.identity.tab
                    && tab.document_generation == snapshot.identity.generation
                    && tab.edit_revision == snapshot.identity.revision
                    && tab.current_path == snapshot.identity.path
            }) else {
                return Err(crate::t!("An open drawing changed during project update; its draft was preserved. Reload or recover explicitly.").into_owned());
            };
            if self.file_jobs.active_save_jobs.contains_key(&self.tabs[i].id)
                || self.pending.pending_native_thumbnail_save.as_ref()
                    .is_some_and(|pending| pending.tab_id == self.tabs[i].id)
            {
                return Err(crate::t!("Save already running for this drawing.").into_owned());
            }
            snapshot.identity = self.project_capture_identity(i);
            {
                let path = snapshot.identity.path.as_deref().ok_or_else(|| crate::t!("Project drawing has no source path").into_owned())?;
                let expected = snapshot.fingerprint.as_ref().ok_or_else(|| crate::t!("Project drawing has no confirmed loaded fingerprint").into_owned())?;
                Self::project_verify_publication(path, expected)?;
                snapshot.io_exclusion = self.tabs[i].edit_lease.as_ref()
                    .map(|lease| lease.retain_for_io_at(path).map(Arc::new))
                    .transpose().map_err(|error| error.to_string())?;
            }
        }
        Ok(snapshots)
    }

    fn project_verify_publication(path: &Path, expected: &crate::io::edit_lock::FileFingerprint) -> Result<(), String> {
        let current = crate::io::edit_lock::FileFingerprint::capture(path).map_err(|error| error.to_string())?;
        if &current != expected {
            return Err(crate::t!("Project drawing changed after publication; the open draft was preserved").into_owned());
        }
        Ok(())
    }

    fn project_refresh_published_lease(&mut self, i: usize, path: &Path, expected: &crate::io::edit_lock::FileFingerprint) -> Result<(), String> {
        Self::project_verify_publication(path, expected)?;
        if let Some(lease) = self.tabs[i].edit_lease.as_mut() {
            lease.validate_io_destination(path).map_err(|error| error.to_string())?;
            lease.refresh_drawing_lock_checked(path, |reader| {
                let current = match reader {
                    Some(reader) => crate::io::edit_lock::FileFingerprint::capture_from(reader),
                    None => crate::io::edit_lock::FileFingerprint::capture(path),
                }.map_err(|error| crate::io::edit_lock::EditLeaseError::Unavailable(error.to_string()))?;
                if &current == expected { Ok(()) } else {
                    Err(crate::io::edit_lock::EditLeaseError::Unavailable(
                        crate::t!("Project drawing changed after publication").into_owned()))
                }
            }).map_err(|error| error.to_string())?;
            self.tabs[i].edit_lock_conflict = false;
        }
        Ok(())
    }

    pub(super) fn project_confirm_saved(&mut self, saved: &[SavedIdentity], bases: &[SavedBase], error: &mut Option<String>) {
        let mut confirmed = std::collections::BTreeSet::new();
        for base in bases {
            let path = Path::new(&base.path);
            let Some(i) = self.tabs.iter().position(|tab| {
                tab.id == base.identity.tab && tab.document_generation == base.identity.generation
                    && tab.current_path.as_deref() == Some(path)
                    && base.identity.path.as_deref() == Some(path)
                    && base.identity.content.as_ref().is_some_and(|capture|
                        capture.path.as_path() == path && capture.tab_id == tab.id
                            && capture.generation == tab.document_generation)
            }) else { continue; };
            if let Err(reason) = self.project_refresh_published_lease(i, path, &base.fingerprint) {
                self.tabs[i].edit_lock_conflict = true;
                self.invalidate_persisted_content(i);
                error.get_or_insert(reason);
                continue;
            }
            self.palettes.electrical.project.document_bases.insert(
                (base.identity.tab, base.identity.generation),
                DocumentBase { path: base.path.clone(), hash: base.hash.clone() });
            { self.tabs[i].disk_fingerprint = Some(base.fingerprint.clone()); }
            confirmed.insert((base.identity.tab, base.identity.generation));
        }
        for identity in saved {
            if !confirmed.contains(&(identity.tab, identity.generation)) { continue; }
            let (Some(version), Some(path)) = (identity.content.clone(), identity.path.as_deref()) else {
                error.get_or_insert_with(|| crate::t!("Project save has no captured content version").into_owned());
                continue;
            };
            let exact = self.project_capture_still_exact(identity);
            if !self.confirm_persisted_content(version, path) {
                error.get_or_insert_with(|| crate::t!("Project save no longer belongs to the captured drawing").into_owned());
                continue;
            }
            if let Some(tab) = self.tabs.iter_mut().find(|tab| tab.id == identity.tab) {
                if exact && !tab.dirty { tab.scene.note_tables_saved(); }
                let observed = super::freshness::observed(tab);
                self.project_note_observed(observed);
            }
        }
    }

    pub(super) fn project_confirm_replacements(&mut self, replacements: Vec<Replacement>, error: &mut Option<String>) {
        for Replacement { identity, path, document, hash, fingerprint } in replacements {
            let path = std::path::PathBuf::from(path);
            let Some(i) = self.tabs.iter().position(|tab| {
                tab.id == identity.tab && tab.document_generation == identity.generation
                    && tab.current_path.as_deref() == Some(path.as_path())
                    && identity.path.as_deref() == Some(path.as_path())
            }) else {
                error.get_or_insert_with(|| crate::t!("An open drawing changed during project update; its draft was preserved. Reload or recover explicitly.").into_owned());
                continue;
            };
            let Some(version) = identity.content.as_ref() else {
                error.get_or_insert_with(|| crate::t!("Project replacement has no captured content version").into_owned());
                continue;
            };
            if let Err(reason) = Self::project_verify_publication(&path, &fingerprint) {
                self.invalidate_persisted_content(i);
                error.get_or_insert(reason);
                continue;
            }
            let exact = self.project_capture_still_exact(&identity);
            if !self.confirm_persisted_replacement(version, &path) { continue; }
            if !exact {
                // O B' persistido não é um ponto alcançável do histórico antigo de C.
                // Mantém o rascunho e sua antiga autoridade em disco, exigindo
                // recarga/recuperação explícita antes que ele possa sobrescrever o resultado do projeto.
                error.get_or_insert_with(|| crate::t!("An open drawing changed during project update; its draft was preserved. Reload or recover explicitly.").into_owned());
                continue;
            }
            if let Err(reason) = self.project_refresh_published_lease(i, &path, &fingerprint) {
                self.tabs[i].edit_lock_conflict = true;
                error.get_or_insert(reason);
                continue;
            }
            {
                let tab = &mut self.tabs[i];
                tab.scene.session.document = document;
                tab.scene.rebuild_derived_caches();
                tab.edit_revision = tab.edit_revision.wrapping_add(1);
                tab.header_osmode_sync = None;
                tab.header_osmode_preference = None;
                tab.scene.annotation_edits.dim_overrides = crate::scene::creation_style::header_dim_overrides(&tab.scene.session.document);
            }
            if i == self.active_tab { self.adopt_header_sysvars(i); }
            if !self.adopt_confirmed_replacement(i, &path) {
                self.note_unrecorded_persistent_content(i);
                error.get_or_insert_with(|| crate::t!("Could not adopt confirmed project replacement").into_owned());
                continue;
            }
            { self.tabs[i].disk_fingerprint = Some(fingerprint); }
            let tab = &self.tabs[i];
            self.palettes.electrical.project.document_bases.insert((tab.id, tab.document_generation),
                DocumentBase { path: path.to_string_lossy().into_owned(), hash });
            // O desenho instalado é o que a própria operação publicou: não é uma
            // edição que desatualize o índice.
            let observed = super::freshness::observed(&self.tabs[i]);
            self.project_note_observed(observed);
        }
    }

    /// Registra o estado atual de uma aba como já levado em conta pelo índice.
    fn project_note_observed(&mut self, observed: super::freshness::Observed) {
        let host = &mut self.palettes.electrical.project;
        if let Some(previous) = host.observed.iter_mut().find(|entry| entry.0 == observed.0) { *previous = observed; }
        else { host.observed.push(observed); }
    }
}
