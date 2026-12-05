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
            InstalledError::NotInstalled => {
                write!(f, "VS Code no está instalado en ~/.local/apps/vscode")
            }
            InstalledError::Query(detail) => {
                write!(f, "no se pudo consultar el paquete: {}", detail)
            }
        }
    }
}

impl std::error::Error for InstalledError {}

/// Puerto que ejecuta la actualización real del sistema.
pub trait Updater {
    /// Ejecuta la actualización hacia la versión `target`. Es
    /// **bloqueante**: quien llame a esto debe hacerlo en un hilo
    /// secundario, porque una actualización (descargar ~400 MB y
    /// descomprimirlos) tarda un rato.
    ///
    /// Durante la ejecución el actualizador debe informar el progreso
    /// llamando a `report` (líneas de salida, fases, bytes de la
    /// descarga) y, **siempre —también si falla antes de empezar—**,
    /// debe emitir `UpdateEvent::Finished` exactamente una vez justo
    /// antes de devolver su resultado. Ese evento es la señal de que
    /// la interfaz deja de pedir progreso.
    fn update(&self, target: Version, report: &dyn ProgressReporter) -> Result<(), UpdateError>;
}

/// Puerto para informar progreso: la vía por la que un actualizador
/// cuenta lo que va viendo mientras trabaja.
///
/// Es un trait (y no un `Fn` suelto) porque es un contrato con la
/// aplicación: quien implementa decide qué hace con cada evento (la
/// GUI los encola; un futuro modo silencioso los ignoraría).
pub trait ProgressReporter: Send + Sync {
    /// Recibe un evento de progreso. Debe ser rápido y nunca fallar:
    /// se llama desde los hilos que leen la salida de la herramienta.
    fn report(&self, event: UpdateEvent);
}

/// Un suceso del mundo de la actualización, traducido al idioma de la
/// aplicación.
#[derive(Debug, Clone)]
pub enum UpdateEvent {
    /// Una línea de la salida de la herramienta (para el registro en
    /// vivo de la ventana).
    Line(String),
    /// El estado del progreso: fase legible + posición de la barra
    /// (0.0..=1.0) + bytes de la descarga, cuando se conocen.
    Progress(ProgressUpdate),
    /// La actualización terminó (con éxito o con error). Llega justo
    /// antes de que `Updater::update` devuelva su resultado.
    Finished(Result<(), UpdateError>),
}

/// Una foto del progreso en un momento dado.
#[derive(Debug, Clone)]
pub struct ProgressUpdate {
    /// Nombre de la fase en lenguaje humano («Descargando el paquete…»).
    pub phase: String,
    /// Posición de la barra, 0.0..=1.0.
    pub fraction: f32,
    /// Bytes recibidos hasta ahora (solo durante la descarga).
    pub downloaded: Option<u64>,
    /// Bytes totales esperados (solo si se pudieron conocer).
    pub total: Option<u64>,
}

/// Por qué falló (o no pudo empezar) la actualización.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    /// Falta la herramienta necesaria (por ejemplo, `tar`).
    ToolMissing(String),
    /// La herramienta existió pero la actualización falló: descarga
    /// rota, sin espacio en disco, archivado corrupto…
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
