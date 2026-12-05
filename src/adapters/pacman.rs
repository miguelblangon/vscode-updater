//! Adaptador: versión instalada leída de pacman.
//!
//! `pacman -Q <paquete>` imprime `<paquete> <version>-<pkgrel>` si el
//! paquete está instalado. De esa línea solo nos interesa la versión, y
//! la versión de un paquete AUR lleva sufijo de revisión (`-1`): lo
//! quitamos antes de parsear, porque VS Code no lo usa.

use std::process::Command;

use crate::domain::version::Version;
use crate::ports::{InstalledError, InstalledVersionSource};

/// Nombre del paquete en AUR para el VS Code oficial de Microsoft.
const PACKAGE: &str = "visual-studio-code-bin";

/// Fuente de la versión instalada, leída del gestor de paquetes.
pub struct PacmanInstalled;

impl InstalledVersionSource for PacmanInstalled {
    fn installed(&self) -> Result<Version, InstalledError> {
        let output = Command::new("pacman")
            .args(["-Q", PACKAGE])
            .output()
            .map_err(|e| InstalledError::Query(format!("no pude ejecutar pacman: {}", e)))?;

        // pacman -Q sale con código 1 cuando el paquete no está
        // instalado; ese es el caso habitual que queremos nombrar.
        if !output.status.success() {
            return Err(InstalledError::NotInstalled);
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        parse_pacman_query(&stdout)
    }
}

/// Función pura: parsea la salida de `pacman -Q`.
///
/// Formato esperado: `visual-studio-code-bin 1.135.0-1` (la primera
/// columna es el nombre del paquete, la segunda `versión-revisión`).
pub fn parse_pacman_query(stdout: &str) -> Result<Version, InstalledError> {
    let line = stdout.trim();
    let mut fields = line.split_whitespace();

    // Saltamos el nombre del paquete (primera columna).
    let _package = fields
        .next()
        .ok_or_else(|| InstalledError::Query(format!("respuesta inesperada: '{}'", line)))?;

    let full_version = fields
        .next()
        .ok_or_else(|| InstalledError::Query(format!("respuesta inesperada: '{}'", line)))?;

    // La versión AUR viene como `upstream-pkgrel` (`1.135.0-1`); nos
    // queda la parte upstream, que es la que compara VS Code.
    let upstream = full_version.split('-').next().unwrap_or(full_version);

    upstream.parse::<Version>().map_err(|e| {
        InstalledError::Query(format!(
            "la versión '{}' no la entendí: {}",
            full_version, e
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_la_salida_tipica_de_pacman() {
        let version = parse_pacman_query("visual-studio-code-bin 1.135.0-1\n").unwrap();
        assert_eq!(version.to_string(), "1.135.0");
    }

    #[test]
    fn funciona_si_la_version_no_lleva_pkgrel() {
        let version = parse_pacman_query("code 1.135.0").unwrap();
        assert_eq!(version.to_string(), "1.135.0");
    }

    #[test]
    fn rechaza_una_linea_incompleta() {
        assert!(parse_pacman_query("visual-studio-code-bin").is_err());
        assert!(parse_pacman_query("").is_err());
    }

    #[test]
    fn rechaza_una_version_que_no_es_version() {
        assert!(parse_pacman_query("pkg abc-def").is_err());
    }
}
