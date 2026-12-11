//! Descoberta somente leitura para o seletor de projetos do navegador.
#[cfg(target_arch = "wasm32")]
use super::*;

#[cfg(target_arch = "wasm32")]
impl OpenCADStudio {
    pub(super) fn project_browse(&mut self) -> Task<Message> {
        self.project_task(async {
            let projects = project::Repository::stored_projects()
                .await
                .map_err(|error| {
                    crate::t!("Could not list stored projects: %{error}", error = error)
                        .into_owned()
                })?;
            // Sem Session::refresh, Completion::session nem acesso ao banco:
            // o ciclo de vida SQLite do projeto ativo pertence a abrir/fechar.
            Ok(Completion {
                browser_projects: Some(projects),
                ..Default::default()
            })
        })
    }
}
