//! Identidade mecânica portável e regras de BOM plana.
//!
//! Este crate não tem geometria CAD, E/S, interface, relógio nem estado global.
//! Os IDs de entidade são handles opacos fornecidos pelo adaptador. Os perfis são
//! padrões de autoria, não alegações de conformidade com uma norma publicada.

mod audit;
mod document;
mod model;

pub use model::*;
