# Installation

OpenCAD comes as a desktop program for Linux; a Windows version is planned for later. The desktop program opens and saves DWG and DXF drawings, and adds file associations, printing to system printers, PDF output, plugins, command scripts and command-line automation.

Every release and its files are listed on the [releases page](https://github.com/RogerioChG/OpenCAD/releases).

## Linux

**AppImage.** Download the AppImage for your processor (`linux-x86_64` or `linux-aarch64`), make it executable and run it:

```bash
chmod +x OpenCADStudio-*-linux-x86_64.AppImage
./OpenCADStudio-*-linux-x86_64.AppImage
```

## Windows

Planned for later. The installer packaging is kept in the repository, but there is no Windows release yet.

## Updating

The desktop program checks for a newer release when it starts and tells you when one is available. Install the new package over the old one; your settings, aliases and shortcuts are kept.

## Where your settings live

Settings, the alias file, shortcuts and your own patterns and linetypes are kept in one folder:

| System | Folder |
|---|---|
| Windows | `%APPDATA%\OpenCADStudio` |
| Linux | `~/.config/OpenCADStudio` (or `$XDG_CONFIG_HOME/OpenCADStudio`) |

## Language

The interface is available in English and Brazilian Portuguese. By default it follows the system language. Change it under **Options › General**.

## Building from source

The program is written in Rust. With a current stable Rust toolchain installed:

```bash
git clone https://github.com/RogerioChG/OpenCAD.git
cd OpenCAD
cargo build --release --features electrical-project --bin OpenCADStudio
```

Linux needs the usual graphics and font development packages; the [README](https://github.com/RogerioChG/OpenCAD#build-from-source-linux) lists them.
