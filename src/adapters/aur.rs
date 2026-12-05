//! Adaptador: ejecución real de la actualización con paru + pkexec.
//!
//! Cómo funciona (diseño verificado para CachyOS):
//!
//! 1. `paru` reconstruye el paquete AUR como el usuario actual. La
//!    construcción NO necesita root: `makepkg` incluso lo prohíbe.
//! 2. Para el paso de instalación, paru llama a `sudo`. Le pasamos
//!    `--sudo` con un pequeño *wrapper* que redirige a `pkexec`: así la
//!    contraseña se pide en una ventana gráfica (polkit) y `pacman -U`
//!    corre como root sin terminal.
//!
//! ## Progreso en vivo
//!
//! La salida de paru se lee **línea a línea** mientras se produce (no
//! se espera al final), y cada línea se reenvía como [`UpdateEvent`] al
//! [`ProgressReporter`] que la aplicación inyectó. Además, un hilo
//! vigilante (`watch_download`) mira el fichero `.deb` que makepkg
//! descarga en `~/.cache/paru/clone/<paquete>/` y lo compara con el
//! tamaño total anunciado por el servidor: así la barra se rellena con
//! **bytes reales** durante la descarga, no solo por fases.
//!
//! El wrapper pkexec vive en el directorio de datos del usuario
//! (`~/.local/share/vscode-updater/`) y se regenera en cada arranque de
//! la actualización, para que nunca quede uno obsoleto.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::domain::version::Version;
use crate::ports::{ProgressReporter, ProgressUpdate, UpdateError, UpdateEvent, Updater};

/// Paquete AUR que se actualiza.
const PACKAGE: &str = "visual-studio-code-bin";

/// Nombre del script wrapper que sustituye a sudo.
const WRAPPER_NAME: &str = "pkexec-sudo.sh";

/// Contenido del wrapper: todo lo que reciba se lo pasa a pkexec.
const WRAPPER_BODY: &str = concat!(
    "#!/bin/sh\n",
    "# Generado por vscode-updater: sustituye a `sudo` redirigiendo a `pkexec`,\n",
    "# para que la contraseña se pida en ventana gráfica (polkit).\n",
    "exec pkexec \"$@\"\n",
);

/// Cuántas líneas guardamos para el detalle de un error.
const COLLECTED_LINES: usize = 500;

/// Actualizador basado en paru (helper de AUR) + pkexec (elevación).
pub struct ParuUpdater {
    /// Directorio donde se guarda el wrapper pkexec.
    data_dir: PathBuf,
    /// Directorio donde paru clona y construye el paquete (donde
    /// makepkg deja el `.deb` descargado).
    build_dir: PathBuf,
}

impl ParuUpdater {
    /// Crea el actualizador usando los directorios XDG del usuario
    /// (`$XDG_DATA_HOME`/`$XDG_CACHE_HOME`, o su equivalente en home).
    pub fn new() -> Result<Self, UpdateError> {
        Ok(Self {
            data_dir: xdg_dir("XDG_DATA_HOME", ".local/share").join("vscode-updater"),
            build_dir: xdg_dir("XDG_CACHE_HOME", ".cache")
                .join("paru")
                .join("clone")
                .join(PACKAGE),
        })
    }

    /// Escribe el wrapper pkexec y lo deja ejecutable.
    fn write_wrapper(&self) -> Result<PathBuf, UpdateError> {
        fs::create_dir_all(&self.data_dir).map_err(|e| {
            UpdateError::Failed(format!("no pude crear {}: {}", self.data_dir.display(), e))
        })?;

        let path = self.data_dir.join(WRAPPER_NAME);
        fs::write(&path, WRAPPER_BODY)
            .map_err(|e| UpdateError::Failed(format!("no pude escribir el wrapper: {}", e)))?;

        // chmod 755: ejecutable para todos, escritura solo para el dueño.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).map_err(|e| {
                UpdateError::Failed(format!("no pude dar permisos al wrapper: {}", e))
            })?;
        }

        Ok(path)
    }
}

impl Updater for ParuUpdater {
    fn update(&self, target: Version, report: &dyn ProgressReporter) -> Result<(), UpdateError> {
        // Un único punto de salida garantiza el contrato del puerto:
        // `Finished` se emite siempre, también si fallamos antes de
        // ejecutar nada (así la ventana deja de pedir progreso).
        let result = self.run_update(target, report);

        match &result {
            Ok(()) => report.report(UpdateEvent::Finished(Ok(()))),
            Err(error) => report.report(UpdateEvent::Finished(Err(error.clone()))),
        }
        result
    }
}

impl ParuUpdater {
    /// El trabajo de verdad: comprobar herramientas, lanzar paru y
    /// leer su salida en vivo.
    fn run_update(
        &self,
        target: Version,
        report: &dyn ProgressReporter,
    ) -> Result<(), UpdateError> {
        // 1. Sin paru no hay reconstrucción AUR posible: error claro.
        let paru_ok = Command::new("paru")
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false);
        if !paru_ok {
            return Err(UpdateError::ToolMissing(
                "paru no está instalado o no responde (¿está en el PATH?)".to_owned(),
            ));
        }

        // 2. Wrapper que convertirá el `sudo` interno de paru en `pkexec`.
        let wrapper = self.write_wrapper()?;

        // 3. paru construye como usuario e instala a través del wrapper.
        //    --noconfirm: paru no pregunta (la pregunta es la contraseña
        //    gráfica que pide pkexec). --needed: si ya está al día, no
        //    reconstruye nada. --cleanafter: makepkg borra los fuentes
        //    de la construcción tras instalar (limpieza automática).
        let mut child = Command::new("paru")
            .args(["-S", "--noconfirm", "--needed", "--cleanafter", "--sudo"])
            .arg(&wrapper)
            .arg(PACKAGE)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| UpdateError::Failed(format!("no pude ejecutar paru: {}", e)))?;

        let stdout = child
            .stdout
            .take()
            .expect("acabamos de pedir stdout con pipe");
        let stderr = child
            .stderr
            .take()
            .expect("acabamos de pedir stderr con pipe");

        // 4. Tres hilos bajo un `thread::scope`: dos lectores de la
        //    salida y un vigilante de la descarga. El scope garantiza
        //    que todas las referencias viven más que los hilos.
        // Estado compartido entre los hilos, envuelto en `Arc`: los
        // closures `move` se apropian de una CLONE del Arc cada uno,
        // así los lectores y el vigilante apuntan a los mismos datos y
        // ningún valor se mueve dos veces.
        let collected = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let waited = std::thread::scope(|scope| {
            let collected_stdout = Arc::clone(&collected);
            let stdout_reader = scope.spawn(move || pump_stream(stdout, report, &collected_stdout));
            let collected_stderr = Arc::clone(&collected);
            let stderr_reader = scope.spawn(move || pump_stream(stderr, report, &collected_stderr));
            let stop_watcher = Arc::clone(&stop);
            let watcher =
                scope.spawn(move || watch_download(target, &self.build_dir, &stop_watcher, report));

            let waited = child.wait();

            // Desde aquí la herramienta terminó: los lectores acabarán
            // solos (los pipes se cierran) y el vigilante ve la bandera.
            stop.store(true, Ordering::Relaxed);

            let _ = stdout_reader.join();
            let _ = stderr_reader.join();
            let _ = watcher.join();

            waited
        });

        // 5. Veredicto final, con las últimas líneas del registro como
        //    detalle cuando algo falló.
        match waited {
            Ok(status) if status.success() => Ok(()),
            Ok(_) => Err(UpdateError::Failed(error_detail(&collected))),
            Err(e) => Err(UpdateError::Failed(format!(
                "no pude esperar a paru: {}",
                e
            ))),
        }
    }
}

/// Lee un flujo de salida línea a línea y lo reenvía como eventos.
///
/// Se ejecuta en su propio hilo (uno por cada pipe, stdout y stderr).
/// Además de reenviar cada línea, detecta las marcas de fase de
/// makepkg/pacman y mueve la barra de progreso.
fn pump_stream(stream: impl Read, report: &dyn ProgressReporter, collected: &Mutex<Vec<String>>) {
    for line in BufReader::new(stream).lines() {
        // Si una línea no es UTF-8 la saltamos: mejor perder una línea
        // que morir por ella.
        let Ok(line) = line else { continue };

        // Guardamos copia para el detalle de un error futuro.
        let mut guard = collected
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.push(line.clone());
        if guard.len() > COLLECTED_LINES {
            let excess = guard.len() - COLLECTED_LINES;
            guard.drain(..excess);
        }
        drop(guard);

        report.report(UpdateEvent::Line(line.clone()));

        if let Some((phase, fraction)) = detect_phase(&line) {
            report.report(UpdateEvent::Progress(ProgressUpdate {
                phase: phase.to_owned(),
                fraction,
                downloaded: None,
                total: None,
            }));
        }
    }
}

/// Mapa de marcas de makepkg/pacman → (fase legible, posición de barra).
///
/// Son las marcas que la herramienta imprime en su curso normal. Una
/// línea que no casa con ninguna devuelve `None`: mejor que la barra se
/// quede quieta a que salte sin sentido.
pub fn detect_phase(line: &str) -> Option<(&'static str, f32)> {
    let line = line.trim();

    if line.starts_with("==> Making package") || line.starts_with("==> Checking") {
        Some(("Preparando la compilación…", 0.05))
    } else if line.starts_with("==> Retrieving sources") {
        Some(("Descargando el paquete…", 0.15))
    } else if line.starts_with("==> Validating source") {
        Some(("Verificando la descarga…", 0.45))
    } else if line.starts_with("==> Extracting sources")
        || line.starts_with("==> Starting prepare")
        || line.starts_with("==> Starting build")
        || line.starts_with("==> Starting package")
    {
        Some(("Compilando y empaquetando…", 0.60))
    } else if line.starts_with("==> Finishing") {
        Some(("Casi listo…", 0.72))
    } else if line.contains("installing") {
        // pacman al instalar el paquete construido:
        // "(1/1) installing visual-studio-code-bin…"
        Some(("Instalando el paquete…", 0.85))
    } else {
        None
    }
}

/// Vigila la descarga del `.deb` y reporta bytes reales.
///
/// makepkg descarga `code_<versión>_<arquitectura>.deb` (nombre exacto
/// que fijó el PKGBUILD del AUR) en el directorio de construcción. Este
/// hilo comprueba cada medio segundo si el fichero existe y cuánto ha
/// crecido, y lo compara con el tamaño total que anuncia el servidor de
/// Microsoft (`Content-Length` de una cabecera HEAD). Si algo falla
/// (arquitectura desconocida, sin red para el HEAD), la barra sigue
/// funcionando por fases: esto es un extra, nunca una necesidad.
fn watch_download(
    target: Version,
    build_dir: &Path,
    stop: &AtomicBool,
    report: &dyn ProgressReporter,
) {
    let Some((url_flavor, deb_arch)) = deb_flavor(std::env::consts::ARCH) else {
        return; // Arquitectura sin paquete conocido: solo progreso por fases.
    };

    let expected_name = format!("code_{target}_{deb_arch}.deb");
    let url = download_url(target, url_flavor);

    // Cliente con límite de tiempo: un HEAD colgado no puede retener la
    // actualización.
    let client = reqwest::blocking::Client::builder()
        .user_agent("vscode-updater")
        .timeout(Duration::from_secs(10))
        .build()
        .ok();

    let mut total: Option<u64> = None;

    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(500));
        if stop.load(Ordering::Relaxed) {
            return;
        }

        // Busca el fichero exacto de ESTA versión: los `.deb` de
        // construcciones anteriores no engañan al vigilante.
        let Some(path) = find_download(build_dir, &expected_name) else {
            continue;
        };
        let Ok(downloaded) = fs::metadata(&path).map(|m| m.len()) else {
            continue;
        };

        // El tamaño total se pide una sola vez (la primera vez que
        // aparece el fichero) y se reutiliza.
        if total.is_none() {
            total = client
                .as_ref()
                .and_then(|client| fetch_total_size(client, &url));
        }

        let (fraction, phase) = match total {
            Some(total) if total > 0 => {
                let part = (downloaded as f32 / total as f32).min(1.0);
                // La descarga ocupa el tramo 0.15 → 0.45 de la barra.
                (0.15 + 0.30 * part, "Descargando el paquete…")
            }
            _ => (0.30, "Descargando el paquete…"),
        };

        report.report(UpdateEvent::Progress(ProgressUpdate {
            phase: phase.to_owned(),
            fraction,
            downloaded: Some(downloaded),
            total,
        }));

        // Cuando la descarga está completa, las marcas de makepkg
        // ("Validating…") toman el relevo; dejamos de reportar bytes.
        if total.is_some_and(|total| downloaded >= total) {
            return;
        }
    }
}

/// Arquitectura de Rust → (sabor de la URL, sufijo del `.deb`).
///
/// El PKGBUILD del AUR publica tres sabores; cualquier otra arquitectura
/// devuelve `None` y la descarga se vigila sin bytes (solo fases).
pub fn deb_flavor(arch: &str) -> Option<(&'static str, &'static str)> {
    match arch {
        "x86_64" => Some(("x64", "amd64")),
        "aarch64" => Some(("arm64", "arm64")),
        "arm" => Some(("armhf", "armhf")),
        _ => None,
    }
}

/// URL de descarga del paquete para una versión y un sabor dados.
fn download_url(target: Version, url_flavor: &str) -> String {
    format!("https://update.code.visualstudio.com/{target}/linux-deb-{url_flavor}/stable")
}

/// Pide al servidor el tamaño total del paquete (cabecera HEAD).
fn fetch_total_size(client: &reqwest::blocking::Client, url: &str) -> Option<u64> {
    let response = client.head(url).send().ok()?;
    if !response.status().is_success() {
        return None;
    }
    response
        .headers()
        .get("content-length")?
        .to_str()
        .ok()?
        .parse()
        .ok()
}

/// Busca recursivamente un fichero con `name` exacto bajo `dir`.
///
/// Recorrido con pila (sin recursión real) porque el directorio de
/// construcción de paru es pequeño y queremos tolerar subdirectorios
/// ilegibles sin abortar todo el recorrido.
pub fn find_download(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];

    while let Some(current) = stack.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue; // Subdirectorio ilegible: se salta y sigue.
        };

        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };

            if file_type.is_dir() {
                stack.push(path);
            } else if file_type.is_file() && path.file_name().is_some_and(|n| n == name) {
                return Some(path);
            }
        }
    }

    None
}

/// Últimas líneas del registro, como detalle de un error.
fn error_detail(collected: &Mutex<Vec<String>>) -> String {
    let guard = collected
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let start = guard.len().saturating_sub(20);
    guard[start..].join("\n")
}

/// Directorio XDG con alternativa en el home (`~/.local/share`…).
fn xdg_dir(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var_os("HOME")
            .expect("HOME debería estar definido en una sesión de escritorio");
        Path::new(&home).join(fallback)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecta_la_fase_de_preparacion() {
        let (phase, fraction) =
            detect_phase("==> Making package: visual-studio-code-bin 1.149.0-1").unwrap();
        assert_eq!(phase, "Preparando la compilación…");
        assert_eq!(fraction, 0.05);
    }

    #[test]
    fn detecta_la_descarga_y_su_fin() {
        let (phase, _) = detect_phase("==> Retrieving sources...").unwrap();
        assert_eq!(phase, "Descargando el paquete…");

        let (phase, fraction) =
            detect_phase("==> Validating source files with sha256sums...").unwrap();
        assert_eq!(phase, "Verificando la descarga…");
        assert_eq!(fraction, 0.45);
    }

    #[test]
    fn detecta_compilacion_y_las_últimas_fases() {
        for line in [
            "==> Starting build()...",
            "==> Starting package()...",
            "==> Extracting sources...",
        ] {
            let (phase, fraction) = detect_phase(line).unwrap();
            assert_eq!(phase, "Compilando y empaquetando…", "línea: {line}");
            assert_eq!(fraction, 0.60);
        }

        let (phase, _) = detect_phase("==> Finishing...").unwrap();
        assert_eq!(phase, "Casi listo…");
    }

    #[test]
    fn detecta_la_instalacion_de_pacman() {
        let (phase, fraction) = detect_phase("(1/1) installing visual-studio-code-bin").unwrap();
        assert_eq!(phase, "Instalando el paquete…");
        assert_eq!(fraction, 0.85);
    }

    #[test]
    fn una_linea_sin_marca_no_mueve_la_barra() {
        assert!(detect_phase("  -> Found visual-studio-code-bin.sh").is_none());
        assert!(detect_phase("hola mundo").is_none());
        assert!(detect_phase("").is_none());
    }

    #[test]
    fn mapea_las_arquitecturas_conocidas() {
        assert_eq!(deb_flavor("x86_64"), Some(("x64", "amd64")));
        assert_eq!(deb_flavor("aarch64"), Some(("arm64", "arm64")));
        assert_eq!(deb_flavor("arm"), Some(("armhf", "armhf")));
        assert_eq!(deb_flavor("riscv64"), None);
    }

    #[test]
    fn construye_la_url_de_descarga() {
        let target: Version = "1.149.0".parse().unwrap();
        assert_eq!(
            download_url(target, "x64"),
            "https://update.code.visualstudio.com/1.149.0/linux-deb-x64/stable"
        );
    }

    #[test]
    fn el_wrapper_es_un_script_sh_ejecutable_con_pkexec() {
        // El contenido es contrato con polkit: si cambia, cambiar la
        // verificación. Aquí fijamos lo esencial.
        assert!(WRAPPER_BODY.starts_with("#!/bin/sh\n"));
        assert!(WRAPPER_BODY.contains("exec pkexec"));
    }

    #[test]
    fn find_download_encontra_el_fichero_exacto() {
        let dir = std::env::temp_dir().join(format!(
            "vscode-updater-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(dir.join("src")).unwrap();

        // Ningún fichero todavía: no lo encuentra.
        assert!(find_download(&dir, "code_1.149.0_amd64.deb").is_none());

        // Lo crea dentro de un subdirectorio: lo encuentra igual.
        let target = dir.join("src").join("code_1.149.0_amd64.deb");
        fs::write(&target, b"contenido de prueba").unwrap();
        assert_eq!(find_download(&dir, "code_1.149.0_amd64.deb"), Some(target));

        // Un nombre distinto no cuenta (los .deb viejos no engañan).
        assert!(find_download(&dir, "code_1.135.0_amd64.deb").is_none());

        fs::remove_dir_all(&dir).unwrap();
    }
}
