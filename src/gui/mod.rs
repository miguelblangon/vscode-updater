//! Adaptador: la interfaz gráfica de usuario.
//!
//! En la arquitectura hexagonal la GUI no es «el centro», es un
//! adaptador más: habla con el resto de la aplicación solo a través de
//! los puertos (`crate::ports`). Si mañana quisiéramos una versión de
//! terminal de esta misma app, el dominio y los adaptadores actuales
//! se reutilizarían intactos.

pub mod app;
