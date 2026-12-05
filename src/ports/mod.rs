//! Puertos: los contratos entre la aplicación y el mundo exterior.
//!
//! Cada puerto es un *trait* que dice «qué» necesitamos (la última
//! versión, la instalada, ejecutar la actualización) sin decir «cómo».
//! Los adaptadores (`src/adapters/`) implementan estos traits.
//!
//! La interfaz gráfica solo habla con estos traits: podría funcionar con
//! cualquier otra implementación sin cambiar una línea. Eso es la
//! arquitectura hexagonal: el centro no conoce el exterior, el exterior
//! conoce al centro.
//!
//! Todos los puertos son síncronos a propósito: la ventana lanza cada
//! llamada en un hilo secundario para no congelarse. Menos magia async,
//! más piezas visibles.

use std::fmt;

use crate::domain::version::Version;

/// Puerto para la fuente de la última versión disponible.
pub trait LatestVersionSource {
    /// Devuelve la última versión publicada aguas arriba.
    fn latest(&self) -> Result<Version, SourceError>;
}

/// Por qué no pudimos saber la última versión.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// Falló la red o el servidor no respondió.
    Network(String),
    /// Llegó una respuesta, pero no la pudimos entender.
    Unexpected(String),
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SourceError::Network(detail) => write!(f, "fallo de red: {}", detail),
            SourceError::Unexpected(detail) => write!(f, "respuesta inesperada: {}", detail),
        }
    }
}

impl std::error::Error for SourceError {}

/// Puerto para la fuente de la versión instalada en este equipo.
pub trait InstalledVersionSource {
    /// Devuelve la versión instalada del paquete de VS Code.
    fn installed(&self) -> Result<Version, InstalledError>;
}

/// Por qué no pudimos saber qué versión está instalada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstalledError {
    /// El paquete no está instalado en este equipo.
    NotInstalled,
    /// La consulta falló o su respuesta no tuvo el formato esperado.
    Query(String),
}

impl fmt::Display for InstalledError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            InstalledError::NotInstalled => write!(f, "VS Code no está instalado (vía AUR)"),
            InstalledError::Query(detail) => write!(f, "no se pudo consultar el paquete: {}", detail),
        }
    }
}

impl std::error::Error for InstalledError {}

/// Puerto que ejecuta la actualización real del sistema.
pub trait Updater {
    /// Ejecuta la actualización. Es **bloqueante**: quien llame a esto
    /// debe hacerlo en un hilo secundario, porque una actualización
    /// (descarga + construcción del paquete) tarda minutos.
    fn update(&self) -> Result<UpdateOutcome, UpdateError>;
}

/// Lo que el actualizador reporta cuando tuvo éxito.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateOutcome {
    /// Cola final de la salida de la herramienta, para mostrarla en la
    /// ventana y que la persona vea qué pasó de verdad.
    pub log_tail: String,
}

/// Por qué falló (o no pudo empezar) la actualización.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    /// Falta la herramienta necesaria (por ejemplo, `paru`).
    ToolMissing(String),
    /// La herramienta existió pero la actualización falló: contraseña
    /// cancelada, pacman en error, descarga rota…
    Failed(String),
}

impl fmt::Display for UpdateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UpdateError::ToolMissing(detail) => write!(f, "herramienta faltante: {}", detail),
            UpdateError::Failed(detail) => write!(f, "la actualización falló: {}", detail),
        }
    }
}

impl std::error::Error for UpdateError {}