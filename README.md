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

## Package managers

Package sources are inferred from the `.desktop` path for Flatpak, Snap, Nix,
and user-local entries, and from the system package manager reported by
`/etc/os-release` for native packages. Package names come from the owning
manager; uninstall is only available when both the manager and package can be
identified.

| Source | Uninstall command | Root | Limits |
| --- | --- | --- | --- |
| `apt` | `apt-get remove -y <package>` | Yes | Package lookup uses `dpkg-query`; removal uses `apt-get` |
| `pacman` | `pacman -R --noconfirm <package>` | Yes | Package lookup uses `pacman -Qo` |
| `dnf` | `dnf remove -y <package>` | Yes | Package lookup and size use `rpm` |
| `zypper` | `zypper --non-interactive remove <package>` | Yes | Package lookup and size use `rpm` |
| `apk` | `apk del <package>` | Yes | Ownership query; strips the package revision |
| `xbps` | `xbps-remove -y <package>` | Yes | Ownership query needs `xbps-query`; strips version and revision |
| `portage` | `emerge --unmerge <category>/<name>` | Yes | Package lookup uses `qfile`, with `equery` only when `qfile` cannot be run; strips the version |
| `flatpak` | `flatpak uninstall -y [--delete-data] <scope> <app-id>` | No | Scope is `--user` or `--system` from the entry path; `--keep-data` omits `--delete-data`; system installs may prompt through Flatpak itself |
| `snap` | `snap remove <name>` | Yes | Package name comes from `X-SnapInstanceName` in `[Desktop Entry]` |
| `nix` | `nix-env --profile <profile> --uninstall <name>` or `nix profile remove --profile <profile> <element>` | No | Entry must resolve to a `/nix/store` path in the selected Nix profile; NixOS, default, and home-manager profiles are rejected |

Entries whose source falls back to `system` or `unknown` are not uninstalled
automatically. For user-local `.desktop` entries, applist deletes the `.desktop`
file and, for an AppImage launcher, the binary when it lives inside `$HOME`;
other files are kept.

### Privilege escalation

Commands that need root use `pkexec`, PolicyKit's graphical elevation helper,
when a graphical session is available.

- The GUI uses `pkexec` only and never falls back to `sudo`. If `pkexec` is
  missing or authentication is cancelled, the uninstall is not run.
- The CLI tries `pkexec` first when `DISPLAY` or `WAYLAND_DISPLAY` is set. It
  falls back to `sudo` only when `pkexec` is missing, cannot be started, or
  exits with code 127. Cancelling the PolicyKit prompt (exit code 126) does not
  fall back.
- Without `DISPLAY` or `WAYLAND_DISPLAY`, the CLI runs `sudo` directly.
- Flatpak, Nix, and local removals do not need either helper.

## Size detection

The size shown for an application is the installed size reported by its package
manager, or the AppImage file size for local AppImages. It is package metadata,
not a disk-usage scan. Dependencies, configuration, caches, and user data are
not included.

| Source | How size is resolved |
| --- | --- |
| `apt` | `dpkg-query` `Installed-Size` field |
| `pacman` | `pacman -Qi` `Installed Size` field |
| `dnf`, `zypper` | `rpm` `%{SIZE}` field |
| `flatpak` | `flatpak list --app --columns=application,size`; `flatpak info --show-size` for details |
| `apk` | `apk info -a` installed size |
| `xbps` | `xbps-query -p installed_size` |
| `portage` | `SIZE` file under `/var/db/pkg` |
| `nix` | `du -sb` on the `/nix/store` path; details only, not used for size sorting |
| local AppImage | AppImage file size |
| `snap`, other local entries, `system`, `unknown` | no size |

Package sizes are cached in memory for five minutes. Applications without a
known size sort after those with a size when ordering by size.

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
