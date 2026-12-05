//! Adaptadores: implementaciones concretas de los puertos.
//!
//! Cada módulo habla UNA cosa del mundo real (GitHub, pacman, paru) y
//! traduce sus respuestas al idioma del dominio. La función de parseo de
//! cada adaptador se separa como función pura y recibe sus pruebas
//! unitarias: así la lógica se verifica sin red ni sistema.

pub mod aur;
pub mod clean;
pub mod github;
pub mod pacman;
