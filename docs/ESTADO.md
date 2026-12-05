# Estado del proyecto

_Última actualización: 2026-12-05_

## Hecho (todo verificado el 2026-12-05)

| Qué | Ancla | Verificación |
|---|---|---|
| Dominio: `Version` parsea y compara `major.minor.patch` | `src/domain/version.rs` | 12 tests unitarios |
| Dominio: `decide()` → `UpdateState` (nunca ofrece bajar) | `src/domain/update.rs` | 3 tests unitarios |
| Puertos: `LatestVersionSource`, `InstalledVersionSource`, `Updater` | `src/ports/mod.rs` | compilan; 3 implementaciones reales |
| Adaptador GitHub (`releases/latest` de microsoft/vscode) | `src/adapters/github.rs` | 3 tests de parseo; endpoint consultado a mano (devolvió 1.149.0) |
| Adaptador pacman (versión instalada, quita `-pkgrel`) | `src/adapters/pacman.rs` | 4 tests unitarios |
| Adaptador paru + wrapper pkexec (`--sudo`) | `src/adapters/aur.rs` | 3 tests unitarios; `paru --sudo` verificado en `--help` local |
| GUI iced 0.14 (Elm: estado/mensaje/update/view) | `src/gui/app.rs` | prueba de humo: 8 s vivo sin stderr (exit 124 del timeout) |
| Suite completa | `cargo test` | **23/23 ok** |

## Pendiente / deuda conocida

- 📋 La actualización **real** end-to-end (pkexec + paru) no se ha
  probado: exige contraseña del usuario y tarda minutos. El diseño está
  verificado por documentos (`paru --sudo`) pero no ejercitado.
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
- **Límites de la GUI**: sin Insiders, sin rollback, sin extensiones.
  Primera rebanada vertical a propósito.

## Cómo verificar

```bash
cargo test   # 23 tests, sin red ni root
cargo run    # abre la ventana (requiere sesión gráfica)
```