<p align="center">
  <a href="README.md">English</a> ·
  <a href="docs/readme/README.pt-BR.md">Português (Brasil)</a>
</p>

<p align="center">
  <img src="assets/logo.svg" width="112" alt="OpenCAD logo">
</p>

<h1 align="center">OpenCAD</h1>

<p align="center">
  Open-source 2D drafting and 3D modeling for the desktop, with Electrical and Mechanical tabs. Built with Rust.
</p>

<p align="center">
  <a href="LICENSE"><img alt="GPL-3.0 license" src="https://img.shields.io/github/license/RogerioChG/OpenCAD"></a>
</p>

## Overview

OpenCAD (OCD) is a desktop CAD application for technical drawing, layout work and solid modeling. It reads and writes DWG and DXF drawings natively and adds two discipline tabs on top of the general-purpose CAD core:

- **Electrical** — schematic drawing in the style of AutoCAD Electrical: projects, sheets, components, wires, ladders, cross-references and reports.
- **Mechanical** — mechanical drawing tools, including part identity and bill-of-materials support.

OpenCAD is a fork of [OpenCADStudio](https://github.com/HakanSeven12/OpenCADStudio) by HakanSeven12; see [Credits](#credits).

The project is under active development. Keep backups of important production drawings and report reproducible problems through [GitHub Issues](https://github.com/RogerioChG/OpenCAD/issues).

## Platforms

- **Linux** — the supported platform today (AppImage releases and building from source).
- **Windows** — planned for later. The packaging files for it are kept in the repository (`packaging/windows/`), but it is not released yet.

## Highlights

- **Native drawing workflow** — open, edit, recover and save DWG and DXF files without a conversion service.
- **Precise 2D drafting** — lines, polylines, curves, splines, hatches, object snaps, tracking, layers, blocks and external references.
- **Documentation tools** — text, dimensions, leaders, tolerances, tables, model space, paper space, viewports and plot styles.
- **Kernel-backed 3D modeling** — solid primitives, extrusion, revolution, sweep, loft, Boolean operations and ACIS entity tessellation.
- **GPU rendering** — accelerated 2D and 3D viewports through `wgpu`, with orthographic and perspective cameras.
- **Extensible workflows** — native plugins, command scripts, headless conversion and a line-based JSON automation API.

## File workflows

| Format or workflow | Support |
| --- | --- |
| DWG | Read and write; versioned save targets from R14 through 2018 |
| DXF | Read and write; versioned save targets from R14 through 2018 |
| BAK / SV$ | Open drawing backups and autosave files |
| OBJ | Import polygon meshes |
| SVG / SVGZ | Import vector shapes as a block (`SVGIN`, or `IMPORT`) |
| LandXML | Import `CgPoint` survey points |
| STL | Export 3D mesh data |
| STEP AP203 / AP214 / AP242 | Import B-rep solids; export solids as exact B-reps |
| PDF | Plot layouts and selected geometry |
| CSV | Extract entity property data |
| CTB / STB | Load and edit plot style tables |

## Install (Linux)

Download the AppImage from the [releases page](https://github.com/RogerioChG/OpenCAD/releases), make it executable and run it:

```bash
chmod +x OpenCADStudio-*-linux-x86_64.AppImage
./OpenCADStudio-*-linux-x86_64.AppImage
```

If no release is published yet, build from source as described below.

## Languages

The interface follows the system language or can be switched in the application settings. Two languages are provided: English and Brazilian Portuguese.

## Build from source (Linux)

Requirements:

- Git
- Current stable Rust toolchain
- Graphics and font development libraries

On Ubuntu or Debian, install the native dependencies with:

```bash
sudo apt update
sudo apt install libgl1-mesa-dev libx11-dev libxcursor-dev libxi-dev \
  libxrandr-dev libxkbcommon-dev libwayland-dev libfontconfig1-dev \
  libfreetype6-dev
```

Then build and run (the Electrical project features need `--features electrical-project`):

```bash
git clone https://github.com/RogerioChG/OpenCAD.git
cd OpenCAD
cargo build --release --features electrical-project --bin OpenCADStudio
cargo run --release --features electrical-project --bin OpenCADStudio
```

The resulting binary is written to `target/release/OpenCADStudio`. The binary and the crates keep the name `OpenCADStudio` that they inherit from the original project.

To produce a local executable for manual testing (without packaging an AppImage), use the helper script:

```bash
scripts/build-test-executable.sh [output-dir]
```

It builds in release mode with the `electrical-project` feature (override with `OCD_FEATURES`) and writes `OpenCAD-teste`, plus a `.txt` file with the commit, features and SHA-256, to `../dist` by default.

## Automation

The binary supports one-shot conversion, a persistent headless server, and a client-neutral MCP endpoint for AI applications:

```bash
OpenCADStudio --export input.dwg output.dxf
OpenCADStudio --export input-r12.dxf output.dwg --target-version R14
OpenCADStudio --serve
OpenCADStudio --serve --port 4242
OpenCADStudio --mcp
```

The automation server exchanges one JSON object per line over standard input/output or a local TCP socket. The MCP endpoint exposes the live editor through the same tools to every compatible client. To connect a client, configure it to launch `OpenCADStudio --mcp`. See the [MCP control guide](docs/automation/README.md).

## Plugins

Plugins run in separate processes and communicate with the host through the versioned plugin API.

- [Plugin architecture](docs/plugin-architecture.md)
- [Plugin template](docs/plugin-template/README.md)
- [Plugin registry](plugins/README.md)

## Project documentation

- [Automation API](docs/automation/README.md)
- [Plugin architecture](docs/plugin-architecture.md)
- [Tessellation pipeline](docs/tessellation.md)
- [Security policy](SECURITY.md)

## Contributing

Bug reports, focused pull requests, translations and documentation improvements are welcome.

- Search the existing [issues](https://github.com/RogerioChG/OpenCAD/issues) before opening a new report.
- Report vulnerabilities privately by following the [security policy](SECURITY.md).

Application translations live in `locales/*/opencadstudio.ftl`; source labels map through `crates/ocs_base/src/locale_catalog.rs`. After editing translations, run `python3 scripts/export-locales.py` and validate with `python3 scripts/test_locales.py` and `cargo test --lib i18n::tests`.

## Credits

OpenCAD is a fork of [OpenCADStudio](https://github.com/HakanSeven12/OpenCADStudio), created by HakanSeven12 and its contributors. The drawing core, the DWG/DXF support, the renderer and most of the commands come from that project. Thank you to the original authors.

## License

OpenCAD is distributed under the [GNU General Public License v3.0](LICENSE), the same license as the original project.
