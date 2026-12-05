# AGENTS.md — vscode-updater

App de escritorio en Rust (iced) para CachyOS que compara la versión
instalada de VS Code (paquete AUR `visual-studio-code-bin`, leída de
pacman) con la última publicada en GitHub y permite actualizar con un
botón (`paru` reconstruye + `pkexec` pide la contraseña en ventana
gráfica).

## Comandos

| Qué | Comando | Notas |
|---|---|---|
| Tests | `cargo test` | 34 tests; no necesitan red ni root |
| Ejecutar | `cargo run` | abre la ventana; requiere sesión gráfica |
| Formato | `cargo fmt` | |
| Lints | `cargo clippy` | |

## Mapa de ficheros (arquitectura hexagonal)

- `src/domain/` — lógica pura: `Version` (parseo/comparación) y
  `decide()` (¿hay actualización?). **Nada de este directorio importa
  pacman, GitHub, iced ni nada del exterior.**
- `src/ports/` — contratos (traits): `LatestVersionSource`,
  `InstalledVersionSource`, `Updater`. Cada puerto lleva su tipo de
  error con `Display` legible.
- `src/adapters/` — implementaciones concretas: `github.rs` (releases
  de microsoft/vscode), `pacman.rs` (versión instalada), `aur.rs`
  (paru + wrapper pkexec, con salida en streaming y vigilante de la
  descarga que mide bytes reales), `clean.rs` (paccache + huérfanos vía
  pkexec directo). El parseo de cada salida externa es una función pura
  aparte, con sus tests.
- `src/gui/` — adaptador iced (arquitectura Elm: `App`/`Message`/
  `update`/`view`). Único sitio del proyecto que conoce iced. El
  progreso en vivo viaja por una cola compartida que una «bomba»
  (`Task::perform` encadenada) vacía cada 150 ms.
- `src/main.rs` — raíz de composición: único sitio que conoce los
  tipos concretos y los conecta mediante `Arc<dyn Trait>`.

## Reglas para agentes (y para humanos)

1. El dominio no conoce el exterior: si una regla de negocio necesita
   algo de fuera, pasa por un puerto (`src/ports/`).
2. Todo parseo de salida externa = función pura + test unitario
   (modelo: `adapters::github::parse_release_tag`).
3. La GUI nunca bloquea el hilo principal: trabajo lento va en
   `Task::perform` (se ejecuta en el pool de hilos de iced).
4. Prosa y comentarios en español; identificadores de código en
   inglés.
5. Tras cualquier cambio de comportamiento, esquema o pruebas,
   actualizar `docs/ESTADO.md`.
6. **No ejecutar la actualización real** (`paru -S`) durante el
   desarrollo sin que el usuario lo pida: tarda minutos y pide
   contraseña. Para probar el flujo, usar los tests de parseo.

## Constraints del entorno (verificados el 2026-12-05)

- CachyOS; VS Code viene del AUR (`visual-studio-code-bin`), se
  actualiza con `paru`, no con `pacman -Syu` pelado.
- `paru` acepta `--sudo <archivo>`: así se le pasa un wrapper que
  redirige a `pkexec` (elevación gráfica vía polkit).
- iced **0.14** cambió la API de aplicación: se usa
  `iced::application(boot, update, view)`; los patrones de iced 0.13
  (`Sandbox`, `Program` manual) ya no existen.
- reqwest **0.13**: las features son `json,rustls,blocking`
  (`rustls-tls` ya no existe). Se evita openssl del sistema porque
  CachyOS trae OpenSSL 4.x recién salido.
- El ejecutor por defecto de iced 0.14 es
  `futures::executor::ThreadPool` (un worker por CPU): bloquear una
  tarea larga (paru) no congela la ventana.
