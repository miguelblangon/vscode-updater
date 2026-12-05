//! Adaptador: última versión desde GitHub Releases.
//!
//! VS Code publica sus releases en GitHub (`microsoft/vscode`) y de ahí
//! descarga el paquete AUR al reconstruirse. Preguntarle a GitHub
//! «¿cuál es la última?» es la respuesta más honesta a «¿qué me va a
//! instalar paru?».
//!
//! La API no requiere autenticación para consultas occasionales
//! (límite ~60 peticiones/hora por IP, de sobra para esta app).

use crate::domain::version::Version;
use crate::ports::{LatestVersionSource, SourceError};

/// Endpoint público de la release más reciente de VS Code.
const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/microsoft/vscode/releases/latest";

/// Fuente de la última versión, respaldada por la API de GitHub.
pub struct GitHubLatest {
    /// Cliente HTTP reutilizable (se construye una vez al arrancar).
    client: reqwest::blocking::Client,
}

impl GitHubLatest {
    /// Crea la fuente con su cliente HTTP.
    ///
    /// GitHub exige un `User-Agent` identificable; sin él responde 403.
    pub fn new() -> Result<Self, SourceError> {
        let client = reqwest::blocking::Client::builder()
            .user_agent("vscode-updater")
            .build()
            .map_err(|e| {
                SourceError::Network(format!("no se pudo crear el cliente HTTP: {}", e))
            })?;
        Ok(Self { client })
    }
}

impl LatestVersionSource for GitHubLatest {
    fn latest(&self) -> Result<Version, SourceError> {
        let response = self
            .client
            .get(LATEST_RELEASE_URL)
            .send()
            .map_err(|e| SourceError::Network(e.to_string()))?;

        if !response.status().is_success() {
            return Err(SourceError::Unexpected(format!(
                "GitHub respondió con estado {}",
                response.status()
            )));
        }

        // Solo nos interesa `tag_name`; el resto del JSON se ignora.
        let json: serde_json::Value = response
            .json()
            .map_err(|e| SourceError::Unexpected(format!("no pude leer la respuesta: {}", e)))?;

        let tag = json
            .get("tag_name")
            .and_then(|tag| tag.as_str())
            .ok_or_else(|| SourceError::Unexpected("la respuesta no trae 'tag_name'".to_owned()))?;

        parse_release_tag(tag)
    }
}

/// Extrae la versión de una etiqueta de release.
///
/// Las etiquetas de VS Code vienen sin prefijo (`1.149.0`), pero se
/// tolera un `v` inicial (`v1.149.0`) porque muchísimos proyectos lo
/// usan. Es una función pura a propósito: se prueba sin red.
pub fn parse_release_tag(tag: &str) -> Result<Version, SourceError> {
    let trimmed = tag.strip_prefix('v').unwrap_or(tag);
    trimmed.parse::<Version>().map_err(|e| {
        SourceError::Unexpected(format!("la etiqueta '{}' no es una versión: {}", tag, e))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parsea_una_etiqueta_tipica() {
        let version = parse_release_tag("1.149.0").unwrap();
        assert_eq!(version.to_string(), "1.149.0");
    }

    #[test]
    fn tolera_el_prefijo_v() {
        let version = parse_release_tag("v1.149.0").unwrap();
        assert_eq!(version.to_string(), "1.149.0");
    }

    #[test]
    fn rechaza_texto_que_no_es_version() {
        assert!(parse_release_tag("latest").is_err());
        assert!(parse_release_tag("").is_err());
    }
}
