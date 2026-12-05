# Estado del proyecto

_Última actualización: 2026-12-05_

## Hecho (todo verificado el 2026-12-05)

| Qué | Ancla | Verificación |
|---|---|---|
| Dominio: `Version` parsea y compara `major.minor.patch` | `src/domain/version.rs` | 10 tests unitarios |
| Dominio: `decide()` → `UpdateState` (nunca ofrece bajar) | `src/domain/update.rs` | 3 tests unitarios |
| Puertos: `LatestVersionSource`, `InstalledVersionSource`, `Updater`, `ProgressReporter` | `src/ports/mod.rs` | compilan; 3 implementaciones reales |
| Adaptador GitHub (`releases/latest` de microsoft/vscode) | `src/adapters/github.rs` | 3 tests de parseo; endpoint consultado a mano (devolvió 1.149.0) |
| Adaptador pacman (versión instalada, quita `-pkgrel`) | `src/adapters/pacman.rs` | 4 tests unitarios |
| Adaptador paru + wrapper pkexec (`--sudo --cleanafter`) con salida en streaming | `src/adapters/aur.rs` | 9 tests unitarios; `paru --sudo` y `--cleanafter` verificados en `--help` local |
| Barra de progreso en vivo: bytes reales de la descarga + fases de makepkg | `src/adapters/aur.rs` (`watch_download`, `detect_phase`) | URL y `Content-Length` verificados con `curl -I` (287 782 630 B); 9 tests |
| GUI iced 0.14 (Elm: estado/mensaje/update/view) con registro en vivo | `src/gui/app.rs` | prueba de humo: 8 s vivo sin stderr (exit 124 del timeout) |
| Bomba de eventos: cola compartida + tareas encadenadas (progreso → ventana) | `src/gui/app.rs` (`QueueReporter`, `pump`) | clippy sin avisos; prueba de humo |
| Limpieza: puerto `Cleaner` + adaptador `SystemCleaner` (`paccache -r` + huérfanos) + botón con doble confirmación | `src/adapters/clean.rs`, `src/gui/app.rs` | 3 tests de parseo; `paccache --help` verificado (conserva 3 por defecto); `pacman -Qdtq` lista 3 huérfanos reales en esta máquina |
| Suite completa | `cargo test` | **34/34 ok** |

## Pendiente / deuda conocida

- 📋 La actualización **real** end-to-end (pkexec + paru) no se ha
  probado: exige contraseña del usuario y tarda minutos. El diseño está
  verificado por documentos (`paru --sudo`) pero no ejercitado. Lo
  mismo aplica a la limpieza real (`pkexec paccache -r` y
  `pacman -Rns` de los huérfanos): la lógica de parseo está testeada,
  la ejecución con contraseña no.
- 📋 Sin CI: propuesta futura, GitHub Actions con `cargo test` en push.
- 📋 Sin LICENSE (decidir: MIT es lo habitual para esto).
- 📋 Sin PKGBUILD propio: la app se compila/instala a mano con cargo.
- 📋 GUI sin pulir: ancho fijo 520 px, sin redimensionado fino ni
  icono de ventana.

## Decisiones vigentes (por qué es como es)

- **iced 0.14** (Elm) en vez de egui/tauri: encaja con la hexagonal y
  es formativo para aprender Rust. Su API 0.14 (`iced::application`)
  difiere de la 0.13 documentada por la IA: se lee el código fuente del
  crate como fuente de verdad.
- **reqwest blocking + `Task::perform`** en vez de async/await: menos
  magia que aprender; el pool de hilos de iced (`futures::executor::
  ThreadPool`, un worker por CPU) evita congelar la ventana.
- **rustls** en vez de openssl del sistema: CachyOS trae OpenSSL 4.x
  recién salido y `openssl-sys` podría no soportarlo aún.
- **«Versión nueva» = GitHub `releases/latest`**: es justo lo que el
  PKGBUILD del AUR descarga al reconstruir el paquete.
- **Actualización real**: `paru -S --noconfirm --needed --sudo
  <wrapper-pkexec> visual-studio-code-bin`. La construcción es del
  usuario (makepkg lo exige); la instalación eleva con pkexec (polkit).
- **Progreso en vivo sin suscripciones temporales**: iced 0.14 no trae
  `time::every` en su ejecutor por defecto (el módulo está vacío), así
  que el progreso viaja por una cola compartida (`QueueReporter`) que
  una «bomba» (`Task::perform` encadenada cada 150 ms) vacía y convierte
  en mensajes. La descarga se mide con bytes reales: tamaño del `.deb`
  en crecimiento ÷ `Content-Length` del servidor de Microsoft.
- **Limpieza con pkexec directo** (sin wrapper): el wrapper pkexec de
  `aur.rs` existe solo porque paru llama a `sudo` por dentro; los
  comandos propios (`paccache -r`, `pacman -Rns`) se anteponen
  `pkexec` directamente y polkit muestra la ventana. `paccache -r`
  conserva las 3 versiones más recientes de cada paquete (defecto
  verificado), así que «volver atrás» sigue siendo posible.
- **Límites de la GUI**: sin Insiders, sin rollback, sin extensiones.
  Primera rebanada vertical a propósito.

## Cómo verificar

```bash
cargo test   # 34 tests, sin red ni root
cargo run    # abre la ventana (requiere sesión gráfica)
```