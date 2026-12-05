//! La pregunta de negocio de la aplicación: «¿tengo actualización?».
//!
//! Comparar dos versiones ya está en [`super::version`]; aquí está la
//! decisión con nombre propio, para que la interfaz hable el mismo
//! idioma que el dominio.

use super::version::Version;

/// Las dos únicas respuestas posibles al comparar la versión instalada
/// con la última disponible.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateState {
    /// Ya estás en la última versión; no hay nada que hacer.
    UpToDate,
    /// Hay una versión más nueva; conviene actualizar.
    UpdateAvailable,
}

/// Compara las dos versiones y responde la pregunta de negocio.
///
/// Recibe `latest` como argumento en vez de ir a buscarlo: el dominio no
/// sabe de dónde salen las versiones (eso es tarea de los adaptadores a
/// través de los puertos). Así esta función se prueba sin red ni sistema.
pub fn decide(installed: Version, latest: Version) -> UpdateState {
    if latest > installed {
        UpdateState::UpdateAvailable
    } else {
        // Incluye el caso de «la última informada es más antigua»
        // (un feed roto): nunca ofrecemos «actualizar» hacia atrás.
        UpdateState::UpToDate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecta_actualizacion_disponible() {
        let installed: Version = "1.135.0".parse().unwrap();
        let latest: Version = "1.149.0".parse().unwrap();
        assert_eq!(decide(installed, latest), UpdateState::UpdateAvailable);
    }

    #[test]
    fn reconoce_estar_al_dia() {
        let v: Version = "1.149.0".parse().unwrap();
        assert_eq!(decide(v, v), UpdateState::UpToDate);
    }

    #[test]
    fn nunca_ofrece_bajar_de_version() {
        // Si «la última» llegara siendo más antigua, no hay actualización.
        let installed: Version = "1.149.0".parse().unwrap();
        let latest: Version = "1.135.0".parse().unwrap();
        assert_eq!(decide(installed, latest), UpdateState::UpToDate);
    }
}
