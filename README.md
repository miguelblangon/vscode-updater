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

## Instalación de producción (menú de aplicaciones)

Sin root y sin repositorios: el binario release se instala con
`cargo` y la entrada del menú se registra a mano (plantillas en
`packaging/`):

```bash
# 1. Binario release a ~/.cargo/bin (ya está en el PATH)
cargo install --path . --locked

# 2. Iconos al tema hicolor (SVG de packaging/, hace falta rsvg-convert)
mkdir -p ~/.local/share/icons/hicolor/256x256/apps \
         ~/.local/share/icons/hicolor/512x512/apps
rsvg-convert -w 512 -h 512 packaging/icon.svg \
  -o ~/.local/share/icons/hicolor/512x512/apps/vscode-updater.png
rsvg-convert -w 256 -h 256 packaging/icon.svg \
  -o ~/.local/share/icons/hicolor/256x256/apps/vscode-updater.png

# 3. Entrada del menú (revisa que las rutas apunten a TU máquina)
cp packaging/vscode-updater.desktop ~/.local/share/applications/
desktop-file-validate ~/.local/share/applications/vscode-updater.desktop
update-desktop-database ~/.local/share/applications

# 4. Refrescar la caché del menú (KDE; en otras distros, la suya)
kbuildsycoca6 --noincremental
```

Después, busca «Actualizador de VS Code» en el menú y fíjala a
favoritos. Para actualizar la app en el futuro basta repetir el paso 1:
la ruta del binario no cambia y la entrada del menú sigue valiendo.

## Desarrollo

```bash
cargo test    # 27 tests unitarios (dominio + parseo + instalación)
cargo clippy  # lints
```