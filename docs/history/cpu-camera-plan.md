# Plan: CPU cap and camera modules

Status: **draft for review** · 2026-12-12 · Follows [app-plan.md](app-plan.md) (keyboard module done)

Both fixes already work on the laptop, installed by the old scripts now in `backup/`. Each becomes a module like the keyboard one: `ltmb check`, `ltmb install|uninstall <module>`, a row in the window, an entry in the manifest. The window needs no new mechanics, only per-module options.

## CPU cap

Today: `backup/scripts/install-cpu-limit.sh` installed `macbook81-cpu-cap.service`, a bash helper in `/usr/local/libexec/` and `/etc/macbook81-cpu-cap.max-khz`. At boot it lowers `scaling_max_freq` on every cpufreq policy (default 1600 MHz, hardware max 2600 MHz) and restores the old value when stopped.

New:

| Part | What |
| --- | --- |
| `ltmb cpu apply` / `ltmb cpu restore` | The helper logic in Rust: check every policy first, then write; remember the previous value in `/run/lt-macbook81/cpu-cap/`; restore only if nobody else changed it since |
| `/etc/lt-macbook81/cpu-cap-khz` | The chosen cap |
| `/etc/systemd/system/lt-macbook81-cpu-cap.service` | Oneshot at boot, runs the two commands above |
| `ltmb install cpu --mhz 1600` | Checks the value against the hardware, takes over the old script install (stops and removes its service, helper and config, keeping your value), writes config and unit, `systemctl enable --now`. Run again with another value to change the cap |
| `ltmb uninstall cpu` | `systemctl disable --now` (restores the old max), removes unit and config |
| Check | Per policy: current max vs cap (Warning if something raised it, for example after resume); service enabled; Warning if `cpupower`, `tuned` or `auto-cpufreq` is active |
| Window | Row "CPU limit"; details show the policies table and a profile choice: Cool 1300, Balanced 1600 (default), Performance 2000 MHz |

Not installed counts as OK ("Optional"), so it is never picked by default.

## Camera

Today: the `facetimehd` DKMS driver (0.7.0.1 from release 0.7.2) and firmware 5.60.0 (`firmware.bin`, `1675_01XX.dat`) were installed by hand; DKMS rebuilds the driver on kernel updates when headers are installed.

The risk on kernel updates is a missing header package or a failed DKMS build, so the first slice is the check:

| Slice | What |
| --- | --- |
| C1 check | Camera present (PCI `14e4:1570`); firmware files present with the known checksums; DKMS built for **every** installed CachyOS kernel, not just the running one (Error with the fix: install `<kernel>-headers`); module loaded; video device present. Your manual install shows as "installed outside this app", OK when all is fine |
| C2 install | For other MacBooks: download the pinned driver and firmware extractor from GitHub, check hashes, install firmware, `dkms install`. Needs network and `base-devel dkms` at install time. Larger step; after C1 |

## Steps

| # | Step | Done when |
| --- | --- | --- |
| M1 | CPU module in `lt-core` and `ltmb` (apply, restore, install, uninstall, check, takeover of the old install) | Tests on a fake root; `ltmb check` on the laptop shows the cap |
| M2 | CPU row and profile choice in the window | Change the profile from the window on the laptop |
| M3 | Camera check (C1) in `ltmb check` and the window | Shows OK on the laptop; Error when headers for a kernel are missing |
| M4 | Camera install (C2) | Later, after review |

## Progress

| Date | Step | Changes / findings | Verification | Status / next step |
| --- | --- | --- | --- | --- |
| 2026-12-12 | Plan | Drafted from `backup/scripts` and `backup/docs` | | Waiting for laptop state |
| 2026-12-12 | M1 | `components/cpu.rs`: `ltmb cpu apply/restore` (checks every policy first, saves the previous max in `/run/lt-macbook81/cpu-cap`, restores only if unchanged), `ltmb install cpu [--mhz N]` (keeps the current or old-script limit, takes over `macbook81-cpu-cap.service`, writes `/etc/lt-macbook81/cpu-cap-khz` and `lt-macbook81-cpu-cap.service`, `systemctl enable` + `restart`), `ltmb uninstall cpu`. Laptop state: old service active at 1600 MHz on 4 policies, `intel_cpufreq`; cpupower is enabled but only warned about when its settings set `max_freq` | 6 CPU tests, run on a fake root copy of the laptop state | **Pending: run on the laptop** |
| 2026-12-12 | M2 | Window: CPU row with Limit choice (Cool 1300, Balanced 1600, Performance 2000 MHz; current value kept), "Apply changes" when an installed component changes, details headings come from each component | Install of keyboard + CPU together clicked through on a fake root | **Pending: on the laptop** |
| 2026-12-12 | M3 | `components/camera.rs` (check only): PCI `14e4:1570`, firmware.bin and 1675_01XX.dat checksums (adds `sha2`, already in the lock file through Tauri), DKMS module present for every installed kernel (Error names the missing headers package), driver loaded and video device. Window row is check-only (no checkbox) | 4 camera tests; fake root screenshots | **Pending: on the laptop** |
| 2026-12-13 | M1 (laptop) | First install on the laptop: old service taken over, but `lt-macbook81-cpu-cap.service` failed. `cpu apply` read the max back right after writing it; cpufreq applies a new max in the background, so 3 of 4 policies still showed 2600 MHz, and the warnings made `ltmb` exit 1. Fix: write all policies, then wait up to 1 s for them to settle; `cpu apply/restore` exit non-zero only on errors. pkgrel 2 so the rebuilt package is clearly new | 48 core tests | **Pending: rerun on the laptop** |
| 2026-12-13 | M1 (laptop) | After the fix: service active, 4 policies at 1600 MHz, exit 0. Found: reinstalling with nothing to change left a failed service failed; install now checks `systemctl is-active` and restarts it (pkgrel 3) | Luis on the MacBook; 49 core tests | **CPU module done.** Next: camera check on the laptop |
| 2026-12-13 | M3 (laptop) | Camera check: driver loaded, both firmware checksums match, DKMS built for both kernels | Luis on the MacBook, 5 OK | **Done.** M4 (install for other MacBooks) open |
| 2026-12-13 | M4 | `ltmb install camera`: refuses with the exact `pacman -S` line when tools are missing, without headers, or when existing firmware differs; fetches pinned commits with git (checks the commit), runs the upstream extractor, checks both firmware checksums before copying, copies the driver to `/usr/src/facetimehd-0.7.0.1`, `dkms add`, `dkms install` per kernel with headers, `modprobe`. An existing install is never taken over: only missing pieces (for example one kernel's build) are added. `ltmb uninstall camera` removes only what it added (unload first; stops if the camera is busy). Window: camera row installable. pkgrel 4, optdepends dkms git base-devel curl | 3 install tests with a stand-in for git/make/dkms; refusals checked on a fake root. Not yet run for real: the laptop already has everything, so install there only reports "already in place" | **Pending: `ltmb install camera` on the laptop (expect nothing to change)**; a real download test needs a machine without the driver |
| 2026-12-13 | M4 (laptop) | `sudo ltmb install camera` on the laptop: "already in place", nothing changed, manual install left alone | Luis on the MacBook | Done as far as this laptop allows; a full download and build test needs a MacBook without the driver |
