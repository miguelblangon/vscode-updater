//! Adaptador: la ventana (iced 0.14).
//!
//! Esta es la única parte del proyecto que conoce iced. Todo lo demás
//! (dominio, puertos, adaptadores de pacman/GitHub/paru) funcionaría
//! igual desde una interfaz de terminal.
//!
//! ## La arquitectura Elm, en cuatro piezas
//!
//! iced funciona con un bucle muy predecible:
//!
//! 1. **Estado** ([`App`]): TODO lo que la ventana necesita para
//!    pintarse. Si algo no está aquí, la ventana no puede saberlo.
//! 2. **Mensaje** ([`Message`]): todo lo que puede pasar (pulsa un
//!    botón, llegan las versiones, termina la actualización…).
//! 3. **[`update`]**: recibe un mensaje, muta el estado y puede
//!    devolver una [`Task`]: trabajo de fondo que iced ejecutará fuera
//!    del hilo de la interfaz y devolverá como otro mensaje.
//! 4. **[`view`]**: recibe el estado y devuelve los widgets a pintar.
//!
//! El bucle es: mensaje → update → (task → mensaje) → view → mensaje…
//! Ningún widget «hace cosas» por su cuenta: todos emiten mensajes y
//! deja de `update` el decide qué hacer.
//!
//! ## ¿Por qué el bloqueo no congela la ventana?
//!
//! Las [`Task`] se ejecutan en un pool de hilos (uno por CPU, lo
//! verifica el ejecutor `futures::executor::ThreadPool` que usa iced
//! por defecto). El bucle de eventos de la ventana vive en el hilo
//! principal, separado del pool. Así, cuando `paru` tarda minutos, lo
//! que se bloquea es un worker del pool, no la interfaz: la ventana
//! sigue respondiendo y puede mostrar «Actualizando…».

use std::fmt;
use std::sync::Arc;

use iced::widget::{button, column, row, scrollable, space, text, Column};
use iced::{color, Size, Task};

use crate::domain::update::{decide, UpdateState};
use crate::domain::version::Version;
use crate::ports::{
    InstalledError, InstalledVersionSource, LatestVersionSource, SourceError, UpdateError,
    UpdateOutcome, Updater,
};

// ---------------------------------------------------------------------------
// Puertos que necesita la interfaz (inyectados desde main, no construidos aquí)
// ---------------------------------------------------------------------------

/// Las tres «máquinas» que la ventana usa sin saber qué hay detrás.
///
/// Fíjate en el tipo: `Arc<dyn Trait>`, no tipos concretos. La GUI
/// depende de los CONTRATOS (`LatestVersionSource`, …), nunca de
/// `GitHubLatest` o `ParuUpdater`. Eso es la inversión de dependencias
/// de la hexagonal: las flechas apuntan hacia dentro.
///
/// `Arc` porque los hilos del pool necesitan propiedad compartida
/// ('static + Send); `Clone` se deriva porque cada tarea clona los
/// `Arc` que captura.
#[derive(Clone)]
pub struct Ports {
    /// ¿Qué versión de VS Code está instalada en este equipo?
    pub installed: Arc<dyn InstalledVersionSource + Send + Sync>,
    /// ¿Cuál es la última versión publicada?
    pub latest: Arc<dyn LatestVersionSource + Send + Sync>,
    /// Ejecuta la actualización real del sistema.
    pub updater: Arc<dyn Updater + Send + Sync>,
}

// ---------------------------------------------------------------------------
// Mensajes: todo lo que puede pasar
// ---------------------------------------------------------------------------

/// Los únicos eventos que la ventana reconoce.
///
/// Cada variante es un «hecho» del mundo que la interfaz debe
/// procesar: o bien lo pidió el usuario, o lo terminó una tarea de fondo.
#[derive(Debug, Clone)]
pub enum Message {
    /// Comprueba las versiones (al arrancar y al pulsar «Reintentar»).
    CheckVersions,
    /// La comprobación terminó: las dos versiones, o el motivo del fallo.
    VersionsArrived(Result<(Version, Version), CheckError>),
    /// El usuario pidió actualizar.
    UpdateRequested,
    /// `paru` terminó: resultado de la actualización o motivo del fallo.
    UpdateFinished(Result<UpdateOutcome, UpdateError>),
}

/// Por qué falló la comprobación de versiones.
///
/// Cada puerto tiene su propio tipo de error; aquí los reunimos en uno
/// solo para que la interfaz trate «un fallo antes de comparar» de una
/// manera. El mensaje concreto viaja dentro.
#[derive(Debug, Clone)]
pub enum CheckError {
    /// Falló la lectura de la versión instalada (pacman).
    Installed(InstalledError),
    /// Falló la consulta de la última versión (GitHub).
    Latest(SourceError),
}

impl fmt::Display for CheckError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CheckError::Installed(error) => write!(f, "{error}"),
            CheckError::Latest(error) => write!(f, "{error}"),
        }
    }
}

// ---------------------------------------------------------------------------
// Estado
// ---------------------------------------------------------------------------

/// En qué momento de su vida está la aplicación.
///
/// Modelar las fases como un enum (y no como varios `bool`) evita
/// estados imposibles: «comprobando Y actualizando a la vez» no puede
/// existir porque son variantes distintas.
#[derive(Debug, Clone)]
pub enum Phase {
    /// Consultando pacman y GitHub.
    Checking,
    /// Versiones conocidas; [`App::situation`] dice qué corresponde hacer.
    Ready,
    /// Algo falló antes de poder comparar; guardamos el motivo.
    Broken(String),
    /// `paru` está en marcha; la ventana sigue viva gracias al pool.
    Updating,
}

/// El estado completo de la ventana.
pub struct App {
    /// Las máquinas inyectadas (ver [`Ports`]).
    ports: Ports,
    /// Versión instalada, si ya la conocemos.
    installed: Option<Version>,
    /// Última versión disponible, si ya la conocemos.
    latest: Option<Version>,
    /// En qué fase está la aplicación.
    phase: Phase,
    /// Registro de la última actualización (salida de `paru`), para
    /// que la persona vea qué pasó de verdad.
    log: String,
}

impl App {
    /// Prepara el arranque: estado inicial + la tarea que trae las
    /// versiones. iced llama a esta función una vez al abrir la ventana.
    fn start(ports: Ports) -> (Self, Task<Message>) {
        let app = Self {
            ports,
            installed: None,
            latest: None,
            phase: Phase::Checking,
            log: String::new(),
        };

        let task = Self::check_versions(&app.ports);
        (app, task)
    }

    /// Devuelve una tarea que consulta las dos versiones en segundo plano.
    ///
    /// Las llamadas son bloqueantes (reqwest blocking, pacman), pero eso
    /// es seguro aquí: la tarea se ejecuta en un worker del pool, lejos
    /// del hilo de la ventana (ver la nota del módulo).
    fn check_versions(ports: &Ports) -> Task<Message> {
        // Clonamos los Arc ANTES de moverlos dentro del async: cada
        // tarea necesita su propia referencia compartida.
        let installed_source = Arc::clone(&ports.installed);
        let latest_source = Arc::clone(&ports.latest);

        Task::perform(
            async move {
                let installed = installed_source.installed();
                let latest = latest_source.latest();
                (installed, latest)
            },
            // Esta función traduce el resultado «plano» de la tarea al
            // mensaje que entiende update. Prioridad al error de la
            // versión instalada: sin ella, la comparación no tiene caso.
            |(installed, latest)| match (installed, latest) {
                (Ok(installed), Ok(latest)) => {
                    Message::VersionsArrived(Ok((installed, latest)))
                }
                (Err(error), _) => Message::VersionsArrived(Err(CheckError::Installed(error))),
                (_, Err(error)) => Message::VersionsArrived(Err(CheckError::Latest(error))),
            },
        )
    }

    /// La decisión de negocio, si ya hay versiones que comparar.
    ///
    /// Aquí la GUI pregunta al DOMINIO (`decide`), no inventa reglas
    /// propias: «¿hay actualización?» es una pregunta del negocio.
    fn situation(&self) -> Option<UpdateState> {
        match (self.installed, self.latest) {
            (Some(installed), Some(latest)) => Some(decide(installed, latest)),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------
// update: mensajes entran, estado muta, tareas salen
// ---------------------------------------------------------------------------

/// Procesa un mensaje. Devuelve la tarea de fondo que corresponda
/// ( [`Task::none`] si no hay ninguna).
pub fn update(app: &mut App, message: Message) -> Task<Message> {
    match message {
        Message::CheckVersions => {
            app.phase = Phase::Checking;
            app.log.clear();
            App::check_versions(&app.ports)
        }

        Message::VersionsArrived(Ok((installed, latest))) => {
            app.installed = Some(installed);
            app.latest = Some(latest);
            app.phase = Phase::Ready;
            Task::none()
        }

        Message::VersionsArrived(Err(error)) => {
            app.phase = Phase::Broken(error.to_string());
            Task::none()
        }

        Message::UpdateRequested => {
            app.phase = Phase::Updating;
            app.log = "Preparando la actualización…".to_owned();

            // El actualizador tarda minutos; va en su tarea. Clonamos el
            // Arc para que la tarea tenga su propia referencia.
            let updater = Arc::clone(&app.ports.updater);
            Task::perform(async move { updater.update() }, Message::UpdateFinished)
        }

        Message::UpdateFinished(Ok(outcome)) => {
            // Mostramos el registro de paru y volvemos a comprobar las
            // versiones: así la ventana termina contando la verdad
            // («estás al día») en vez de pedir una actualización ya hecha.
            app.log = outcome.log_tail;
            app.phase = Phase::Checking;
            App::check_versions(&app.ports)
        }

        Message::UpdateFinished(Err(error)) => {
            // Caso típico: la contraseña gráfica se canceló o pacman
            // devolvió error. El detalle ya viene dentro del error.
            app.log.clear();
            app.phase = Phase::Broken(error.to_string());
            Task::none()
        }
    }
}

// ---------------------------------------------------------------------------
// view: el estado se convierte en widgets
// ---------------------------------------------------------------------------

/// Pinta la ventana a partir del estado. La función NO muta nada:
/// iced la llama cada vez que el estado cambia (o la ventana se redimensiona).
pub fn view(app: &App) -> Column<'_, Message> {
    let title = text("Actualizador de VS Code").size(26);

    // Las dos versiones, lado a lado. Un guión largo (—) cuando aún
    // no conocemos un valor: la ventana nunca deja huecos misteriosos.
    let versions = row![
        text(format!(
            "Instalada: {}",
            app.installed.map_or("—".to_owned(), |v| v.to_string())
        )),
        text("·"),
        text(format!(
            "Última disponible: {}",
            app.latest.map_or("—".to_owned(), |v| v.to_string())
        )),
    ]
    .spacing(10);

    // La frase de estado, con su color. Todas las ramas devuelven el
    // mismo tipo (Text), así que el enum de fases se puede matchear sin
    // convertir nada a la fuerza.
    let situation = app.situation();
    let status = match &app.phase {
        Phase::Checking => text("Comprobando versiones…"),
        Phase::Updating => text("Actualizando… esto puede tardar unos minutos."),
        Phase::Broken(reason) => text(format!("Algo falló: {reason}")).color(color!(0xc0392b)),
        Phase::Ready => match situation {
            Some(UpdateState::UpToDate) => text("Estás al día ✔").color(color!(0x27ae60)),
            Some(UpdateState::UpdateAvailable) => text("Hay una versión nueva disponible."),
            None => text(""),
        },
    };

    // El botón principal cambia según la fase. Un botón sin
    // `on_press` queda deshabilitado automáticamente en iced: así
    // «Comprobando…» y «Actualizando…» no se pueden pulsar dos veces.
    let actions = match (&app.phase, situation) {
        (Phase::Checking, _) => button("Comprobando…"),
        (Phase::Updating, _) => button("Actualizando…"),
        (Phase::Broken(_), _) => button("Reintentar").on_press(Message::CheckVersions),
        (Phase::Ready, Some(UpdateState::UpdateAvailable)) => {
            let target = app.latest.map_or_else(|| "?".to_owned(), |v| v.to_string());
            button(text(format!("Actualizar a {target}")))
                .style(button::primary)
                .on_press(Message::UpdateRequested)
        }
        (Phase::Ready, _) => button("Comprobar de nuevo").on_press(Message::CheckVersions),
    };

    // El registro de la actualización, siempre presente pero plegado a
    // una altura fija: si está vacío se ve el aviso grisáceo, y si hay
    // salida de paru, se puede hacer scroll para leerla entera.
    let log_text = if app.log.is_empty() {
        "Aquí aparecerá el registro de la actualización…".to_owned()
    } else {
        app.log.clone()
    };
    let log = scrollable(text(log_text)).height(140);

    column![title, versions, status, actions, space().height(4), log]
        .spacing(12)
        .padding(24)
        .width(520.0)
}

// ---------------------------------------------------------------------------
// Arranque
// ---------------------------------------------------------------------------

/// Monta la aplicación con las piezas que `main` inyectó y la ejecuta.
///
/// El closure `start` captura `ports` por movimiento y lo clona en cada
/// llamada: iced pide el estado inicial con `Fn() -> (Estado, Tarea)`,
/// y así la función cumple el contrato sin necesitar estado global.
pub fn run(ports: Ports) -> iced::Result {
    let start = move || App::start(ports.clone());

    iced::application(start, update, view)
        .title("Actualizador de VS Code")
        .centered()
        .window_size(Size::new(560.0, 560.0))
        .run()
}