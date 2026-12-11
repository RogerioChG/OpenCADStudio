//! Publica um projeto novo a partir de um conjunto de fontes completo e já validado.
//! Sem dependência de CAD/interface: o hospedeiro decodifica e prepara toda fonte antes.
use crate::{Manifest, Repository, Result, Session};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

impl Repository {
    pub async fn create_with_sources(
        self,
        manifest: Manifest,
        files: BTreeMap<String, Vec<u8>>,
    ) -> Result<Session> {
        manifest.validate()?;
        manifest.validate_manifest_location(self.filename()?)?;
        if !manifest.catalogs.is_empty() {
            return Err("Source-only project creation does not accept SQLite catalogs".into());
        }
        let expected: BTreeSet<_> = manifest
            .sheets
            .iter()
            .map(|s| s.path.clone())
            .chain(manifest.dependencies.iter().cloned())
            .collect();
        let supplied: BTreeSet<_> = files.keys().cloned().collect();
        if supplied != expected {
            return Err(format!("Project source set must exactly match sheets and dependencies; missing {:?}; extra {:?}", expected.difference(&supplied).collect::<Vec<_>>(), supplied.difference(&expected).collect::<Vec<_>>()));
        }
        for (path, bytes) in &files {
            crate::manifest::relative(path)?;
            if bytes.starts_with(b"SQLite format 3\0") {
                return Err(format!(
                    "SQLite source cannot be published as an ordinary project file: {path}"
                ));
            }
        }
        // Toda validação pura vem antes até da criação do arquivo de trava nativo.
        let manifest_bytes = manifest.bytes()?;
        let filename = self.filename()?.to_string();
        #[cfg(not(target_arch = "wasm32"))]
        let lease = self.acquire()?;
        self.preflight_new(&manifest).await?;
        let context = format!(
            "manifest={}, owner={}, logical={}",
            self.manifest, manifest.id, manifest.logical
        );
        let mut completed = Vec::<String>::new();
        let mut attempted = manifest.logical.clone();
        let mut manifest_published = false;
        let result: Result<Session> = async {
            self.database(
                json!({"op":"create_logical","path":manifest.logical,"owner":manifest.id}),
            )
            .await?;
            completed.push(manifest.logical.clone());
            #[cfg(test)]
            checkpoint("after_logical")?;
            for (path, bytes) in files {
                attempted = path.clone();
                self.write(&path, &bytes, None, true).await?;
                completed.push(path);
                #[cfg(test)]
                checkpoint("after_source")?;
            }
            attempted = filename.clone();
            #[cfg(test)]
            checkpoint("before_manifest")?;
            self.write(&filename, &manifest_bytes, None, true).await?;
            manifest_published = true;
            completed.push(filename);
            #[cfg(test)]
            checkpoint("after_manifest")?;
            self.load(
                #[cfg(not(target_arch = "wasm32"))]
                lease,
            )
            .await
        }
        .await;
        result.map_err(|error|format!("Project publication requires explicit recovery; no automatic rollback: {context}; manifest_published={manifest_published}; completed/retained={completed:?}; attempted (verify whether retained)={attempted}; {error}"))
    }
}

// Oráculo de interrupção só para testes unitários. Sem gancho nem exportação em builds de produção.
#[cfg(test)]
thread_local! {static STOP: std::cell::Cell<Option<&'static str>> = const {std::cell::Cell::new(None)};}
#[cfg(test)]
fn checkpoint(phase: &'static str) -> Result<()> {
    STOP.with(|stop| {
        if stop.get() == Some(phase) {
            stop.set(None);
            Err(format!("Simulated interruption: {phase}"))
        } else {
            Ok(())
        }
    })
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    fn run<F: std::future::Future>(f: F) -> F::Output {
        let mut f = std::pin::pin!(f);
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        match f.as_mut().poll(&mut cx) {
            std::task::Poll::Ready(v) => v,
            _ => panic!("Native publication unexpectedly yielded"),
        }
    }
    fn staged() -> (Manifest, BTreeMap<String, Vec<u8>>) {
        let mut manifest = Manifest::new("Importação nova".into()).unwrap();
        manifest.sheets.push(crate::Sheet {
            id: crate::guid().unwrap(),
            path: "sheets/new.dwg".into(),
            number: "1".into(),
            drawing: String::new(),
            description: "Ação".into(),
            folder: String::new(),
            section: String::new(),
            subsection: String::new(),
            overrides: Default::default(),
        });
        manifest.dependencies.push("assets/resource.bin".into());
        (
            manifest,
            BTreeMap::from([
                ("sheets/new.dwg".into(), b"host-validated-CAD".to_vec()),
                ("assets/resource.bin".into(), vec![1, 2, 3]),
            ]),
        )
    }
    fn repo(dir: &std::path::Path) -> Repository {
        Repository::new(dir.join("new.ocep").to_string_lossy().into_owned()).unwrap()
    }
    #[test]
    fn sources_publish_manifest_last_and_reopen_correct_owner_without_index() {
        let dir = tempfile::tempdir().unwrap();
        let (manifest, files) = staged();
        let id = manifest.id.clone();
        let logical = manifest.logical.clone();
        let index = manifest.index.clone();
        let session = run(repo(dir.path()).create_with_sources(manifest, files.clone())).unwrap();
        assert_eq!(session.manifest.id, id);
        assert!(!dir.path().join(index).exists());
        assert_eq!(
            run(session
                .repo
                .database(json!({"op":"logical","path":logical,"command":{"op":"project_id"}})))
            .unwrap(),
            json!(id)
        );
        for (name, bytes) in files {
            assert_eq!(std::fs::read(dir.path().join(name)).unwrap(), bytes);
        }
        drop(session);
        let reopened = run(repo(dir.path()).open()).unwrap();
        assert_eq!(reopened.manifest.id, id);
    }
    #[test]
    fn missing_extra_catalog_and_identity_paths_fail_before_any_publication() {
        for mode in 0..4 {
            let dir = tempfile::tempdir().unwrap();
            let (mut manifest, mut files) = staged();
            match mode {
                0 => {
                    files.remove("sheets/new.dwg");
                }
                1 => {
                    files.insert("unexpected.bin".into(), vec![]);
                }
                2 => {
                    manifest.catalogs.push(crate::CatalogRef {
                        id: crate::guid().unwrap(),
                        path: "project.cat.db".into(),
                        external: false,
                    });
                }
                _ => {
                    manifest.sheets[0].path = "../escape.dwg".into();
                }
            }
            assert!(run(repo(dir.path()).create_with_sources(manifest, files)).is_err());
            assert_eq!(
                std::fs::read_dir(dir.path()).unwrap().count(),
                0,
                "Pure validation precedes SQL, sources and lock"
            );
        }
    }
    #[test]
    fn occupied_last_destination_preserves_all_existing_data() {
        let dir = tempfile::tempdir().unwrap();
        let (manifest, files) = staged();
        std::fs::create_dir(dir.path().join("sheets")).unwrap();
        std::fs::write(dir.path().join("sheets/new.dwg"), b"existing").unwrap();
        let logical = manifest.logical.clone();
        assert!(run(repo(dir.path()).create_with_sources(manifest, files)).is_err());
        assert_eq!(
            std::fs::read(dir.path().join("sheets/new.dwg")).unwrap(),
            b"existing"
        );
        assert!(!dir.path().join(logical).exists());
        assert!(!dir.path().join("new.ocep").exists());
    }
    #[test]
    fn interrupted_publication_reports_retained_paths_without_deleting_them() {
        for phase in [
            "after_logical",
            "after_source",
            "before_manifest",
            "after_manifest",
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (manifest, files) = staged();
            let logical = manifest.logical.clone();
            let id = manifest.id.clone();
            STOP.with(|stop| stop.set(Some(phase)));
            let error = run(repo(dir.path()).create_with_sources(manifest, files)).unwrap_err();
            for wanted in [
                "explicit recovery",
                "no automatic rollback",
                "new.ocep",
                id.as_str(),
                logical.as_str(),
                phase,
            ] {
                assert!(error.contains(wanted), "{error}");
            }
            assert!(dir.path().join(&logical).is_file());
            assert_eq!(
                dir.path().join("new.ocep").exists(),
                phase == "after_manifest"
            );
            if phase != "after_logical" {
                assert!(dir.path().join("assets/resource.bin").is_file());
            }
            if phase == "after_manifest" {
                assert_eq!(run(repo(dir.path()).open()).unwrap().manifest.id, id);
            }
        }
    }
    #[cfg(unix)]
    #[test]
    fn source_symlink_is_rejected_without_touching_external_file() {
        let dir = tempfile::tempdir().unwrap();
        let external = tempfile::tempdir().unwrap();
        std::fs::write(external.path().join("keep.bin"), b"keep").unwrap();
        std::os::unix::fs::symlink(external.path(), dir.path().join("assets")).unwrap();
        let (manifest, files) = staged();
        let logical = manifest.logical.clone();
        assert!(run(repo(dir.path()).create_with_sources(manifest, files)).is_err());
        assert!(!dir.path().join(logical).exists());
        assert_eq!(
            std::fs::read(external.path().join("keep.bin")).unwrap(),
            b"keep"
        );
    }
}
