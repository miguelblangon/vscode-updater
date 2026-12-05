# vscode-updater

Actualizador gráfico de VS Code para **CachyOS / Arch Linux**.

Compara la versión que tienes instalada en `~/.local/apps/vscode`
(tarball oficial de Microsoft) con la última publicada en GitHub, y te
la instala o actualiza con un botón: descarga el tarball, lo
descomprime y lo deja en su sitio — sin root, sin contraseña y sin
terminal.

## Qué muestra

- Tu versión instalada y la última disponible.
- El veredicto: «Estás al día ✔», «Hay una versión nueva disponible»
  o «VS Code no está instalado en este equipo» (la primera vez, el
  botón dice **Instalar**).
- **Barra de progreso en vivo**: durante la descarga se rellena con los
  bytes reales (`168.4 MB de 403.3 MB (42%)`) y después muestra la fase
  en la que va (descomprimiendo, creando el acceso directo…).
- El **registro en tiempo real** de la operación para que veas qué pasó
  de verdad.

## Arquitectura

Proyecto de ejemplo de **arquitectura hexagonal** en Rust, pensado para
aprender: el dominio no conoce el sistema ni la red, y todo lo exterior
se enchufa por puertos (traits).

```text
            ┌────────────────────────────────────────────┐
            │                  dominio                   │
            │   Version, UpdateState, decide()           │
            │        (lógica pura, con tests)            │
            └────────────────▲───────────────────────────┘
                             │ dependen de él
   gui (iced) ──────► puertos (traits) ◄────── adapters
   github · local · tarball         (implementan los traits)
```

- `src/domain/` — reglas de negocio puras (versión, comparación,
  decisión).
- `src/ports/` — contratos: «qué» necesitamos, no «cómo».
- `src/adapters/` — GitHub (última versión), instalación local
  (versión instalada) y tarball oficial (instalación/actualización
  real).
- `src/gui/` — la ventana en iced (arquitectura Elm).
- `src/main.rs` — raíz de composición: conecta las piezas.

Detalles y estado: [`docs/ESTADO.md`](docs/ESTADO.md) · reglas para
colaborar/agentes: [`AGENTS.md`](AGENTS.md).

## Requisitos

- Linux con `tar` en el PATH (cualquier distro; en CachyOS/Arch
  ya viene de serie).
- Rust/Cargo para compilarlo.
- **Ningún root**: nada de instalar o actualizar pide contraseña.

## Uso

```bash
cargo run --release
```

## Desarrollo

```bash
cargo test    # 27 tests unitarios (dominio + parseo + instalación)
cargo clippy  # lints
```