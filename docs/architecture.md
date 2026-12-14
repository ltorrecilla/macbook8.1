# LT Macbook 8.1: app architecture

Status: **current** · updated 2026-12-13 · Owner: Luis · Progress in [tracker.md](tracker.md)

One app that makes CachyOS work on the 12-inch MacBook (Early 2015, MacBook8,1): pick the fixes, check what would change, apply them with one click, and keep them working across kernel updates. UI follows [design-guide.md](guidelines/design-guide.md); code follows [app-refactoring-guidelines.md](guidelines/app-refactoring-guidelines.md).

## 1. Language: Rust

Rust fits well:

- One binary per role. The only scripts at runtime are the vendored driver build scripts and a two-line sleep hook.
- The privileged part can be small and strict (typed requests, no shell strings), which matters for a tool that edits the boot line and installs drivers.
- Strong testing story: every component can run against a fake root folder in unit tests.

## 2. UI toolkit: Tauri (decided 2026-12-12)

The design guide asks for flat surfaces, radius 0, Tailwind colour tokens and live light/dark switching. Its original working reference was a clickable HTML preview. That rules out toolkits that impose their own look (GTK4/libadwaita is rounded and GNOME-styled).

| Option | Fit | Cost |
| --- | --- | --- |
| **Tauri** (chosen) | Window drawn with HTML/CSS: the Tailwind tokens, tables and dialogs from the guide map one to one, an HTML mock-up becomes the real UI, light/dark via `prefers-color-scheme`, browser-grade accessibility | Needs `webkit2gtk-4.1` at runtime (a pacman dependency); two languages (Rust core, plain JavaScript UI); larger package |
| Slint (not chosen) | Native, one language, tokens as a Slint global, small binary | Every control styled by hand to the guide; no reuse of HTML work |
| iced (not chosen) | Pure Rust | Most styling code; accessibility less mature |

With Tauri, the UI is only a front end: it calls `lt-core` through Tauri commands, and anything that needs root runs `ltmb` through `pkexec`. The webview never gets file or shell access.

## 3. Shape of the system

```mermaid
flowchart LR
    App["lt-macbook81<br/>Tauri window, runs as user"] -->|"pkexec ltmb ... --json"| Cli
    App --> Core
    Cli["ltmb<br/>CLI: check / install / uninstall / hook"] --> Core
    Hook["pacman and systemd-sleep hooks"] --> Cli
    Core["lt-core<br/>components, manifest, checks"] --> Sys["/etc, /usr/src, DKMS,<br/>Limine, systemd, CUPS"]
```

| Crate | Role | Runs as |
| --- | --- | --- |
| `lt-core` | Library. Hardware preflight, one module per fix, the manifest, the read-only overview for the window. All file access goes through `System`, which can point at a copy of the system for tests | Caller |
| `ltmb` | CLI with the same features as the window. Entry point for the pacman hooks and the sleep hook. With `--json` it prints one progress line per step | User for `check`; root for install, uninstall and hooks |
| `lt-app` (`lt-macbook81`) | Tauri window: component table with a button per row, details panel, check before acting, results dialog. Reads the overview directly; every change runs `pkexec /usr/bin/ltmb ... --json` and shows its steps as they arrive | User |

The window never runs as root. The polkit policy (`assets/polkit`) allows `pkexec` for `/usr/bin/ltmb` only, with the admin password each time. A separate root helper was planned first and dropped: `ltmb` already does one fixed job per command.

## 4. Components

Every fix is one file in `crates/lt-core/src/components/` with the same functions:

| Function | Does |
| --- | --- |
| `state` / `check` | Read only. OK, Warning or Error per item, each with its reason and the fix |
| `preview` | What install or uninstall would change, for the dialog. Writes nothing |
| `install` | Applies the fix. Idempotent: a second run changes nothing |
| `uninstall` | Removes only what install added, using the manifest |

Shared pieces: `preflight` (MacBook8,1 only), `Report` and `Finding` (status words, `refuse` for "nothing was changed"), `Manifest` (`/var/lib/lt-macbook81/manifest.json`: files written, names added, backups, DKMS entries per component), `components::remove_files` and `components::forget` for uninstall, `System::has_tool` and `System::discard`.

| Component | Survives kernel updates by | Notes |
| --- | --- | --- |
| Keyboard and trackpad | pacman hook `ltmb hook keyboard` adds the new kernel's initcall name to `/etc/default/limine` | Backup of the boot line before each change |
| CPU limit | Not affected | systemd service `ltmb cpu apply` at startup |
| Camera | DKMS | Pinned upstream driver and firmware extractor, checksums checked |
| Speakers | pacman hook `ltmb hook audio` rebuilds the patched driver with the compiler the kernel was built with; kernel source cached and checked against kernel.org | One WirePlumber output with the EQ inside (6 filter graphs, 2 bands each) |
| Bluetooth | Boot image hook adds the patched ACPI table to every image | Table built from the machine's own DSDT with `iasl`; only `SSDC` removed |
| Sleep | DKMS (`lt-lpss-restore`) | Restores the LPSS private registers of the SPI (keyboard) and UART (Bluetooth) controllers on wake; `MemorySleepMode=deep` set only once the module loads |
| Printers | Not affected | Packages, services, `mdns_minimal` only if `.local` names do not resolve, UFW rule only if mDNS is blocked |

Preflight: DMI product `MacBook8,1`. Unknown state stops with an Error and the reason.

## 5. Repository layout

```
Cargo.toml              workspace
crates/lt-core/         library: components, manifest, overview
crates/ltmb/            CLI
crates/lt-app/          Tauri window; ui/ holds HTML, CSS tokens, JavaScript, Lucide icons
assets/                 pacman hooks, polkit policy, desktop file, logo
assets/audio/           speaker config and the patched CS4208 driver (GPL-2.0-or-later, NOTICE.md)
assets/sleep/           lt_lpss_restore module (GPL-2.0, NOTICE.md) and the battery log hook
packaging/              PKGBUILD and install script
tools/                  link checker, manual sleep test script
docs/                   architecture, tracker, guidelines, history/
```

## 6. Distribution

A `PKGBUILD` built from the checkout (`cd packaging; makepkg -si`) installs `ltmb`, the window, the polkit policy, the hooks and the driver sources. Removing the package uninstalls the keyboard module first so no hook points at a missing program. Each module is then turned on from the window or with `sudo ltmb install <module>`. An AUR package can follow once the repository is shared.

## 7. Testing

- Unit tests per component against a temporary copy of the system files (`cargo test`).
- Every install and uninstall runs on the laptop before it is marked done. Results are in the [tracker](tracker.md); fake root tests never claim hardware results.

## 8. Open decisions

1. Hibernation: kernel 7.3.8 never writes the image. Sleep then hibernate waits for a fix.
2. Audio re-heal after sleep for machines other than the laptop.
