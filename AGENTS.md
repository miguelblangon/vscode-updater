# AGENTS.md — vscode-updater

App de escritorio en Rust (iced) para CachyOS que compara la versión
instalada de VS Code (tarball oficial, leída de
`~/.local/apps/vscode/resources/app/package.json`) con la última
publicada en GitHub y permite instalar o actualizar con un botón:
descarga el tarball de Microsoft y lo intercambia en su sitio — sin
root, sin contraseña y sin sistema de paquetes de por medio.

## Comandos

| Qué | Comando | Notas |
|---|---|---|
| Tests | `cargo test` | 27 tests; no necesitan red ni root |
| Ejecutar | `cargo run` | abre la ventana; requiere sesión gráfica |
| Formato | `cargo fmt` | |
| Lints | `cargo clippy` | |

## Mapa de ficheros (arquitectura hexagonal)

- `src/domain/` — lógica pura: `Version` (parseo/comparación) y
  `decide()` (¿hay actualización? ¿hay que instalar?). **Nada de este
  directorio importa GitHub, el sistema de ficheros, iced ni nada del
  exterior.**
- `src/ports/` — contratos (traits): `LatestVersionSource`,
  `InstalledVersionSource`, `Updater`, `ProgressReporter`.
  Cada puerto lleva su tipo de error con `Display` legible.
- `src/adapters/` — implementaciones concretas: `github.rs` (releases
  de microsoft/vscode), `local.rs` (versión instalada leída del
  manifest de la instalación local), `tarball.rs` (instalador oficial:
  descarga con bytes reales, intercambio atómico por `rename` y fichero
  `.desktop`).
  El parseo de cada salida externa es una función pura aparte, con sus
  tests.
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
6. **No ejecutar la instalación real** (descarga de ~400 MB que
   modifica `~/.local/apps`) durante el desarrollo sin que el usuario
   lo pida: es SU máquina y SU instalación. Para probar el flujo, usar
   los tests de parseo y `curl -I` contra la URL de descarga.

## Constraints del entorno (verificados el 2026-12-05)

- CachyOS. La app instala VS Code en `~/.local/apps/vscode` (tarball
  oficial): sin root, sin sistema de paquetes y sin contraseña; no hay
  ni una sola llamada elevada en todo el proyecto.
- `https://update.code.visualstudio.com/<versión>/linux-x64/stable`
  redirige (302) a un CDN con `Content-Length` real (verificado:
  403 288 354 B para la 1.149.0).
- La versión instalada vive en la clave `"version"` de primer nivel de
  `resources/app/package.json` (verificado contra la instalación real:
  `{"name": "Code", "version": "1.135.0", …}`).
- iced **0.14** cambió la API de aplicación: se usa
  `iced::application(boot, update, view)`; los patrones de iced 0.13
  (`Sandbox`, `Program` manual) ya no existen.
- reqwest **0.13**: las features son `json,rustls,blocking`
  (`rustls-tls` ya no existe). Se evita openssl del sistema porque
  CachyOS trae OpenSSL 4.x recién salido.
- El ejecutor por defecto de iced 0.14 es
  `futures::executor::ThreadPool` (un worker por CPU): bloquear una
  tarea larga (la descarga) no congela la ventana.