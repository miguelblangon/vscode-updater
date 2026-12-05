//! Adaptador: versión instalada leída de la instalación local.
//!
//! VS Code vive en `~/.local/apps/vscode` (el tarball oficial de
//! Microsoft, no un paquete del sistema), así que la versión se lee de
//! su manifest: `resources/app/package.json`, el mismo fichero que viaja
//! dentro del tarball y que la app escribe al instalar.
//!
//! La pregunta de este adaptador es «¿qué dice el manifest de MI
//! instalación?». El puerto ([`InstalledVersionSource`]) no cambia aunque
//! cambie el adaptador: eso es la recompensa de la arquitectura
//! hexagonal — solo se sustituye una pieza y el resto ni se enteran.

use std::fs;
use std::path::PathBuf;

use crate::domain::version::Version;
use crate::ports::{InstalledError, InstalledVersionSource};

/// Carpeta de instalación de VS Code, relativa a `$HOME`.
///
/// Es la misma ruta que usaba el script `install_vscode.sh` de origen.
/// `tarball.rs` (el instalador) escribe ahí; este adaptador lee de ahí.
pub const INSTALL_SUBDIR: &str = ".local/apps/vscode";

/// Carpeta de accesos directos del usuario, relativa a `$HOME`.
const APPS_SUBDIR: &str = ".local/share/applications";

/// Carpeta base del entorno del usuario.
///
/// `$HOME` es la única pieza de estado que necesitan todos los caminos;
/// si falta (entorno raro, servicio sin usuario), el error viaja
/// traducción mediante.
fn home_dir() -> Result<PathBuf, InstalledError> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| InstalledError::Query("HOME no está definido en el entorno".to_owned()))
}

/// Carpeta absoluta de la instalación de VS Code (`~/.local/apps/vscode`).
pub fn install_dir() -> Result<PathBuf, InstalledError> {
    Ok(home_dir()?.join(INSTALL_SUBDIR))
}

/// Carpeta de accesos directos del usuario (`~/.local/share/applications`).
pub fn applications_dir() -> Result<PathBuf, InstalledError> {
    Ok(home_dir()?.join(APPS_SUBDIR))
}

/// Fuente de la versión instalada: lee el manifest de la instalación
/// local. No ejecuta nada ni necesita root: es leer un fichero.
pub struct LocalInstalled;

impl InstalledVersionSource for LocalInstalled {
    fn installed(&self) -> Result<Version, InstalledError> {
        let manifest = install_dir()?.join("resources/app/package.json");

        let contents = fs::read_to_string(&manifest).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                // No hay manifest: no hay instalación. Es un estado,
                // no un fallo (el dominio lo llama `NotInstalled`).
                InstalledError::NotInstalled
            } else {
                InstalledError::Query(format!("no pude leer {}: {}", manifest.display(), e))
            }
        })?;

        parse_package_version(&contents)
    }
}

/// Función pura: saca la versión del contenido de `package.json`.
///
/// Se parsea con `serde_json` (la clave `"version"` de verdad, no un
/// «busca texto y reza»): el fichero es JSON válido y la clave existe
/// en la primera plana del manifest de VS Code (verificado contra la
/// instalación real: `{"name": "Code", "version": "1.149.0", …}`).
pub fn parse_package_version(json: &str) -> Result<Version, InstalledError> {
    let manifest: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| InstalledError::Query(format!("package.json no es JSON válido: {e}")))?;

    let version = manifest
        .get("version")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            InstalledError::Query("package.json no trae la clave «version»".to_owned())
        })?;

    version
        .parse::<Version>()
        .map_err(|e| InstalledError::Query(format!("la versión '{version}' no la entendí: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lee_la_version_del_manifest_real() {
        // Fragmento real de resources/app/package.json (1.149.0),
        // verificado contra la instalación de esta máquina.
        let json = r#"{
  "name": "Code",
  "version": "1.149.0",
  "packageManager": "pnpm@12.16.0",
  "distro": "d055ea79d269c71f65f97affbdc59c6496491347",
  "author": { "name": "Microsoft Corporation" },
  "license": "MIT"
}"#;
        let version = parse_package_version(json).unwrap();
        assert_eq!(version.to_string(), "1.149.0");
    }

    #[test]
    fn la_version_no_depende_del_orden_de_las_claves() {
        // JSON no garantiza orden: la clave puede venir después.
        let json = r#"{"license": "MIT", "version": "1.149.0"}"#;
        assert_eq!(parse_package_version(json).unwrap().to_string(), "1.149.0");
    }

    #[test]
    fn sin_clave_version_es_un_fallo_de_consulta() {
        let json = r#"{"name": "Code"}"#;
        let error = parse_package_version(json).unwrap_err();
        assert!(matches!(error, InstalledError::Query(_)));
    }

    #[test]
    fn json_roto_o_version_rara_tambien_falla() {
        assert!(parse_package_version("no soy json").is_err());
        assert!(parse_package_version(r#"{"version": "abc"}"#).is_err());
    }
}
