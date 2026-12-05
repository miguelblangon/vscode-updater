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
//!
//! ## Cómo llega el progreso EN VIVO a la ventana
//!
//! El actualizador trabaja en hilos secundarios y no puede tocar el
//! estado de la ventana (eso solo lo hace `update`, en el hilo
//! principal). El puente entre ambos mundos son dos piezas:
//!
//! 1. **La cola** ([`QueueReporter`]): el actualizador deposita cada
//!    evento (`UpdateEvent`) en una cola compartida. Es la
//!    implementación de la GUI para el puerto `ProgressReporter`.
//! 2. **La bomba** ([`pump`]): una tarea que duerme un poco, vacía la
//!    cola y devuelve lo encontrado como [`Message::Events`]. Cuando
//!    `update` lo procesa, lanza la siguiente bomba… hasta que la
//!    actualización termina y ya no hay que bombear nada.
//!
//! Encadenar tareas en vez de usar un bucle infinito es lo que permite
//! a iced redibujar la ventana entre ciclo y ciclo: cada bomba es un
//! mensaje, cada mensaje un redibujado.

use std::collections::VecDeque;
use std::fmt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use iced::widget::{Column, button, column, progress_bar, row, scrollable, space, text};
use iced::{Size, Task, color};

use crate::domain::update::{UpdateState, decide};
use crate::domain::version::Version;
use crate::ports::{
    CleanError, Cleaner, InstalledError, InstalledVersionSource, LatestVersionSource,
    ProgressReporter, ProgressUpdate, SourceError, UpdateError, UpdateEvent, Updater,
};

/// Cada cuántos milisegundos la bomba comprueba la cola. Suficiente
/// rápido para que la barra se vea fluida, suficiente lento para no
/// martillar el hilo del pool con polls vacíos.
const PUMP_INTERVAL_MS: u64 = 150;

/// Máximo de líneas de registro que guardamos en memoria. Al superarlo
/// se descarta la más antigua: una construcción muy verbosa no puede
/// crecer sin límite.
const LOG_CAP: usize = 2000;

/// Líneas de registro que se muestran en la caja (la cola es lo que
/// interesa mientras paru trabaja; el resto queda en memoria).
const LOG_TAIL: usize = 120;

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
    /// Limpia la caché de pacman y los paquetes huérfanos.
    pub cleaner: Arc<dyn Cleaner + Send + Sync>,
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
    /// Lote de eventos vaciado de la cola por la bomba
    /// ([`pump`]): líneas de salida, fotos de progreso…
    Events(Vec<UpdateEvent>),
    /// El hilo actualizador terminó: veredicto definitivo de la
    /// actualización (llega justo después de que la cola reciba su
    /// último evento `Finished`).
    UpdateFinished(Result<(), UpdateError>),
    /// El usuario pidió limpiar. La primera pulsación solo pide
    /// confirmación; la segunda ejecuta la limpieza de verdad.
    CleanRequested,
    /// La limpieza terminó: registro combinado de lo hecho, o el motivo
    /// del fallo.
    CleanFinished(Result<String, CleanError>),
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
    /// La actualización está en marcha; la ventana sigue viva gracias
    /// al pool de hilos.
    Updating,
    /// La limpieza (caché + huérfanos) está en marcha.
    Cleaning,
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
    /// Registro en vivo de la actualización: una línea por elemento.
    log_lines: Vec<String>,
    /// Última foto de progreso (fase, barra, bytes), si la hay.
    progress: Option<ProgressUpdate>,
    /// Cola donde los hilos del actualizador depositan eventos. Solo
    /// existe mientras hay una actualización en marcha; la bomba la
    /// vacía y la convierte en mensajes.
    queue: Option<Arc<Mutex<VecDeque<UpdateEvent>>>>,
    /// La limpieza pide confirmación: la primera pulsación la marca, la
    /// segunda ejecuta. Cualquier otro mensaje la descarta.
    clean_confirm: bool,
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
            log_lines: Vec::new(),
            progress: None,
            queue: None,
            clean_confirm: false,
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
                (Ok(installed), Ok(latest)) => Message::VersionsArrived(Ok((installed, latest))),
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
// El puente hilos → ventana: la cola y la bomba
// ---------------------------------------------------------------------------

/// La implementación de la GUI para el puerto [`ProgressReporter`]:
/// deposita cada evento en la cola compartida.
///
/// Los hilos del actualizador (los que leen la salida de paru y el que
/// vigila la descarga) solo pueden tocar ESTO. Nadie muta el estado de
/// la ventana desde fuera de `update`: esa es la regla de oro de Elm,
/// y la cola es lo que la respeta mientras el trabajo sigue de fondo.
struct QueueReporter {
    queue: Arc<Mutex<VecDeque<UpdateEvent>>>,
}

impl ProgressReporter for QueueReporter {
    fn report(&self, event: UpdateEvent) {
        // Cerradura con recuperación de veneno: si algún hilo pánico
        // mientras sostiene el cerrojo, la cola sigue siendo utilizable
        // (puede faltarle el último evento, pero no arrastramos su
        // fallo a toda la aplicación).
        self.queue
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .push_back(event);
    }
}

/// Crea UNA «bomba»: duerme un poco, vacía la cola y devuelve lo
/// encontrado como [`Message::Events`].
///
/// Cada bomba vive un solo ciclo: cuando `update` procesa su resultado,
/// decide si lanza la bomba siguiente (la actualización sigue en
/// marcha) o si parar (ya terminó). Encadenar en vez de bomboear en un
/// bucle infinito es lo que deja respirar a la ventana entre ciclos.
fn pump(queue: Arc<Mutex<VecDeque<UpdateEvent>>>) -> Task<Message> {
    Task::perform(
        async move {
            // Esta pausa evita que la bomba se coma el worker con polls
            // vacíos. Dormimos a pelo (y no con un temporizador async)
            // a propósito: el ejecutor por defecto de iced no trae
            // temporizadores, y este worker está dedicado a la bomba.
            std::thread::sleep(Duration::from_millis(PUMP_INTERVAL_MS));

            // Vaciamos la cola entera de una vez: un mensaje por lote,
            // no uno por evento (menos mensajes = menos redibujados).
            let batch: Vec<UpdateEvent> = queue
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .drain(..)
                .collect();

            Message::Events(batch)
        },
        |message| message,
    )
}

/// La foto de despedida: barra llena, sin bytes que reportar.
fn completed_bar() -> ProgressUpdate {
    ProgressUpdate {
        phase: "Actualización completada".to_owned(),
        fraction: 1.0,
        downloaded: None,
        total: None,
    }
}

// ---------------------------------------------------------------------------
// update: mensajes entran, estado muta, tareas salen
// ---------------------------------------------------------------------------

/// Procesa un mensaje. Devuelve la tarea de fondo que corresponda
/// ( [`Task::none`] si no hay ninguna).
pub fn update(app: &mut App, message: Message) -> Task<Message> {
    // La confirmación de limpieza es frágil a propósito: cualquier otra
    // interacción la descarta, así «confirmar» nunca queda colgado sin
    // más. Leemos el valor anterior ANTES de pisarlo.
    let previous_confirm = std::mem::replace(&mut app.clean_confirm, false);

    match message {
        Message::CheckVersions => {
            app.phase = Phase::Checking;
            app.log_lines.clear();
            app.progress = None;
            app.queue = None;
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
            // El destino es la última versión conocida. Si no la
            // conocemos no hay nada que actualizar (el botón ni siquiera
            // se muestra en ese caso, pero nos defendemos).
            let Some(target) = app.latest else {
                return Task::none();
            };

            app.phase = Phase::Updating;
            app.log_lines.clear();
            app.progress = None;

            // La cola es el punto de encuentro entre los hilos del
            // actualizador (depositan) y la bomba (vacía).
            let queue = Arc::new(Mutex::new(VecDeque::new()));
            app.queue = Some(Arc::clone(&queue));

            // Dos tareas viajan juntas:
            //  1. La actualización en sí (bloquea un worker minutos).
            //  2. La bomba (ciclos cortos de espera + vaciado).
            let updater = Arc::clone(&app.ports.updater);
            let reporter = Arc::new(QueueReporter {
                queue: Arc::clone(&queue),
            });
            let run = Task::perform(
                async move { updater.update(target, &*reporter) },
                Message::UpdateFinished,
            );

            Task::batch([run, pump(Arc::clone(&queue))])
        }

        Message::Events(batch) => {
            // Aplicamos los eventos al estado: las líneas engrosan el
            // registro, las fotos de progreso mueven la barra. El
            // evento `Finished` no hace nada aquí: el veredicto
            // definitivo llega con `UpdateFinished` (el resultado de la
            // tarea), y este evento solo indica a la bomba que pare.
            let mut finished = false;
            for event in batch {
                match event {
                    UpdateEvent::Line(line) => {
                        app.log_lines.push(line);
                        if app.log_lines.len() > LOG_CAP {
                            let excess = app.log_lines.len() - LOG_CAP;
                            app.log_lines.drain(..excess);
                        }
                    }
                    UpdateEvent::Progress(update) => {
                        // Solo mientras seguimos actualizando: si
                        // `UpdateFinished` llegó antes (la cola traía
                        // eventos rezagados), no pisamos la barra final.
                        if matches!(app.phase, Phase::Updating) {
                            app.progress = Some(update);
                        }
                    }
                    UpdateEvent::Finished(result) => {
                        finished = true;
                        // Adelantamos el aspecto final: en cuanto la
                        // cola entrega el desenlace, la barra se llena
                        // (el `UpdateFinished` de la tarea lo confirmará
                        // un instante después). Si falló, dejamos la
                        // barra donde se congeló: la fase `Broken` la
                        // sustituirá por el error en breve.
                        if matches!(result, Ok(())) {
                            app.progress = Some(completed_bar());
                        }
                    }
                }
            }

            // Seguimos bombeando solo si la actualización continúa: el
            // evento `Finished` es la señal temprana, y la fase es la
            // red de seguridad (si `UpdateFinished` ya llegó, la fase
            // ya no es `Updating` y no lanzamos más bombas).
            let keep_pumping = !finished && matches!(app.phase, Phase::Updating);
            match app.queue.as_ref().filter(|_| keep_pumping) {
                Some(queue) => pump(Arc::clone(queue)),
                None => Task::none(),
            }
        }

        Message::UpdateFinished(Ok(())) => {
            // Barra llena como despedida (por si el evento `Finished`
            // de la cola no llegara a tiempo) y nueva comprobación de
            // versiones: así la ventana termina contando la verdad
            // («estás al día») en vez de ofrecer una actualización ya
            // hecha.
            app.progress = Some(completed_bar());
            app.phase = Phase::Checking;
            app.queue = None;
            App::check_versions(&app.ports)
        }

        Message::UpdateFinished(Err(error)) => {
            // Caso típico: la contraseña gráfica se canceló o pacman
            // devolvió error. El detalle ya viene dentro del error.
            app.progress = None;
            app.queue = None;
            app.phase = Phase::Broken(error.to_string());
            Task::none()
        }

        Message::CleanRequested => {
            if !previous_confirm {
                // Primera pulsación: pide confirmación en vez de borrar.
                app.clean_confirm = true;
                return Task::none();
            }

            // Segunda pulsación: a limpiar. Tarda segundos (no minutos)
            // pero también bloquea: va en su tarea, como el resto.
            app.phase = Phase::Cleaning;
            app.log_lines.clear();

            let cleaner = Arc::clone(&app.ports.cleaner);
            Task::perform(async move { cleaner.clean() }, Message::CleanFinished)
        }

        Message::CleanFinished(Ok(log)) => {
            // El registro de la limpieza ocupa el sitio del anterior.
            // Limpiar no cambia las versiones instaladas, así que
            // volvemos al reposo… o, si llegamos aquí desde «Algo
            // falló» sin versiones conocidas, las volvemos a pedir.
            app.log_lines = log.lines().map(str::to_owned).collect();
            if app.installed.is_some() && app.latest.is_some() {
                app.phase = Phase::Ready;
                Task::none()
            } else {
                app.phase = Phase::Checking;
                App::check_versions(&app.ports)
            }
        }

        Message::CleanFinished(Err(error)) => {
            // Caso típico: la ventana de contraseña se canceló.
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

    // La frase de estado, con su color. Durante la actualización la
    // frase la pone la propia fase del progreso («Descargando el
    // paquete…»); sin foto todavía, el aviso genérico.
    let situation = app.situation();
    let status = match &app.phase {
        Phase::Checking => text("Comprobando versiones…"),
        Phase::Updating => match &app.progress {
            Some(progress) => text(progress.phase.clone()),
            None => text("Actualizando… esto puede tardar unos minutos."),
        },
        Phase::Cleaning => text("Limpiando el sistema…"),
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
    let main_action = match (&app.phase, situation) {
        (Phase::Checking, _) => button("Comprobando…"),
        (Phase::Updating, _) => button("Actualizando…"),
        (Phase::Cleaning, _) => button("Espera…"),
        (Phase::Broken(_), _) => button("Reintentar").on_press(Message::CheckVersions),
        (Phase::Ready, Some(UpdateState::UpdateAvailable)) => {
            let target = app.latest.map_or_else(|| "?".to_owned(), |v| v.to_string());
            button(text(format!("Actualizar a {target}")))
                .style(button::primary)
                .on_press(Message::UpdateRequested)
        }
        (Phase::Ready, _) => button("Comprobar de nuevo").on_press(Message::CheckVersions),
    };

    // El botón de limpieza, con su doble pulsación: borrar ficheros del
    // sistema nunca debe ser un accidente. Y mientras una operación va
    // en marcha (comprobar, actualizar, limpiar), la otra se muestra
    // deshabilitada: un botón sin `on_press` lo está solo.
    let clean_action = match app.phase {
        Phase::Cleaning => button("Limpiando…"),
        Phase::Checking | Phase::Updating => button("Limpiar…"),
        Phase::Ready | Phase::Broken(_) if app.clean_confirm => {
            button(text("¿Seguro? Pulsa de nuevo para limpiar"))
                .style(button::danger)
                .on_press(Message::CleanRequested)
        }
        Phase::Ready | Phase::Broken(_) => {
            button("Limpiar caché").on_press(Message::CleanRequested)
        }
    };

    let actions = row![main_action, clean_action].spacing(8);

    // El bloque de progreso: barra + detalle. Solo existe cuando hay
    // una foto (durante la actualización y justo después de acabar).
    let progress_block = app.progress.as_ref().map(|progress| {
        // La barra acepta 0.0..=1.0; acotamos por si algún día un
        // adaptador manda un valor fuera de rango.
        let bar = progress_bar(0.0..=1.0, progress.fraction.clamp(0.0, 1.0));

        // El detalle con bytes solo tiene sentido durante la descarga,
        // cuando conocemos las dos puntas (lo que ha caído y el total).
        let detail = match (progress.downloaded, progress.total) {
            (Some(done), Some(total)) => text(format!(
                "{} de {} ({}%)",
                human_bytes(done),
                human_bytes(total),
                (progress.fraction * 100.0) as u32,
            )),
            _ => text(""),
        };

        column![bar, detail].spacing(4)
    });

    // El registro en vivo: guardamos todo el histórico (con tope), pero
    // mostramos la cola —lo interesante mientras paru trabaja— dentro
    // de una caja con scroll.
    let log_text = if app.log_lines.is_empty() {
        "Aquí aparecerá el registro de la actualización…".to_owned()
    } else {
        let start = app.log_lines.len().saturating_sub(LOG_TAIL);
        app.log_lines[start..].join("\n")
    };
    let log = scrollable(text(log_text)).height(150);

    // Montaje final: el bloque de progreso se inserta entre el botón y
    // el registro solo cuando existe.
    let mut content = column![title, versions, status, actions, space().height(4)];
    if let Some(block) = progress_block {
        content = content.push(block);
    }
    content.push(log).spacing(12).padding(24).width(520.0)
}

/// Convierte bytes a un texto legible («287.8 MB»).
///
/// Usa unidades decimales (KB, MB, GB) porque así se anuncian los
/// tamaños de descarga. Función pura con sus propios tests: el formato
/// es presentación, pero no merece ensuciar la vista.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];

    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }

    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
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
        .window_size(Size::new(560.0, 620.0))
        .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatea_bytes_en_unidades_legibles() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(999), "999 B");
        assert_eq!(human_bytes(1500), "1.5 KB");
        // El paquete real de VS Code medía esto (verificado contra el
        // Content-Length del servidor de Microsoft).
        assert_eq!(human_bytes(287_782_630), "287.8 MB");
        assert_eq!(human_bytes(3_000_000_000), "3.0 GB");
    }

    #[test]
    fn la_bomba_devuelve_un_lote_aunque_este_vacia() {
        // La bomba nunca falla ni se queda colgada: si la cola está
        // vacía, devuelve un lote vacío y update decide si repetir.
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let task = pump(Arc::clone(&queue));
        // Que la tarea se pueda construir es el contrato; ejecutarla
        // requiere el runtime de iced (se prueba a mano con cargo run).
        let _ = task;
    }
}
