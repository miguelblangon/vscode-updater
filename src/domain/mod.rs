//! Dominio: el corazón de la aplicación.
//!
//! Esta capa NO conoce GitHub, el sistema de ficheros, iced ni nada
//! externo. Solo guarda
//! las reglas de negocio: qué es una versión de VS Code, cómo se comparan
//! y qué significa «hay actualización disponible».
//!
//! En la arquitectura hexagonal el dominio queda en el centro: todas las
//! flechas de dependencia apuntan hacia aquí, y desde aquí no sale
//! ninguna flecha hacia afuera. Por eso se prueba sin sistema ni red.

pub mod update;
pub mod version;
