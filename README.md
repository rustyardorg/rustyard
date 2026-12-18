<p align="center">
  <a href="https://rustyard.store"><picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/assets/hero.png">
    <img src="docs/assets/hero.gif" width="800" alt="Containers labelled VS Code, grep and TeamViewer flip to Zed, ripgrep and RustDesk, then come together as the Rustyard logo. There's a Rust alternative for that.">
  </picture></a>
</p>

<h1 align="center">Rustyard</h1>

<p align="center"><b>The app store for software written in Rust.</b><br>
Find and install Rust alternatives to the programs you use.</p>

<p align="center">
<a href="https://rustyard.store/get/"><b>Download</b></a> ·
<a href="https://rustyard.store">Browse the apps</a> ·
<a href="#documentation">Docs</a> ·
<a href="CONTRIBUTING.md#add-an-app">Add an app</a>
</p>

<p align="center">
<a href="https://github.com/rustyardorg/rustyard/releases"><img src="https://img.shields.io/github/v/release/rustyardorg/rustyard?style=flat&colorA=111111&colorB=2ea44f&label=release" alt="Latest release"></a>
<a href="https://github.com/rustyardorg/rustyard/stargazers"><img src="https://img.shields.io/github/stars/rustyardorg/rustyard?style=flat&colorA=111111&colorB=dfb317&label=stars" alt="GitHub stars"></a>
<a href="registry/apps"><img src="https://img.shields.io/badge/apps-200%2B-111111?style=flat&colorA=111111&colorB=2ea44f" alt="Applications in the registry"></a>
<a href="docs/MCP.md"><img src="https://img.shields.io/badge/MCP-local%20%2B%20remote-111111?style=flat&colorA=111111&colorB=8a63d2" alt="MCP server, local and remote"></a>
<a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-111111?style=flat&colorA=111111&colorB=007ec6" alt="MIT license"></a>
</p>

---

**Rustyard** is a free, open-source app store and package manager for applications written in Rust. Type the name of a program you already use, such as VS Code, grep or TeamViewer, and Rustyard shows the Rust alternatives (Zed, ripgrep, RustDesk), how closely each one replaces it, and what it can't do yet. One click installs it on Windows, macOS or Linux, checked against its published checksum. Think of it as an open-source alternative to the Mac App Store, Microsoft Store or Setapp, for software written in Rust.

- **Search by the program you use.** 200+ Rust apps, mapped to 200+ programs they replace.
- **Verified installs.** Into your user account, checked against a checksum, and removed cleanly.
- **Oxidize.** Finds installed programs that have a Rust alternative, and can make `ls` open eza.
- **Native and private.** One GPU-drawn program, no Electron. No account, no telemetry, works offline.
- **Open to agents.** A local and remote [MCP server](docs/MCP.md), a [REST API](docs/API.md) and the whole registry as JSON.

## Install

| System | Runs on | Command |
|---|---|---|
| **Windows** | 10 and 11 · x64, Arm64 | `irm https://rustyard.store/install.ps1 \| iex` in PowerShell, [no administrator rights](docs/INSTALL.md#windows). Not in WinGet yet: `winget install Rustyard.Rustyard` works once it is accepted. |
| **macOS** | 11 or later · Apple silicon, Intel | `brew install --cask rustyardorg/tap/rustyard` |
| **Arch Linux** | x86-64, ARM64 | [Download the tar.gz](docs/INSTALL.md#download). Not in the AUR yet: `yay -S rustyard-bin` works once it is published. |
| **Debian, Ubuntu** | Debian 12+, Ubuntu 22.04+ · x86-64, ARM64 | `sudo apt install ./rustyard_*.deb` from the [latest release](https://github.com/rustyardorg/rustyard/releases/latest) |
| **Fedora, openSUSE** | Fedora, RHEL 10, openSUSE Tumbleweed, Leap 16 · x86-64, ARM64 | `sudo dnf install ./rustyard-*.rpm` from the [latest release](https://github.com/rustyardorg/rustyard/releases/latest) |
| **Nix** | Linux x86-64 and ARM64, Apple silicon | `nix profile install github:rustyardorg/rustyard` |
| **From source** | Rust 1.88 or later | `cargo install --git https://github.com/rustyardorg/rustyard --locked rustyard` |

Every download, Windows and NixOS notes, updates and a prompt that lets an AI assistant install it: [Install and update](docs/INSTALL.md).

## Usage

Run `rustyard` to open the app. Everything it does also works in a terminal:

```bash
rustyard search vscode     # Rust alternatives to a program
rustyard install zed
rustyard update --all
rustyard oxidize           # programs on this computer that a Rust app can replace
rustyard replace eza       # `ls` opens eza; `rustyard restore eza` undoes it
rustyard uninstall zed
```

`rustyard --help` lists every command.

## Documentation

| | |
|---|---|
| **Using Rustyard** | [Install and update](docs/INSTALL.md) · [How it works](docs/HOW-IT-WORKS.md) · [Security model](docs/HOW-IT-WORKS.md#security) · [FAQ](docs/FAQ.md) |
| **Agents and scripts** | [MCP server](docs/MCP.md) · [REST API and data files](docs/API.md) · [OpenAPI 3.1](https://rustyard.store/api/v1/openapi.json) |
| **The registry** | [How it works](docs/REGISTRY.md) · [Add an app](CONTRIBUTING.md#add-an-app) · [Manifest reference](CONTRIBUTING.md#manifest-reference) |
| **Developing Rustyard** | [Contributing](CONTRIBUTING.md#work-on-rustyard) · [Development notes](docs/DEVELOPMENT.md) · [Performance](docs/PERFORMANCE.md) · [Packaging](packaging/README.md) · [API Worker](worker/README.md) |
| **Project** | [Security policy](.github/SECURITY.md) · [Code of conduct](.github/CODE_OF_CONDUCT.md) · [License](LICENSE) |

## Contributing

Rustyard grows through the people who add apps to it. Adding one takes a four-line file in [`registry/apps`](registry/apps) and a pull request: [Add an app](CONTRIBUTING.md#add-an-app), or [suggest one in an issue](https://github.com/rustyardorg/rustyard/issues/new?template=app-suggestion.yml).

## Team

Rustyard is a team effort by Einar Holt ([LinkedIn](https://www.linkedin.com/in/einarholt), [GitHub](https://github.com/byggmesterPRO)), Mikkel Skretteberg ([LinkedIn](https://www.linkedin.com/in/mikkelskretteberg/), [GitHub](https://github.com/mskre)) and Oscar Westbye ([LinkedIn](https://www.linkedin.com/in/oscar-gangstad-westbye-3b2831250/), [GitHub](https://github.com/Oscar-west)), AI engineers at [Wybe Robotics](https://wybe.me). We started the project together in December 2026. [More about us](https://rustyard.store/about/).

If Rustyard is useful to you, a ⭐ on GitHub helps other people find it.

## License

MIT. See [LICENSE](LICENSE).

The Rust logo in `crates/rustyard/assets/` is © the Rust Foundation, from [rust-lang/rust-artwork](https://github.com/rust-lang/rust-artwork), under [CC-BY 4.0](https://creativecommons.org/licenses/by/4.0/). Rustyard converts it and fills it with its orange accent to show it as the "R" of "Rust". Rustyard is an independent project, not affiliated with or endorsed by the Rust Foundation. See the [Rust trademark policy](https://rustfoundation.org/policy/rust-trademark-policy/).

## Star history

<a href="https://www.star-history.com/?repos=rustyardorg%2Frustyard&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=rustyardorg/rustyard&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=rustyardorg/rustyard&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=rustyardorg/rustyard&type=date&legend=top-left" />
 </picture>
</a>

## Contributors

Thank you to everyone who has added an app, fixed a bug or improved Rustyard.

<a href="https://github.com/rustyardorg/rustyard/graphs/contributors">
  <img alt="Rustyard's contributors" src="https://contrib.rocks/image?repo=rustyardorg/rustyard" />
</a>
