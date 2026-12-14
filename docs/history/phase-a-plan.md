# Phase A plan: keyboard and trackpad survive kernel updates

Status: **draft for review** · 2026-12-12 · Part of [architecture.md](../architecture.md)

## Goal

The keyboard and trackpad fix already works; its only problem is that it does not survive CachyOS kernel updates (Luis, 2026-12-12). Phase A fixes exactly that: after any `pacman -Syu` that brings a new kernel, the new initcall name is on the boot line before the first reboot, with no manual step. On the way it creates the Rust workspace that every later component plugs into.

**In scope:** workspace, `lt-core` (system access, status model, preflight, keyboard check and fix), `ltmb check`, `ltmb hook keyboard`, the pacman hook, tests, CI.
**Not in scope:** the pkexec root helper and the Tauri app (the pacman hook already runs as root, so the helper is only needed once the app exists), audio.

Merged from the former phases A and B of the architecture doc.

## What the keyboard check does

Ported from `backup/scripts/fix-keyboard.sh --check` and the SPI part of `backup/scripts/check-kernel-update.py`. The audio and D+ parts are left out.

For each installed CachyOS kernel (`/usr/lib/modules/<version>` with `vmlinuz` and a `pkgbase` starting with `linux-cachyos`):

1. Find the `dw_dmac_pci` initcall name. Running kernel: `/proc/kallsyms`. Other kernels: `build/System.map`, then `/boot/System.map-<version>`. Pattern: `__initstub__kmod_dw_dmac_pci__N_N_dw_pci_driver_initN`.
2. Compare with the `initcall_blacklist=` line in `/etc/default/limine`, and for the running kernel also with `/proc/cmdline`.

| Situation | Status | Message (item, rule, fix) |
| --- | --- | --- |
| Name found and in the Limine file (and in the running cmdline) | OK | `Keyboard: 7.3.8-1-cachyos: initcall name is on the boot line.` |
| Name found, missing from the Limine file | Error | `Keyboard: 7.3.8-1-cachyos: initcall name __442_139 is not on the boot line. Run install to add it.` |
| Running kernel: in the Limine file but not in `/proc/cmdline` | Warning | `Keyboard: boot entries are older than /etc/default/limine. Run limine-mkinitcpio, then reboot.` |
| No `System.map` for a kernel | Warning | `Keyboard: 6.18.55-2-cachyos-lts: cannot check, System.map missing. Install linux-cachyos-lts-headers.` |
| Not exactly one `initcall_blacklist=` line | Warning | Install will refuse to edit it automatically |

## Steps

Each step ends with `cargo fmt --check`, `cargo clippy -- -D warnings` and `cargo test` passing, and a commit.

| # | Step | Done when |
| --- | --- | --- |
| A0 | **Baseline.** Commit the move to `backup/` and the new docs. Install Rust on the laptop (`sudo pacman -S rust`) | Clean `git status`; `cargo --version` works |
| A1 | **Workspace.** Root `Cargo.toml` with `crates/lt-core` and `crates/ltmb`, `.gitignore` for `target/`, `rustfmt.toml`. Standard library only, no dependencies yet | `cargo build` and an empty test pass |
| A2 | **System access and status model.** `System { root }` reads every path relative to a root folder, so tests use a fixture tree instead of the real `/`. `Status` is `Ok`, `Warning` or `Error`, always with a reason. A `Report` holds one line per check | Unit tests for both |
| A3 | **Preflight.** DMI product `MacBook8,1`, `/etc/os-release` ID `cachyos`, `/etc/default/limine` present, at least two kernels installed (a fallback) | Tests for each pass and fail case |
| A4 | **Keyboard check**, as described above, in `lt-core/src/components/keyboard.rs` | Tests with 0, 1 and 2 matching names, a missing `System.map`, a stale cmdline, and two `initcall_blacklist=` lines |
| A5 | **`ltmb check`.** Prints one line per check, status word first; summary line; exit code 0 (all OK), 1 (warnings) or 2 (errors). `--json` prints the same report for the app later | Snapshot test of the output for one fixture |
| A6 | **Keyboard fix: `ltmb hook keyboard`.** Run by pacman as root. Adds every missing name to the single `initcall_blacklist=` line in `/etc/default/limine`, after a timestamped backup, then runs `limine-mkinitcpio`. Keeps old names (the kernel ignores unknown ones). If no name is found for a newly installed kernel, or the line is not unique, it changes nothing and prints an Error that pacman shows | Tests on fixture copies: adds one name, adds two, already up to date (no write), no name found (no write), two lines (no write) |
| A7 | **Pacman hook** `/etc/pacman.d/hooks/99-lt-macbook81-keyboard.hook`, triggered by install or upgrade of `usr/lib/modules/*/vmlinuz`, running `ltmb hook keyboard`. Runs after CachyOS's own Limine hook and regenerates the entries itself, so the order between the two hooks does not matter. First version is installed by hand (the binary to `/usr/local/bin/ltmb`, plus the hook file); the PKGBUILD comes later | On the laptop: reinstalling `linux-cachyos` triggers the hook and reports OK |
| A8 | **CI.** GitHub Actions running fmt, clippy and tests. Replaces the old workflow | Green run |
| A9 | **Run on the laptop.** `ltmb check` matches `bash backup/scripts/fix-keyboard.sh --check` and writes nothing. Then the real test: the next CachyOS kernel update, reboot, keyboard and trackpad work with no manual step | Hook output in the pacman log, keyboard works after the reboot |

## Example output

```
$ ltmb check
OK       Preflight: MacBook8,1, CachyOS, Limine, 2 kernels installed.
OK       Keyboard: 7.3.8-1-cachyos: initcall name is on the boot line.
Warning  Keyboard: 6.18.55-2-cachyos-lts: cannot check, System.map missing. Install linux-cachyos-lts-headers.

2 OK, 1 warning, 0 errors. Nothing was changed.
```

## Layout after Phase A

```
Cargo.toml
crates/lt-core/src/{lib.rs, system.rs, status.rs, preflight.rs, components/keyboard.rs}
crates/ltmb/src/main.rs
assets/pacman/99-lt-macbook81-keyboard.hook
tests/fixtures/<case>/...   etc/default/limine, proc/cmdline, proc/kallsyms, usr/lib/modules/...
.github/workflows/ci.yml
```

## How we work

- I write the code and run the tests in my environment, then copy the files into your folder. You commit, and run A7 and A9 on the laptop because only real hardware can confirm the result.
- If you connect GitHub to this project, I can push to a branch and open pull requests instead.

## Questions before starting

1. Is Rust installed on the laptop, or should A0 include installing it?
2. Do you commit the `backup/` move yourself? I can't see the `.git` folder from here.

## Progress

| Date | Step | Changes / findings | Verification | Status / next step |
| --- | --- | --- | --- | --- |
| 2026-12-12 | Plan | Phase A plan written | None yet | Waiting for review |
| 2026-12-12 | Plan | Refocused on surviving kernel updates; hook moved into phase A | None yet | Waiting for review |
| 2026-12-12 | A1 to A8 | Workspace (`lt-core`, `ltmb`, std only), status model, preflight, keyboard check and fix, `ltmb check` / `ltmb hook keyboard`, pacman hook, CI workflow `rust.yml`, new README. Fixtures are built in the tests instead of `tests/fixtures/`. A missing or duplicated `initcall_blacklist=` line is refused, not created (fresh installs: later phase) | 23 unit tests, `cargo fmt --check`, `cargo clippy -D warnings`, manual run on a fake root: check, dry run, fix, second run is a no-op. Not yet run on the laptop | **Implemented, pending A0 and A9 on the laptop** |
| 2026-12-12 | A9 (part 1) | Laptop: rust 1.100.1, release build, 23 tests pass. `ltmb check`: preflight OK, 7.3.8-1 OK, 6.18.67-1-lts Warning (headers missing, no System.map). Dry run: Error for the LTS kernel, nothing changed | Run by Luis on the MacBook | Next: install binary and hook, then `linux-cachyos-lts-headers` to trigger the hook |
| 2026-12-12 | Bug | Hook ran as root on headers install but found no name for 6.18.67-1-cachyos-lts. Cause: the LTS kernel has no Clang `__initstub__` wrapper; it calls `dw_pci_driver_init` directly (its `__initcall__kmod_...` symbol is a data entry). `initcall_blacklist` matches the called function's symbol, so the LTS needs the stable plain name `dw_pci_driver_init`. Fix: fall back to the plain name when a kernel has the function but no stub. Also: unreadable symbol files are now reported as such, not as missing | 2 new tests (25 total), fmt and clippy clean | Pending: rebuild, `sudo ltmb hook keyboard`, then boot the LTS kernel once to confirm the keyboard works there |
| 2026-12-12 | A9 (part 2) | New binary installed. `sudo ltmb check`: all 6 OK. `dw_pci_driver_init` was already on the boot line, yet the keyboard never worked on LTS | Run by Luis on the MacBook | **Pending, postponed by Luis:** boot LTS once; collect `/proc/cmdline`, `dmesg` for applespi/dw_dmac/initcall, and the LTS entry in `limine.conf`. Also pending: the next real `linux-cachyos` update with the hook installed |
