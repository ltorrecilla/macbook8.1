# Tracker

The one place for status, open work, bugs found and how each module was verified. Plans and notes from building each module are kept in `docs/history/` for reference.

Last update: 2026-12-13 · Package `lt-macbook81` 0.1.0-12 · 92 core tests, clippy and rustfmt clean

## Modules

| Module | `ltmb` name | What it does | Status |
| --- | --- | --- | --- |
| Keyboard and trackpad | `keyboard` | Adds the DesignWare initcall name of every kernel to the Limine boot line; pacman hook does it again after kernel updates | Done, confirmed on the laptop |
| CPU limit | `cpu` | systemd service caps the top speed (1300, 1600 or 2000 MHz) | Done, confirmed on the laptop |
| Camera | `camera` | FaceTime HD driver (DKMS) and firmware | Check confirmed on the laptop. Install written and tested on a fake root; the laptop keeps its earlier install |
| Speakers | `audio` | Patched CS4208 driver (DKMS), rebuild hook after kernel updates, one speaker output with the EQ built in | Done, confirmed on the laptop |
| Bluetooth | `bluetooth` | Patched ACPI table (removes `SSDC`) loaded from the boot image | Check confirmed on the laptop. Install written; on the laptop it should report "already in place" (to confirm) |
| Sleep | `sleep` | Deep sleep (S3) plus the `lt_lpss_restore` module, so keyboard, trackpad and Bluetooth work after wake; battery log | Done, confirmed on the laptop. Overnight 2026-12-13: 8 h 30 min, 120 mAh, 0.12 W, 92% to 89% (light sleep drew about 4 W) |
| Printers | `printers` | CUPS, discovery, USB printers, KDE Printers page, firewall rule if UFW blocks mDNS, default printer | Done, confirmed on the laptop |
| Window | `lt-macbook81` | Tauri window: table with a row button per module, details panel, check before acting | Done, confirmed on the laptop |

## Open work

| Item | Notes | Next step |
| --- | --- | --- |
| Hibernation | Kernel 7.3.8 never writes the image: `test_resume` shows "Creating image" then "restored" with no write; a real hibernate hangs with the laptop on | Optional: same test on the LTS 6.18 kernel |
| Sleep then hibernate | Goal: lid and power key sleep, hibernate after 15 min (choice in 5 min steps) | Needs working hibernation |
| Audio after sleep for other users | The laptop re-heals the codec with its own `mb81-resume-recover.service`; `ltmb install audio` does not ship that yet | Add to the audio module |
| Repo cleanup | `target/` 1.3 GB build output; `_to_delete/` holds `backup/`, the old `audio.rs` and old packages: delete it | Before sharing |
| Sharing | Work stays offline until the project is done | After cleanup and docs |

## Bug log

| Date | Module | Bug | Fix |
| --- | --- | --- | --- |
| 2026-12-12 | keyboard | Two backups in the same second overwrote each other | Backups get `-2`, `-3` |
| 2026-12-12 | keyboard | Install said "changes were made" with no step saying what | Prints "recorded the install in manifest.json" |
| 2026-12-13 | audio | No sound after kernel updates: DKMS had not rebuilt | `ltmb hook audio` after every kernel update, offline kernel source cache |
| 2026-12-13 | audio | Speaker sink at 50% and ALSA Master at 63% made it quiet | Install sets both to 100% |
| 2026-12-13 | sleep | Copy-mode uninstall left the module source folder | DKMS entry recorded in copy mode too |
| 2026-12-13 | printers | A CUPS temporary queue counted as a printer, so no default was set | Set-up printers from `lpstat -v`; discovered ones listed apart |
| 2026-12-13 | printers | Said "UFW blocks discovery"; stock UFW allows mDNS | Firewall row only fails when mDNS is really blocked |
| 2026-12-13 | printers | A stopped print service read as "no printers set up" | Warning with the command to start it |
| 2026-12-13 | cpu | Failed `systemctl daemon-reload` on uninstall was silent | Warning |
| 2026-12-13 | cpu | Old script files that could not be removed were reported as removed | Warning naming them |

## Verification

Fake root tests run with `cargo test`; laptop columns are runs on the MacBook8,1 (CachyOS, kernels 7.3.8 and 6.18.67-lts).

| Module | Check | Install on fake root | Install twice changes nothing | Uninstall restores | Laptop install | Survives kernel update |
| --- | --- | --- | --- | --- | --- | --- |
| keyboard | OK | OK | OK (test) | OK (test) | OK | OK (hook) |
| cpu | OK | OK | Not tested | OK (test) | OK | Not affected |
| camera | OK | OK | Not tested | OK (test) | Not run (earlier install kept) | DKMS |
| audio | OK | OK | Not tested | OK (test) | OK | OK (hook, LTS rebuilt from scratch) |
| bluetooth | OK | OK | Not tested | OK (test) | To confirm | Boot image hook |
| sleep | OK | OK | Not tested | OK (test) | OK (both kernels built) | DKMS |
| printers | OK | OK | OK (test, nsswitch) | OK (test) | OK | Not affected |

## How to verify a change

```fish
cargo test --workspace; and cargo clippy --workspace --all-targets -- -D warnings; and cargo fmt --check
python3 tools/check-doc-links.py README.md docs
shellcheck assets/sleep/lt-macbook81-battery
```
