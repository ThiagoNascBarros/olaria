<p align="center">
  <img src="docs/imagens/icone.png" alt="Olaria icon: a clay pot with two cream stripes" width="128">
</p>

<h1 align="center">Olaria</h1>

<p align="center">
  <strong>A native C# and .NET IDE for Linux</strong><br>
  Written in Rust, with Wayland and Vulkan, in an interface inspired by Visual Studio 2026.
</p>

<p align="center">
  <a href="https://github.com/ThiagoNascBarros/olaria/releases/latest">Download</a> ·
  <a href="#what-works-today">Features</a> ·
  <a href="#install">Install</a> ·
  <a href="README.pt-BR.md">Leia em português</a>
</p>

---

Olaria opens `.sln` and `.slnx` solutions, gives C# completion and refactoring through Roslyn,
builds and runs projects, debugs with breakpoints, runs tests and handles Git.

> An *olaria* is a pottery workshop, where clay is shaped. That is why the icon is a clay pot,
> and why clay is the interface's accent color.

![Olaria editor in the dark theme, with a console project open](docs/imagens/editor-escuro.png)

## What works today

| Stage | What it delivers | Status |
|---|---|---|
| 0. Foundation | Window, dockable panels, light and dark themes | Done |
| 1. Editor and solutions | Create console projects, open `.sln`/`.slnx`, edit, save, search in files | Done |
| 2. C# intelligence | Completion, navigation, diagnostics and refactoring | Done |
| 3. Build and run | Build, error list, NuGet, launch profiles | Done |
| 4. Debugging | Breakpoints, stepping, variables, call stack | Done |
| 5. Tests | Discover, run and debug tests | Done |
| 6. Git | Changes, history, branches, conflicts | Done |
| 7. Web | `.http` files, Hot Reload, colors in web pages | Done |
| 8. Everyday comfort | Autosave, UI scale and zoom, Linux terminal, menus with icons | Done |
| 9. AI and extensions | Assistant, MCP, extension API | Planned |

The app's interface is in Portuguese.

## Install

Download the `.deb` from the [latest release](https://github.com/ThiagoNascBarros/olaria/releases/latest)
and, in the folder where it was saved:

```bash
sudo apt install ./olaria_*_amd64.deb
```

It needs a Wayland session with a Vulkan driver, on Ubuntu 24.04, Debian 13 or newer, and the
[.NET SDK 10](https://learn.microsoft.com/dotnet/core/install/linux). What changes in each version
is in the [CHANGELOG](CHANGELOG.md).

The first time it needs them, Olaria downloads to `~/.local/share/olaria/tools`:

- the official C# language server, [Roslyn](https://github.com/dotnet/roslyn) (MIT), from NuGet
- the [netcoredbg](https://github.com/Samsung/netcoredbg) debugger (MIT), checking its SHA-256

## Build from source

Besides the above, you need [Rust](https://rustup.rs) and, on Ubuntu:

```bash
sudo apt install build-essential pkg-config libwayland-dev libxkbcommon-dev libfontconfig-dev
```

```bash
cargo run --release
```

The first build takes a while because it includes the UI framework. `rustup` downloads the Rust
version the project uses by itself. To open something directly:
`cargo run --release -- path/Shop.slnx`.

## Development

| Folder | Contents |
|---|---|
| `crates/olaria-core` | Backend: projects, solutions, documents and settings. Knows nothing about the UI |
| `crates/olaria/src/views` | Screens: show the data they receive and emit events |
| `crates/olaria/src/workspace` | Wiring: carries screen events to the backend |
| `packaging` | `.deb` package |

```bash
cargo test --workspace
```

The tests in `crates/olaria/tests` open the whole window without needing a screen. To save a
screenshot of each step:

```bash
OLARIA_SHOTS=/tmp/olaria cargo test -p olaria --test flow
```

Tests that use the real .NET SDK only run with `cargo test -- --include-ignored`.

Branches, releases and how to send a change are in [CONTRIBUTING.md](CONTRIBUTING.md).

## Origin

Olaria is an independent implementation, based on public documentation and observable
behavior. It contains no Visual Studio code or visual assets, and it is not affiliated with
Microsoft or Anthropic. Visual Studio is a trademark of Microsoft.

The interface uses [GPUI Kit](https://github.com/longbridge/gpui-kit) (Apache-2.0), the
[Fluent](https://github.com/microsoft/fluentui-system-icons) icons (MIT) and the Inter and
Cascadia Code fonts (OFL). Their licenses sit next to the files in `crates/olaria/assets`.

## License

Olaria is licensed under either of [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your
option. Unless you say otherwise, any contribution you submit is licensed the same way, with no
additional terms. To report a security problem, see [SECURITY.md](SECURITY.md).
