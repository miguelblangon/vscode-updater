# Estado del proyecto

_Última actualización: 2026-12-05_

## Hecho (todo verificado el 2026-12-05)

| Qué | Ancla | Verificación |
|---|---|---|
| Dominio: `Version` parsea y compara `major.minor.patch` | `src/domain/version.rs` | 10 tests unitarios |
| Dominio: `decide()` → `UpdateState` (`NotInstalled` / `UpToDate` / `UpdateAvailable`); nunca ofrece bajar | `src/domain/update.rs` | 4 tests unitarios |
| Puertos: `LatestVersionSource`, `InstalledVersionSource`, `Updater`, `ProgressReporter` | `src/ports/mod.rs` | compilan; 3 implementaciones reales |
| Adaptador GitHub (`releases/latest` de microsoft/vscode) | `src/adapters/github.rs` | 3 tests de parseo; endpoint consultado a mano (devolvió 1.149.0) |
| Adaptador instalación local: versión leída de `resources/app/package.json` de `~/.local/apps/vscode` | `src/adapters/local.rs` | 4 tests unitarios; clave `"version"` verificada contra la instalación real (1.135.0) |
| Instalador tarball: descarga con bytes reales, intercambio atómico por doble `rename` (con reposición si falla), `bin/code` como chequeo de salud y `.desktop` | `src/adapters/tarball.rs` | 4 tests unitarios; URL y `Content-Length` verificados con `curl -I` (403 288 354 B para la 1.149.0) |
| GUI iced 0.14 (Elm: estado/mensaje/update/view) con registro en vivo, estado «no instalado» y botón **Instalar** | `src/gui/app.rs` | prueba de humo: 8 s vivo sin stderr (exit 124 del timeout) |
| Bomba de eventos: cola compartida + tareas encadenadas (progreso → ventana); el % de la descarga sale de los bytes reales, no de la fracción de barra | `src/gui/app.rs` (`QueueReporter`, `pump`) | 2 tests; clippy sin avisos; prueba de humo |
| Suite completa | `cargo test` | **27/27 ok**; `cargo clippy --all-targets` sin un solo aviso |

## Pendiente / deuda conocida

- 📋 La instalación/actualización **real** end-to-end (~400 MB de
  descarga + escritura en `~/.local/apps`) no se ha ejercitado durante
  el desarrollo a propósito (regla de `AGENTS.md`: es la máquina del
  usuario). La lógica está fijada por tests y la URL verificada con
  `curl -I`; el flujo completo lo prueba el usuario con el botón.
- 📋 La instalación actual de VS Code de esta máquina es la del AUR
  (1.135.0 vía pacman); la app solo mira `~/.local/apps/vscode`, así
  que la primera pulsación de **Instalar** creará la instalación por
  tarball junto a ella. Conviven sin pisarse; si el usuario quiere
  quitar la del sistema, es su decisión (`paru -R
  visual-studio-code-bin`, fuera del alcance de la app).
- 📋 Sin CI: propuesta futura, GitHub Actions con `cargo test` en push.
- 📋 Sin LICENSE (decidir: MIT es lo habitual para esto).
- 📋 Sin PKGBUILD propio: la app se compila/instala a mano con cargo.
- 📋 GUI sin pulir: ancho fijo 520 px, sin redimensionado fino ni
  icono de ventana.

## Decisiones vigentes (por qué es como es)

- **Método de instalación: tarball oficial de Microsoft.** Equivalente
  en Rust del script `install_vscode.sh` de origen:
  `https://update.code.visualstudio.com/<versión>/linux-x64/stable`
  (redirige a un CDN con `Content-Length` real), `tar` del sistema
  hacia una carpeta de ensayo y cambio de versión por dos `rename`.
  Sin root, sin contraseña y sin sistema de paquetes de por medio.
- **Fuera pacman/AUR/paru (y el limpiador).** El adaptador pacman, el
  adaptador paru y el botón «Limpiar caché» (la única pieza que
  elevaba con pkexec) se han eliminado: la app es 100% tarball y no
  tiene ninguna llamada elevada. El mantenimiento del sistema queda
  fuera de su alcance a propósito.
- **iced 0.14** (Elm) en vez de egui/tauri: encaja con la hexagonal y
  es formativo para aprender Rust. Su API 0.14 (`iced::application`)
  difiere de la 0.13 documentada por la IA: se lee el código fuente del
  crate como fuente de verdad.
- **reqwest blocking + `Task::perform`** en vez de async/await: menos
  magia que aprender; el pool de hilos de iced (`futures::executor::
  ThreadPool`, un worker por CPU) evita congelar la ventana.
- **rustls** en vez de openssl del sistema: CachyOS trae OpenSSL 4.x
  recién salido y `openssl-sys` podría no soportarlo aún.
- **«Versión nueva» = GitHub `releases/latest`**: es la fuente pública
  y honesta de la última versión; la versión se inserta tal cual en la
  URL versionada de descarga de Microsoft.
- **«No instalado» es estado de negocio, no error**:
  `decide(Option<Version>, Version)` devuelve `UpdateState::
  NotInstalled` y la ventana ofrece **Instalar** en vez de fallar.
- **Progreso en vivo sin suscripciones temporales**: iced 0.14 no trae
  `time::every` en su ejecutor por defecto (el módulo está vacío), así
  que el progreso viaja por una cola compartida (`QueueReporter`) que
  una «bomba» (`Task::perform` encadenada cada 150 ms) vacía y convierte
  en mensajes. La descarga se mide con bytes reales: lo caído ÷
  `Content-Length` del CDN; el % del detalle sale de los bytes, no de
  la fracción de la barra (que reparte descarga + descompresión +
  acceso directo).
- **Intercambio atómico con reposición**: la versión vieja se aparta a
  `vscode.old` y la nueva entra por `rename`; si algo falla después, la
  vieja se repone. El hueco en el que VS Code «no existe» son
  milisegundos.
- **Límites de la GUI**: sin Insiders, sin rollback, sin extensiones.
  Primera rebanada vertical a propósito.

## Cómo verificar

```bash
cargo test   # 27 tests, sin red ni root
cargo run    # abre la ventana (requiere sesión gráfica)
```