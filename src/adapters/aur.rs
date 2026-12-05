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
//! El wrapper vive en el directorio de datos del usuario
//! (`~/.local/share/vscode-updater/`) y se regenera en cada arranque de
//! la actualización, para que nunca quede uno obsoleto.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::ports::{UpdateError, UpdateOutcome, Updater};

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

/// Cuántos caracteres del final del registro mostramos en la ventana.
/// Suficiente para ver el veredicto sin ahogar la interfaz.
const LOG_TAIL_CHARS: usize = 1500;

/// Actualizador basado en paru (helper de AUR) + pkexec (elevación).
pub struct ParuUpdater {
    /// Directorio donde se guarda el wrapper pkexec.
    data_dir: PathBuf,
}

impl ParuUpdater {
    /// Crea el actualizador usando el directorio de datos XDG
    /// (`$XDG_DATA_HOME` o, si falta, `~/.local/share`).
    pub fn new() -> Result<Self, UpdateError> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                let home = std::env::var_os("HOME")
                    .expect("HOME debería estar definido en una sesión de escritorio");
                Path::new(&home).join(".local/share")
            });
        Ok(Self {
            data_dir: base.join("vscode-updater"),
        })
    }

    /// Escribe el wrapper pkexec y lo deja ejecutable.
    fn write_wrapper(&self) -> Result<PathBuf, UpdateError> {
        fs::create_dir_all(&self.data_dir).map_err(|e| {
            UpdateError::Failed(format!(
                "no pude crear {}: {}",
                self.data_dir.display(),
                e
            ))
        })?;

        let path = self.data_dir.join(WRAPPER_NAME);
        fs::write(&path, WRAPPER_BODY)
            .map_err(|e| UpdateError::Failed(format!("no pude escribir el wrapper: {}", e)))?;

        // chmod 755: ejecutable para todos, escritura solo para el dueño.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                .map_err(|e| UpdateError::Failed(format!("no pude dar permisos al wrapper: {}", e)))?;
        }

        Ok(path)
    }
}

impl Updater for ParuUpdater {
    fn update(&self) -> Result<UpdateOutcome, UpdateError> {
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
        //    reconstruye nada.
        let output = Command::new("paru")
            .args(["-S", "--noconfirm", "--needed", "--sudo"])
            .arg(&wrapper)
            .arg(PACKAGE)
            .output()
            .map_err(|e| UpdateError::Failed(format!("no pude ejecutar paru: {}", e)))?;

        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );

        if output.status.success() {
            Ok(UpdateOutcome {
                log_tail: tail(&log, LOG_TAIL_CHARS),
            })
        } else {
            // Caso típico: la persona canceló la contraseña gráfica o
            // pacman/pkexec devolvió error. El registro dice cuál.
            Err(UpdateError::Failed(tail(&log, LOG_TAIL_CHARS)))
        }
    }
}

/// Devuelve los últimos `max` caracteres de un texto (para la ventana).
fn tail(text: &str, max: usize) -> String {
    let total = text.chars().count();
    if total <= max {
        return text.to_owned();
    }
    text.chars().skip(total - max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_conserva_textos_cortos_completos() {
        assert_eq!(tail("hola", 10), "hola");
    }

    #[test]
    fn tail_se_queda_con_el_final() {
        assert_eq!(tail("0123456789", 4), "6789");
    }

    #[test]
    fn el_wrapper_es_un_script_sh_ejecutable_con_pkexec() {
        // El contenido es contrato con polkit: si cambia, cambiar la
        // verificación. Aquí fijamos lo esencial.
        assert!(WRAPPER_BODY.starts_with("#!/bin/sh\n"));
        assert!(WRAPPER_BODY.contains("exec pkexec"));
    }
}