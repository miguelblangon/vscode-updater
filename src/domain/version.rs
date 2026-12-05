//! Versión de VS Code: representación y comparación.
//!
//! Una versión de VS Code son tres números separados por puntos:
//! `major.minor.patch` (ejemplo: `1.135.0`). Este módulo solo sabe
//! parsearlos y ordenarlos; de dónde salen los números es
//! responsabilidad de los adaptadores.

use std::fmt;
use std::str::FromStr;

/// Una versión formada por tres componentes numéricos.
///
/// Derivar `PartialOrd`/`Ord` sobre la estructura compara campo a campo
/// en el orden de declaración: primero `major`, luego `minor`, luego
/// `patch`. Esa es exactamente la regla para comparar versiones, así
/// que no hace falta escribir un `cmp` a mano (menos código, menos
/// errores).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

/// Por qué un texto no llegó a ser versión válida.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionError {
    /// El texto original que falló al parsearse.
    pub input: String,
    /// Explicación legible para personas (y para la ventana).
    pub reason: String,
}

impl fmt::Display for VersionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "'{}' no es una versión válida: {}",
            self.input, self.reason
        )
    }
}

impl std::error::Error for VersionError {}

impl FromStr for Version {
    type Err = VersionError;

    /// Parsea un texto como `"1.135.0"`.
    ///
    /// Exige exactamente tres partes numéricas: `"1.135"`, `"1.2.3.4"` y
    /// `"1.135.beta"` se rechazan. La rigidez es una virtud: una versión
    /// que no se entiende mejor es reportarla como error que compararla
    /// mal en silencio.
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let mut parts = text.split('.');

        // Lee el siguiente componente y lo convierte a número, con un
        // mensaje de error que dice qué falló y en qué parte.
        let next_number = |part: Option<&str>, component: &str| -> Result<u32, VersionError> {
            let part =
                part.ok_or_else(|| invalid(text, format!("le falta la componente {}", component)))?;
            part.parse::<u32>().map_err(|_| {
                invalid(
                    text,
                    format!("'{}' no es un número (componente {})", part, component),
                )
            })
        };

        let version = Version {
            major: next_number(parts.next(), "major")?,
            minor: next_number(parts.next(), "minor")?,
            patch: next_number(parts.next(), "patch")?,
        };

        // Si quedó una cuarta parte ("1.2.3.4"), el texto no es una versión.
        if parts.next().is_some() {
            return Err(invalid(text, "tiene más de tres componentes".to_owned()));
        }

        Ok(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// Atajo para construir un error con el texto original incluido.
fn invalid(input: &str, reason: String) -> VersionError {
    VersionError {
        input: input.to_owned(),
        reason,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Versión válida de conveniencia: si una versión de prueba no
    /// parsea, el test falla ruidosamente en vez de esconder el fallo.
    fn version(text: &str) -> Version {
        text.parse()
            .expect("la versión de prueba debería ser válida")
    }

    #[test]
    fn parsea_las_tres_componentes() {
        assert_eq!(
            version("1.135.0"),
            Version {
                major: 1,
                minor: 135,
                patch: 0
            }
        );
    }

    #[test]
    fn compara_por_major_primero() {
        assert!(version("2.0.0") > version("1.999.999"));
    }

    #[test]
    fn compara_por_minor_cuando_major_empata() {
        assert!(version("1.149.0") > version("1.135.0"));
    }

    #[test]
    fn compara_por_patch_cuando_lo_demás_empata() {
        assert!(version("1.135.1") > version("1.135.0"));
    }

    #[test]
    fn versiones_iguales_son_iguales() {
        assert_eq!(version("1.135.0"), version("1.135.0"));
    }

    #[test]
    fn rechaza_dos_componentes() {
        assert!("1.135".parse::<Version>().is_err());
    }

    #[test]
    fn rechaza_cuatro_componentes() {
        assert!("1.2.3.4".parse::<Version>().is_err());
    }

    #[test]
    fn rechaza_letras() {
        assert!("1.135.beta".parse::<Version>().is_err());
        assert!("abc".parse::<Version>().is_err());
    }

    #[test]
    fn rechaza_texto_vacio() {
        assert!("".parse::<Version>().is_err());
    }

    #[test]
    fn se_imprime_lo_que_parseo() {
        // Ida y vuelta: lo que se parsea se debe poder imprimir igual.
        assert_eq!(version("1.135.0").to_string(), "1.135.0");
    }
}
