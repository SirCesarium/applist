<div align="center">

# applist

**A user-friendly control panel for installed Linux apps.**

[![CI](https://img.shields.io/github/actions/workflow/status/SirCesarium/applist/ci.yml?branch=main&style=flat-square)](https://github.com/SirCesarium/applist/actions/workflows/ci.yml)
[![License](https://img.shields.io/badge/license-MIT-blue.svg?style=flat-square)](LICENSE)

</div>

`applist` is a control panel for the desktop applications installed on a Linux
system. It reads the `.desktop` entries used by the launcher and desktop
environment and provides an interface to inspect, diagnose, and manage them
without hand-editing files.

## Features

- **Browse** installed applications with their icons and desktop metadata.
- **Filter** by source, kind, type, status, and health, with live facet counts.
- **Search** by name, ID, or package and inspect the full desktop entry.
- **Launch** applications and their desktop actions.
- **Hide or show** applications in the app menu through marked desktop entry
  overrides.
- **Diagnose** broken launch commands, missing icons, hidden entries, and orphan
  overrides, then apply safe fixes.
- **Uninstall** through the native package manager, Flatpak, or Snap, with a
  dry run showing the exact command first.

## Install

Prebuilt releases include `.deb` and `.rpm` packages for `x86_64` and `aarch64`,
plus `.tar.gz` archives. Download them from
[GitHub Releases](https://github.com/SirCesarium/applist/releases/latest). The
packages install both `applist-gtk` and `applist` with the desktop entry, icon,
and AppStream metadata.

### From source

Building requires Rust stable, GTK 4, libadwaita 1.7 or newer, and
`blueprint-compiler`. On Debian/Ubuntu:

```sh
sudo apt install blueprint-compiler libadwaita-1-dev libgtk-4-dev pkg-config
cargo build --release --workspace
```

Then run the GUI with `./target/release/applist-gtk` or the CLI with
`./target/release/applist --help`.

## Usage

Launch the GUI from your application launcher or with `applist-gtk`.

The CLI exposes the same catalog and operations:

```sh
applist list
applist list --status visible --source flatpak --sort size --facets
applist search editor
applist info kitty
applist launch kitty
applist visibility kitty hidden
applist doctor
applist doctor --fix --dry-run
applist uninstall kitty --dry-run
```

| Command | What it does |
| --- | --- |
| `list` | List installed applications with optional filters and sorting |
| `info` | Show the full desktop entry for one application |
| `search` | Fuzzy-match applications by name, ID, or package |
| `icon` | Render or open an application's icon |
| `visibility` | Hide or show an application |
| `overrides` | List or remove desktop entry overrides created by applist |
| `launch` | Launch an application or one of its desktop actions |
| `uninstall` | Plan and run an uninstall through the app's package source |
| `doctor` | Diagnose hidden apps, broken commands, missing icons, and overrides |
| `why` | Explain why a single application is hidden or broken |

Changes made by `applist` use marked overrides. `applist overrides list` shows
the entries it manages, and `applist overrides remove` restores the original
state.

## Development

CI runs these checks on every push and pull request:

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --workspace --locked
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace --locked
cargo deny check
cargo audit
```

## License

Distributed under the [MIT License](LICENSE).
