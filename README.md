# vscode-updater

Actualizador gráfico de VS Code para **CachyOS / Arch Linux**.

Compara la versión que tienes instalada (paquete AUR
`visual-studio-code-bin`, leída de pacman) con la última publicada en
GitHub, y te la actualiza con un botón: `paru` reconstruye el paquete y
`pkexec` pide la contraseña en una ventana gráfica — sin terminal.

## Qué muestra

- Tu versión instalada y la última disponible.
- El veredicto: «Estás al día ✔» o «Hay una versión nueva disponible».
- Un botón **Actualizar a X.Y.Z** que ejecuta la actualización real.
- **Barra de progreso en vivo**: durante la descarga se rellena con los
  bytes reales (`120.3 MB de 287.8 MB (42%)`) y después muestra la fase
  en la que va makepkg (compilando, instalando…).
- El **registro en tiempo real** de la actualización (salida de `paru`)
  para que veas qué pasó de verdad.
- El botón **Limpiar caché** (con doble confirmación): borra las
  versiones viejas de la caché de pacman (`paccache -r`, conserva las 3
  más recientes) y elimina los paquetes huérfanos.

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
   pacman · github · paru          (implementan los traits)
```

- `src/domain/` — reglas de negocio puras (versión, comparación).
- `src/ports/` — contratos: «qué» necesitamos, no «cómo».
- `src/adapters/` — GitHub (última versión), pacman (instalada),
  paru + pkexec (actualización real).
- `src/gui/` — la ventana en iced (arquitectura Elm).
- `src/main.rs` — raíz de composición: conecta las piezas.

Detalles y estado: [`docs/ESTADO.md`](docs/ESTADO.md) · reglas para
colaborar/agentes: [`AGENTS.md`](AGENTS.md).

## Requisitos

- CachyOS o Arch con `paru` instalado.
- VS Code desde el AUR (`visual-studio-code-bin`).
- Rust/Cargo para compilarlo.

## Uso

```bash
cargo run --release
```

## Desarrollo

```bash
cargo test    # 34 tests unitarios (dominio + parseo + progreso + limpieza)
cargo clippy  # lints
```