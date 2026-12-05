//! Adaptador: limpieza del sistema (caché de pacman + huérfanos).
//!
//! ## Qué limpia y por qué
//!
//! 1. **Caché de pacman** (`/var/cache/pacman/pkg`): cada paquete
//!    instalado deja ahí su `.pkg.tar.zst`, y cada actualización deja
//!    además las versiones anteriores. `paccache -r` borra todo salvo
//!    las **3 versiones más recientes** de cada paquete (su valor por
//!    defecto, verificado en `paccache --help`): las recientes siguen
//!    disponibles para un eventual «volver atrás».
//! 2. **Paquetes huérfanos**: dependencias que se instalaron para otro
//!    paquete y ya no las necesita ninguno (`pacman -Qdtq` las lista).
//!    Se eliminan con `pacman -Rns` (también borra sus ficheros de
//!    configuración).
//!
//! ## Elevación: pkexec directo, sin wrapper
//!
//! Ambas operaciones escriben fuera del home del usuario, así que
//! necesitan root. Aquí NO hace falta el wrapper pkexec que usa
//! `aur.rs`: ese wrapper existe porque paru llama a `sudo` por dentro y
//! había que sustituirlo. Como estos comandos los lanzamos nosotros
//! mismos, les anteponemos `pkexec` directamente y polkit muestra la
//! ventana de contraseña (si se cancela, el comando falla y aquí se
//! traduce a [`CleanError`]).

use std::process::Command;

use crate::ports::{CleanError, Cleaner};

/// Limpiador de caché y huérfanos basado en paccache + pacman.
pub struct SystemCleaner;

impl Cleaner for SystemCleaner {
    fn clean(&self) -> Result<String, CleanError> {
        let mut log = String::new();

        // 1. Caché de pacman: paccache -r conserva las 3 últimas
        //    versiones de cada paquete y borra el resto.
        log.push_str("— Caché de pacman (paccache -r) —\n");
        log.push_str(&run("pkexec", &["paccache", "-r"], "pkexec")?);

        // 2. Huérfanos: se listan como usuario (consultar la base de
        //    datos no necesita root) y se eliminan elevando.
        log.push_str("\n— Paquetes huérfanos —\n");
        let listing = run("pacman", &["-Qdtq"], "pacman")?;
        let orphans = parse_orphans(&listing);

        if orphans.is_empty() {
            log.push_str("No hay paquetes huérfanos.\n");
        } else {
            log.push_str(&format!("Encontrados: {}\n", orphans.join(", ")));
            log.push_str(&remove_orphans(&orphans)?);
        }

        Ok(log)
    }
}

/// Convierte la salida de `pacman -Qdtq` en una lista de nombres.
///
/// Función pura con sus tests: una línea por paquete, sin espacios
/// sobrantes y sin filas vacías (una salida vacía = cero huérfanos).
pub fn parse_orphans(listing: &str) -> Vec<String> {
    listing
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

/// Elimina los huérfanos dados, elevando con pkexec.
///
/// `pacman -Rns`: quita cada paquete, sus dependencias que ya no
/// necesite nadie y sus ficheros de configuración.
fn remove_orphans(orphans: &[String]) -> Result<String, CleanError> {
    let mut command = Command::new("pkexec");
    command.arg("pacman").args(["-Rns"]).args(orphans);

    finish(command, "pkexec")
}

/// Lanza `program args…` y devuelve su salida combinada.
fn run(program: &str, args: &[&str], tool: &str) -> Result<String, CleanError> {
    let mut command = Command::new(program);
    command.args(args);

    finish(command, tool)
}

/// Ejecuta un comando ya montado y convierte su resultado en
/// [`String`] legible o en [`CleanError`] con contexto.
fn finish(mut command: Command, tool: &str) -> Result<String, CleanError> {
    let output = command.output().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            CleanError::ToolMissing(format!("falta {tool} en el PATH"))
        } else {
            CleanError::Failed(format!("no pude ejecutar {tool}: {e}"))
        }
    })?;

    // stdout + stderr juntos: paccache y pacman mezclan mensajes en los
    // dos flujos y para la persona interesa verlos en orden cronológico
    // aproximado, no separados.
    let mut text = String::new();
    text.push_str(&String::from_utf8_lossy(&output.stdout));
    text.push_str(&String::from_utf8_lossy(&output.stderr));

    if !output.status.success() {
        return Err(CleanError::Failed(format!(
            "{tool} terminó con error ({}):\n{}",
            output.status,
            tail(&text)
        )));
    }

    Ok(text)
}

/// Últimas líneas de un registro, para el detalle de un error.
fn tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(5);
    lines[start..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_la_lista_de_huerfanos() {
        // Salida real de `pacman -Qdtq` en esta máquina.
        let listing = "gnome-desktop\nlua54\nopencv\n";
        assert_eq!(
            parse_orphans(listing),
            vec!["gnome-desktop", "lua54", "opencv"]
        );
    }

    #[test]
    fn sin_huerfanos_la_lista_queda_vacia() {
        assert!(parse_orphans("").is_empty());
        assert!(parse_orphans("\n\n").is_empty());
    }

    #[test]
    fn ignora_espacios_y_filas_vacias() {
        assert_eq!(
            parse_orphans("  lua54  \n\nopencv\n"),
            vec!["lua54", "opencv"]
        );
    }
}
