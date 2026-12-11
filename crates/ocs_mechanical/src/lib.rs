//! Identidade mecânica portável e regras de lista de materiais (BOM) plana.
//!
//! Este crate não tem geometria CAD, E/S, interface, relógio nem estado global.
//! Os IDs de entidade são identificadores opacos fornecidos pelo adaptador. Os perfis são
//! padrões de autoria, não alegações de conformidade com uma norma publicada.

mod audit;
mod document;
mod model;

pub use model::*;
