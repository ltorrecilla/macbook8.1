# App plan: LT Macbook 8.1 window, keyboard and trackpad module first

Status: **draft for review** · 2026-12-12 · Builds on [architecture.md](../architecture.md) and [phase-a-plan.md](phase-a-plan.md)

## Goal

A desktop window, built with Tauri and following the [design guide](../guidelines/design-guide.md), where you can see whether the keyboard and trackpad fix is in place for every kernel and turn it on or off with one click. Other modules (audio, CPU, camera, Bluetooth) plug into the same window later, one row each.

## One simplification to the architecture

The architecture had a separate root helper, `lt-helper`. `ltmb` can do that job: the window runs `pkexec /usr/bin/ltmb install keyboard --json`, polkit asks for the password, and `ltmb` (already tested on the laptop) does the work. That means one root program, with fixed commands only, and no plan files passed between processes. The window itself never runs as root.

```mermaid
flowchart LR
    W["Window (Tauri)<br/>runs as you"] -->|"check, preview: in-process"| Core["lt-core"]
    W -->|"pkexec ltmb install/uninstall keyboard --json"| Ltmb["ltmb (root)"]
    Ltmb --> Core
    Hook["pacman hook"] --> Ltmb
```

## What the keyboard module does

| Action | What changes | Undo |
| --- | --- | --- |
| Check | Nothing. Per kernel: initcall name on the boot line or not | |
| Install | Adds missing names to `/etc/default/limine` (backup first), installs the pacman hook in `/etc/pacman.d/hooks/`, rebuilds the boot entries, records all of it in `/var/lib/lt-macbook81/manifest.json` | Uninstall |
| Uninstall | Removes the hook. Optional (Advanced options, off by default): removes the names the app added and rebuilds the boot entries | Install again |

The hook is part of the module, not of the package, so it is only active while the module is installed. The hand-installed version from Phase A (`/usr/local/bin/ltmb` and its hook) is detected and replaced on first install.

## The window

Following the design guide: flat, radius 0, Tailwind tokens, light and dark from the desktop with an override button.

- **Title bar:** logo, "LT Macbook 8.1", one-line description, theme button, Help.
- **Left: components table.** Checkbox, Component, Status (icon + word), Details. One row for now: "Keyboard and trackpad".
- **Right: details of the selected row.** What it fixes in one sentence, a table per kernel (Kernel, Status, Reason), Advanced options (closed): "Remove added names on uninstall".
- **Footer:** Log, summary ("1 component, 1 needs attention"), primary button "Install 1 component" or "Apply changes".
- **Check before acting dialog:** files that will change, backup location, boot entries rebuilt, "you will be asked for your password". Then progress, then the results table with Copy log.
- **Wrong hardware or not CachyOS:** centred empty state with the reason; nothing can be installed.

## Technical choices

- **Front end without npm:** plain HTML, CSS and JavaScript modules served from `crates/lt-app/ui/`, no bundler or framework. Tokens in `tokens.css` (light and dark sets), Lucide icons copied in as SVG files. Fewer moving parts and it builds offline once the Rust crates are downloaded.
- **Tauri v2**, with only the commands the window needs (`check`, `preview`, `run`), no shell or file system access for the web page.
- **JSON:** `ltmb --json` prints the report; `ltmb install --json` prints one JSON line per step so the window can show progress. This adds `serde` and `serde_json`.
- **Packaging:** a local `PKGBUILD` that installs `/usr/bin/ltmb`, `/usr/bin/lt-macbook81` (the window), the polkit policy, the desktop file and icon. Depends on `webkit2gtk-4.1` and `polkit`.

## Steps

Each step ends with fmt, clippy and tests passing, and the tracker updated.

| # | Step | Done when |
| --- | --- | --- |
| E1 | `ltmb install keyboard` / `uninstall keyboard` with manifest, `--json` output and JSON progress lines. `hook keyboard` stays as the pacman entry point | Tests: install twice changes nothing the second time; uninstall removes the hook; adopting the Phase A install |
| E2 | Polkit policy and local `PKGBUILD` | `makepkg -si` on the laptop installs, `ltmb check` works from `/usr/bin` |
| E3 | Tauri skeleton: title bar, tokens, light/dark following the desktop, theme button | Window opens on the laptop in both themes |
| E4 | Components table and details panel fed by `check` | Shows the same verdicts as `ltmb check` |
| E5 | Check dialog, pkexec run, progress, results | Install and uninstall from the window on the laptop |
| E6 | Design checklist (guide section 11): both themes, 100% and 150% scaling, keyboard only | All items ticked |

## Questions

1. Building Tauri downloads its Rust crates from crates.io once. Is that fine with "offline", which I read as no GitHub?
2. Name of the window program: `lt-macbook81`?
3. Uninstall: keep the added names on the boot line by default (harmless), with removal as an advanced option?

## Progress

| Date | Step | Changes / findings | Verification | Status / next step |
| --- | --- | --- | --- | --- |
| 2026-12-12 | Plan | Approved by Luis with defaults: one-time crates.io download is fine, program name `lt-macbook81`, uninstall keeps names by default | | |
| 2026-12-12 | E1 | `ltmb install keyboard` / `uninstall keyboard [--remove-names]`, manifest in `/var/lib/lt-macbook81/manifest.json`, `--json` step lines, check reports whether the hook is installed. Adds `serde`/`serde_json`. Bug found and fixed: two backups in the same second overwrote each other's name; backups now get `-2`, `-3` | 34 core tests (install idempotent, Phase A hook adopted, refuses an uneditable boot line, keeps going for a kernel without headers, uninstall keeps or removes only added names), clippy and fmt clean, manual run on a fake root | **Implemented, pending run on the laptop.** Next: E2 |
| 2026-12-12 | E1 (laptop) | `install keyboard` on the laptop: names already there, hook already there, manifest created. The summary said "Changes were made" with no step explaining it; install now prints "recorded the install in ...manifest.json" when it writes the manifest | Luis on the MacBook; 34 tests | Done |
| 2026-12-12 | E2 | `assets/polkit/org.ltmacbook81.ltmb.policy` (pkexec for `/usr/bin/ltmb` only, admin password each time), `packaging/PKGBUILD` building from the checkout (`--locked`, runs the tests), `lt-macbook81.install` (uninstalls the module before package removal so no hook points at a missing program; re-points the hook on upgrade) | XML and shell syntax checked here; makepkg cannot run in my environment (not Arch) | **Pending `makepkg -si` on the laptop** |
| 2026-12-12 | E2 (laptop) | `makepkg -si` installed the package; `/usr/bin/ltmb install keyboard` re-pointed the hook; old `/usr/local/bin/ltmb` removed; `ltmb check` 7 OK | Luis on the MacBook | Done |
| 2026-12-12 | E3 | `crates/lt-app` (Tauri 2, binary `lt-macbook81`): header bar with logo, name, description, theme button and Help; two columns and footer as placeholders; tokens in `tokens.css`; Lucide 1.91.0 icons as CSS masks; theme follows the desktop, the button saves a choice in `~/.config/lt-macbook81/settings.json`, a desktop change clears it; Help opens the project page; footer shows the `check` summary to prove the Rust bridge. PKGBUILD now also builds and installs the window, desktop file and icon. **Deviation from the guide:** the window keeps KDE's own title bar (minimise, maximise, close) and the guide's title bar content sits in a header bar below it, so window handling stays native | Builds, clippy and tests clean; screenshots in light and dark under Xvfb | **Pending: run on the laptop** |
| 2026-12-12 | E3 (laptop) | Window opens on the MacBook | Luis | Done |
| 2026-12-12 | E4 | `lt-core::overview` builds one view per component (summary from the worst item, automatic updates finding, one row per kernel, running kernel marked); `overview` command in the window; components table (checkbox, Component, Status, Details) with items that need attention picked by default; details panel with description, banners, automatic updates, kernels table and Advanced options (uninstall keeps or removes names); footer shows the summary and "Install N components" (still disabled, wired in E5); "Check again" reloads | 36 core tests, clippy and fmt clean; screenshots in light and dark on a fake root (LTS name missing, hook missing) | **Pending: rebuild and look on the laptop.** Next: E5 |
| 2026-12-12 | E5 | `keyboard::preview` lists what install or uninstall would change without writing; window commands `preview` and `run` (runs `pkexec /usr/bin/ltmb <install or uninstall> keyboard [--remove-names] --json`, sends each step to the page as it happens, password prompt closed = Cancelled). Dialogs: check before acting (changes, backup, rebuild, password note), progress with a growing steps table (Esc blocked while running), results with Finished / Finished with warnings / errors / Cancelled, Copy log, Close. Install button picks components that need attention; Uninstall button in the details panel honours Advanced options; Log reopens the last results | 38 core tests (preview matches install and uninstall, refuses an uneditable boot line), clippy and fmt clean; install and uninstall clicked through on a fake root in light and dark (warning there is expected: boot entries are not rebuilt on a copy) | **Pending: install and uninstall from the window on the laptop.** Next: E6 |
| 2026-12-12 | E5 (laptop) | Install and uninstall from the window | Luis ("next") | Done |
| 2026-12-12 | E6 | Design checklist (guide 11): all window strings moved to `ui/strings.js` (static labels in `index.html` filled from it); last two hard-coded colours turned into tokens (`--on-accent`, `--backdrop`); focus ring on rows, checkboxes and Advanced options; components table works by keyboard (Tab reaches the row, Up/Down move, Space picks, Enter selects); banners show the status word, not only the icon; the remove-names choice survives a redraw. Checked: title bar, what left / how right / primary bottom right, tokens and radius 0, theme follows the desktop and the button, Advanced options closed with summary, status icon + word + reason, check dialog before and results after, Lucide only, no em or en dashes | Keyboard only (Tab order: theme, Help, row, checkbox, Advanced options, footer) and 2x scaling clicked through under Xvfb in both themes; 38 core tests, clippy clean | **Pending: quick look at 150% on the laptop.** Keyboard module done |
