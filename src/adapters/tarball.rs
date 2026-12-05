//! Adaptador: instalador del tarball oficial de Microsoft (sin root).
//!
//! Es el equivalente en Rust del script `install_vscode.sh`, con dos
//! mejoras: progreso en vivo y un cambio de versión que no deja a VS
//! Code «a medias» si algo falla.
//!
//! ## El flujo, paso a paso
//!
//! 1. **Descargar**: `https://update.code.visualstudio.com/<versión>/linux-x64/stable`
//!    redirige (302) a un CDN; el `Content-Length` final (verificado con
//!    `curl -I`: 403 288 354 B para la 1.149.0) da el total exacto de la
//!    barra. Se lee a trozos contando bytes: la descarga es nuestra y el
//!    progreso sale gratis.
//! 2. **Descomprimir** con el `tar` del sistema (siempre presente en
//!    Linux) hacia una carpeta de ensayo: `~/.local/apps/vscode.new`.
//! 3. **Intercambiar**: la versión vieja se aparta a `vscode.old` y la
//!    nueva entra con un `rename`. La ventana en la que VS Code «no
//!    existe» son dos `rename` (milisegundos), no un `rm -rf` seguido de
//!    una extracción de 400 MB. Si el segundo `rename` falla, la versión
//!    vieja se repone: nunca se queda el usuario con nada.
//! 4. **Acceso directo**: `~/.local/share/applications/vscode.desktop`
//!    (mismo contenido que el script) y, si existe,
//!    `update-desktop-database` para refrescar el lanzador.
//! 5. **Borrar el tarball** temporal.
//!
//! Todo ocurre dentro de `$HOME`: sin root, sin sistema de paquetes,
//! sin contraseña.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::domain::version::Version;
use crate::ports::{ProgressReporter, ProgressUpdate, UpdateError, UpdateEvent, Updater};

use super::local::{applications_dir, install_dir};

/// Tamaño del trozo con el que se lee la descarga (64 KiB, el búfer
/// clásico de E/S).
const CHUNK: usize = 64 * 1024;

/// Cada cuántos bytes se emite una foto de progreso. Para ~400 MB son
/// ~100 eventos: suficiente para que la barra se vea viva sin ahogar la
/// cola (la bomba la vacía cada 150 ms).
const REPORT_STEP: u64 = 4 * 1024 * 1024;

/// Fracción de la barra que ocupa la descarga. El resto la reparten
/// descomprimir y el acceso directo, así la barra nunca retrocede.
const DOWNLOAD_SHARE: f32 = 0.85;

/// Instalador basado en el tarball oficial de Microsoft.
pub struct TarballInstaller {
    /// Cliente HTTP bloqueante: se usa desde un worker del pool de la
    /// GUI (nunca desde el hilo de la ventana), así que el bloqueo es
    /// invisible para quien mira la pantalla.
    client: reqwest::blocking::Client,
}

impl TarballInstaller {
    /// Construye el instalador. El cliente HTTP se crea una sola vez
    /// (reutilizar conexiones es más rápido que abrir una por versión).
    pub fn new() -> Result<Self, UpdateError> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(concat!("vscode-updater/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| UpdateError::Failed(format!("no pude crear el cliente HTTP: {e}")))?;

        Ok(Self { client })
    }
}

impl Updater for TarballInstaller {
    fn update(&self, target: Version, report: &dyn ProgressReporter) -> Result<(), UpdateError> {
        // El contrato del puerto: `Finished` se emite SIEMPRE, también
        // si todo falla antes de empezar. Se calcula el resultado, se
        // emite el evento y se devuelve lo mismo.
        let result = self.install(target, report);
        report.report(UpdateEvent::Finished(result.clone()));
        result
    }
}

impl TarballInstaller {
    /// Todo el flujo, con la limpieza del fichero temporal asegurada.
    ///
    /// El tarball tiene un nombre determinista
    /// (`/tmp/vscode-updater-<versión>.tar.gz`), así que si algo falla a
    /// mitad se puede borrar sin necesidad de arrastrar el nombre entre
    /// funciones.
    fn install(&self, target: Version, report: &dyn ProgressReporter) -> Result<(), UpdateError> {
        let tarball_path = std::env::temp_dir().join(format!("vscode-updater-{target}.tar.gz"));

        let result = self.install_steps(target, &tarball_path, report);

        if result.is_err() {
            // No dejar un .tar.gz a medio descargar tirado en /tmp.
            let _ = fs::remove_file(&tarball_path);
        }
        result
    }

    /// Los pasos en sí: descargar, descomprimir, intercambiar, acceso
    /// directo y limpieza final.
    fn install_steps(
        &self,
        target: Version,
        tarball_path: &Path,
        report: &dyn ProgressReporter,
    ) -> Result<(), UpdateError> {
        let install = install_dir().map_err(|e| UpdateError::Failed(e.to_string()))?;
        let staging = sibling_dir(&install, "new");
        let retired = sibling_dir(&install, "old");

        // 1. Descarga con bytes reales.
        report.report(UpdateEvent::Line(format!(
            "— Descargando VS Code {target} —"
        )));
        self.download(target, tarball_path, report)?;

        // 2. Extracción a la carpeta de ensayo.
        report.report(UpdateEvent::Line("— Descomprimiendo —".to_owned()));
        self.report(report, "Descomprimiendo…", 0.90, None, None);
        self.extract(tarball_path, &staging)?;

        // 3. Intercambio atómico (vieja apartada, nueva en su sitio).
        self.swap(&install, &staging, &retired, report)?;

        // 4. Acceso directo (si falla, es un aviso: VS Code ya está).
        self.report(report, "Creando el acceso directo…", 0.95, None, None);
        self.write_desktop_entry(&install, report);

        // 5. Limpieza del tarball temporal.
        let _ = fs::remove_file(tarball_path);
        report.report(UpdateEvent::Line(format!(
            "— VS Code {target} instalado en {} —",
            install.display()
        )));

        Ok(())
    }

    /// Descarga la versión `target` hasta `destination` informando el
    /// progreso con bytes reales.
    fn download(
        &self,
        target: Version,
        destination: &Path,
        report: &dyn ProgressReporter,
    ) -> Result<(), UpdateError> {
        let url = download_url(target);
        let mut response = self
            .client
            .get(&url)
            .send()
            .map_err(|e| UpdateError::Failed(format!("la descarga no pudo empezar: {e}")))?;

        if !response.status().is_success() {
            return Err(UpdateError::Failed(format!(
                "el servidor respondió {} para {url}",
                response.status()
            )));
        }

        let total = response.content_length();
        let mut file = fs::File::create(destination).map_err(|e| {
            UpdateError::Failed(format!("no pude crear {}: {e}", destination.display()))
        })?;

        let mut buffer = vec![0u8; CHUNK];
        let mut downloaded = 0u64;
        let mut next_report = REPORT_STEP;

        // La respuesta ES un `Read`: se lee a trozos, se escribe en
        // disco y se cuenta. El progreso se informa cada REPORT_STEP
        // bytes (el último, al terminar, va fuera del bucle).
        loop {
            let read = response
                .read(&mut buffer)
                .map_err(|e| UpdateError::Failed(format!("la descarga se interrumpió: {e}")))?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])
                .map_err(|e| UpdateError::Failed(format!("no pude escribir en disco: {e}")))?;
            downloaded += read as u64;

            if downloaded >= next_report {
                self.report(
                    report,
                    "Descargando…",
                    scaled_fraction(downloaded, total),
                    Some(downloaded),
                    total,
                );
                next_report += REPORT_STEP;
            }
        }

        // Foto final de la descarga: barra llena dentro de su tramo.
        self.report(
            report,
            "Descarga completada",
            DOWNLOAD_SHARE,
            Some(downloaded),
            total,
        );

        Ok(())
    }

    /// Descomprime el tarball en `staging` con el `tar` del sistema.
    ///
    /// `--strip-components=1` descarta la carpeta raíz del archivo
    /// (todo el tarball vive dentro de una sola carpeta), igual que
    /// hacía el script de origen.
    fn extract(&self, tarball_path: &Path, staging: &Path) -> Result<(), UpdateError> {
        // Se empieza de cero: un ensayo de una ejecución fallida no
        // debe contaminar esta.
        let _ = fs::remove_dir_all(staging);
        fs::create_dir_all(staging).map_err(|e| {
            UpdateError::Failed(format!("no pude crear {}: {e}", staging.display()))
        })?;

        let output = Command::new("tar")
            .arg("-xzf")
            .arg(tarball_path)
            .arg("-C")
            .arg(staging)
            .arg("--strip-components=1")
            .output()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    UpdateError::ToolMissing("falta tar en el PATH".to_owned())
                } else {
                    UpdateError::Failed(format!("no pude ejecutar tar: {e}"))
                }
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(UpdateError::Failed(format!(
                "tar terminó con error ({}):\n{}",
                output.status,
                tail(&stderr)
            )));
        }

        // Sanidad mínima: si el archivo no trae el ejecutable, algo
        // iba mal y mejor no intercambiar nada.
        if !staging.join("bin/code").exists() {
            return Err(UpdateError::Failed(
                "el archivo descargado no traía la estructura esperada (falta bin/code)".to_owned(),
            ));
        }

        Ok(())
    }

    /// Intercambia la instalación vieja por la nueva, sin dejar huecos.
    ///
    /// Orden: apartar la vieja a `.old`, meter la nueva con `rename`,
    /// borrar la vieja. Si el segundo `rename` falla se repone la vieja:
    /// el usuario nunca se queda sin VS Code por un fallo nuestro.
    fn swap(
        &self,
        install: &Path,
        staging: &Path,
        retired: &Path,
        report: &dyn ProgressReporter,
    ) -> Result<(), UpdateError> {
        report.report(UpdateEvent::Line(
            "— Colocando la nueva versión —".to_owned(),
        ));

        // Un `.old` de una ejecución anterior crashes se limpia ya.
        let _ = fs::remove_dir_all(retired);

        if install.exists() {
            fs::rename(install, retired).map_err(|e| {
                UpdateError::Failed(format!("no pude apartar la versión anterior: {e}"))
            })?;
        }

        if let Err(e) = fs::rename(staging, install) {
            // Reponemos la vieja antes de reportar el fallo.
            if retired.exists() {
                let _ = fs::rename(retired, install);
            }
            return Err(UpdateError::Failed(format!(
                "no pude colocar la nueva versión: {e}"
            )));
        }

        // Borrar la vieja es «mejor esfuerzo»: si falla, la actualización
        // ya salió bien; se avisa en el registro y se deja el directorio.
        // Un `.old` inexistente (instalación primera vez) no es aviso:
        // la cadena `let … && …` (Edition 2024) lo descarta en silencio.
        if let Err(e) = fs::remove_dir_all(retired)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            report.report(UpdateEvent::Line(format!(
                "Aviso: no pude borrar la versión anterior ({}): {e}",
                retired.display()
            )));
        }

        Ok(())
    }

    /// Escribe el acceso directo `.desktop` y refresca la caché del
    /// lanzador. Nunca falla: si el acceso directo no se puede escribir,
    /// VS Code queda instalado y se avisa (aviso en el registro).
    fn write_desktop_entry(&self, install: &Path, report: &dyn ProgressReporter) {
        let result = (|| -> Result<(), String> {
            let dir = applications_dir().map_err(|e| e.to_string())?;
            fs::create_dir_all(&dir)
                .map_err(|e| format!("no pude crear {}: {e}", dir.display()))?;
            fs::write(dir.join("vscode.desktop"), desktop_entry(install))
                .map_err(|e| format!("no pude escribir el .desktop: {e}"))?;
            Ok(())
        })();

        match result {
            Ok(()) => {
                // Refresco del lanzador, solo si la herramienta existe:
                // es comodidad, no necesidad (el .desktop funciona igual).
                if let Ok(dir) = applications_dir() {
                    let _ = Command::new("update-desktop-database").arg(dir).output();
                }
            }
            Err(detail) => {
                report.report(UpdateEvent::Line(format!(
                    "Aviso: {detail} (VS Code quedó instalado igual)"
                )));
            }
        }
    }

    /// Atajo para emitir una foto de progreso.
    fn report(
        &self,
        report: &dyn ProgressReporter,
        phase: &str,
        fraction: f32,
        downloaded: Option<u64>,
        total: Option<u64>,
    ) {
        report.report(UpdateEvent::Progress(ProgressUpdate {
            phase: phase.to_owned(),
            fraction,
            downloaded,
            total,
        }));
    }
}

// ---------------------------------------------------------------------------
// Funciones puras (con tests): todo lo que no toca disco ni red
// ---------------------------------------------------------------------------

/// URL de descarga de una versión concreta (función pura).
///
/// El servidor redirige al CDN; `reqwest` sigue la redirección y el
/// `Content-Length` final da el total de la barra (verificado con
/// `curl -I` contra la 1.149.0: 403 288 354 B).
pub fn download_url(version: Version) -> String {
    format!("https://update.code.visualstudio.com/{version}/linux-x64/stable")
}

/// Contenido del archivo `.desktop` (función pura). Mismas claves que
/// el script de origen: el lanzador encuentra la app por
/// `StartupWMClass`.
pub fn desktop_entry(install: &Path) -> String {
    // `Path` no implementa `Display`: se formatea a través de
    // `.display()` (texto legible, sin escapar raros).
    let install = install.display();
    format!(
        r#"[Desktop Entry]
Name=Visual Studio Code
Comment=Code Editing Redefined
Exec={install}/bin/code %F
Icon={install}/resources/app/resources/linux/code.png
Type=Application
StartupNotify=true
StartupWMClass=Code
Categories=Development;IDE;
MimeType=text/plain;
"#
    )
}

/// Carpeta hermana con sufijo: `…/vscode` + `new` → `…/vscode.new`.
///
/// Las carpetas de ensayo (`.new`) y de la versión apartada (`.old`)
/// viven al lado de la instalación, en el mismo sistema de ficheros:
/// así los `rename` son operaciones de metadatos, instantáneas.
pub fn sibling_dir(base: &Path, suffix: &str) -> PathBuf {
    let mut name = base.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(suffix);
    base.with_file_name(name)
}

/// Fracción de barra que corresponde a una descarga parcial (función
/// pura): la descarga ocupa hasta [`DOWNLOAD_SHARE`] de la barra,
/// proporcional a los bytes reales.
pub fn scaled_fraction(downloaded: u64, total: Option<u64>) -> f32 {
    match total {
        // `as` a propósito: la pérdida de precisión es irrelevante
        // para una barra de progreso (y `f64` no tiene `From<u64>`).
        Some(total) if total > 0 => DOWNLOAD_SHARE * ((downloaded as f64) / (total as f64)) as f32,
        // Sin total conocido la barra no puede proporcionarse: se
        // queda a 0 y el detalle de bytes igualmente informa.
        _ => 0.0,
    }
}

/// Últimas líneas de un texto, para el detalle de un error.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(5);
    lines[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn construye_la_url_de_una_version() {
        let url = download_url("1.149.0".parse().unwrap());
        assert_eq!(
            url,
            "https://update.code.visualstudio.com/1.149.0/linux-x64/stable"
        );
    }

    #[test]
    fn el_desktop_apunta_al_ejecutable_y_al_icono_reales() {
        // Rutas verificadas contra la estructura real del tarball
        // oficial de Microsoft.
        let entry = desktop_entry(Path::new("/home/x/.local/apps/vscode"));
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("Exec=/home/x/.local/apps/vscode/bin/code %F\n"));
        assert!(
            entry.contains(
                "Icon=/home/x/.local/apps/vscode/resources/app/resources/linux/code.png\n"
            )
        );
        assert!(entry.contains("StartupWMClass=Code\n"));
    }

    #[test]
    fn las_carpetas_hermanas_se_nombran_bien() {
        let install = Path::new("/home/x/.local/apps/vscode");
        assert_eq!(
            sibling_dir(install, "new"),
            Path::new("/home/x/.local/apps/vscode.new")
        );
        assert_eq!(
            sibling_dir(install, "old"),
            Path::new("/home/x/.local/apps/vscode.old")
        );
    }

    #[test]
    fn la_fraccion_de_barra_es_proporcional_y_segura() {
        // Media descarga de 400 MB ≈ 0.42 de barra.
        let half = scaled_fraction(200, Some(400));
        assert!((half - 0.425).abs() < 0.001);
        // Sin total (o total ridículo) la barra no se dispara.
        assert_eq!(scaled_fraction(100, None), 0.0);
        assert_eq!(scaled_fraction(100, Some(0)), 0.0);
        // Descarga completa: justo el tramo de la descarga.
        assert!((scaled_fraction(400, Some(400)) - DOWNLOAD_SHARE).abs() < 0.001);
    }
}
