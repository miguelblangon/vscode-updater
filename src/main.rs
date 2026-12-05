//! vscode-updater — actualizador gráfico de VS Code para CachyOS/Arch.
//!
//! ## Qué hace
//!
//! Compara la versión instalada del paquete AUR
//! `visual-studio-code-bin` (leída de pacman) con la última publicada
//! en GitHub, y permite actualizar con un botón: `paru` reconstruye el
//! paquete y `pkexec` pide la contraseña en una ventana gráfica.
//!
//! ## Arquitectura hexagonal, en un vistazo
//!
//! ```text
//!            ┌────────────────────────────────────────────┐
//!            │                  dominio                   │
//!            │   Version, UpdateState, decide()           │
//!            │        (lógica pura, con tests)            │
//!            └────────────────▲───────────────────────────┘
//!                             │ dependen de él
//!   gui (iced) ──────► puertos (traits) ◄────── adapters
//!   pacman · github · paru          (implementan los traits)
//! ```
//!
//! - `domain/`: las reglas de negocio. No conocen el sistema ni la red.
//! - `ports/`: los contratos («qué necesitamos»), como traits.
//! - `adapters/`: las implementaciones concretas (GitHub, pacman, paru).
//! - `gui/`: la ventana iced; también es un adaptador, el que habla
//!   con las personas.
//!
//! Este fichero es la **raíz de composición**: el único sitio donde se
//! conectan las piezas. Construye los adaptadores concretos, los mete
//! en sus puertos (`Arc<dyn Trait>`) y se los entrega a la GUI. Es el
//! único lugar que conoce los tipos concretos; todo lo demás depende
//! solo de abstracciones.

mod adapters;
mod domain;
mod gui;
mod ports;

use std::sync::Arc;

use adapters::aur::ParuUpdater;
use adapters::clean::SystemCleaner;
use adapters::github::GitHubLatest;
use adapters::pacman::PacmanInstalled;
use gui::app::Ports;

fn main() -> iced::Result {
    // Si las piezas no se pueden montar (falta HOME, por ejemplo), es
    // mejor un mensaje claro en la terminal que un pánico en la ventana.
    match build_ports() {
        Ok(ports) => gui::app::run(ports),
        Err(message) => {
            eprintln!("vscode-updater: {message}");
            std::process::exit(1);
        }
    }
}

/// Construye los adaptadores concretos y los entrega como puertos.
///
/// Esta es la única función del proyecto que conoce los tipos
/// concretos (`GitHubLatest`, `PacmanInstalled`, `ParuUpdater`). Si
/// mañana cambia GitHub por otra fuente, solo cambia una línea aquí.
fn build_ports() -> Result<Ports, String> {
    let latest = GitHubLatest::new().map_err(|error| error.to_string())?;
    let updater = ParuUpdater::new().map_err(|error| error.to_string())?;

    Ok(Ports {
        installed: Arc::new(PacmanInstalled),
        latest: Arc::new(latest),
        updater: Arc::new(updater),
        cleaner: Arc::new(SystemCleaner),
    })
}
