# Sleep and hibernation plan (LT Macbook 8.1)

Status 2026-12-13: cause found, deep sleep works with the restore module (manual test). Nothing installed by the app yet.

## Problem

Closing the lid, sleeping or hibernating drains the battery (Luis, 2026-12-13).

## State on the laptop (2026-12-13)

| Item | Value | Meaning |
|---|---|---|
| `/sys/power/mem_sleep` | `[s2idle] deep` | Sleep uses s2idle. Deep (S3) is offered but unused. |
| Kernel command line | `mem_sleep_default=s2idle` + DesignWare DMA `initcall_blacklist` | s2idle is forced at boot. The blacklist is the keyboard fix. |
| `/sys/power/disk` | `[platform] shutdown reboot suspend test_resume` | Kernel side of hibernation is available. |
| Swap | zram 7.6G (prio 100) + `/swap/swapfile` 10G (prio 10) | The old helper did run: the disk swapfile exists. |
| `/etc/systemd/sleep.conf.d/70-macbook81-hibernate.conf` | `HibernateMode=shutdown` (from the old helper) | Hibernation should power off fully. |
| No `resume=` on the command line | relies on systemd's HibernateLocation EFI variable | Restore depends on systemd finding the image at boot. |
| Lid action (KDE) | no lid entry in powerdevilrc | KDE default: sleep. |
| `ec_no_wakeup` | N | Old EC experiment is off. |
| Battery | `BAT0` (ACPI) and `ADP1` | Use BAT0 `energy_now` for measurements. |

Old measurement (2026-10-23): about 4 W while in s2idle, close to idle-awake power.
Broadwell (Core M) has no useful s2idle low-power state, so s2idle on this machine
is close to "screen off, still running". That alone explains the sleep drain.

## Slices

| Slice | What | Status |
|---|---|---|
| S0 | Read old notes and laptop state | OK |
| S1 | Manual deep sleep tests T1 to T5 | OK (see results) |
| S2 | Overnight battery measurement in deep sleep | OK 2026-12-14: 8 h 30 min, 120 mAh, 0.12 W, 92% to 89% |
| S2b | Hibernation / suspend-then-hibernate | Later, optional |
| S3 | `ltmb check` Sleep section (read-only) | Written 2026-12-13 (components/sleep.rs) |
| S4 | `ltmb install sleep` / `uninstall sleep` | Written 2026-12-13, pkgrel 7, 81 tests |
| S5 | Window row "Sleep" (icon moon, rows per kernel) | Written 2026-12-13 |

### T1 deep sleep (nothing permanent)

`echo deep | sudo tee /sys/power/mem_sleep` switches this boot only; a reboot returns to s2idle.
Then `systemctl suspend`, wait a few minutes, wake with the lid or power button.
Check: wakes at all, screen, keyboard, trackpad, Wi-Fi, sound, Bluetooth.
If it does not wake: hold power for 10 s (unsaved work is lost, nothing else changes).
If it wakes OK: repeat for 30+ minutes with BAT0 `energy_now` read before and after.

### T2 hibernation

Look at earlier attempts in the journal first. Then `systemctl hibernate` with work saved.
Expect: full power off, then same session back after pressing power.

### S4 options (decided after the tests)

- Deep works: replace `mem_sleep_default=s2idle` with `deep` in the Limine command line
  (keep the blacklist), plus a systemd-sleep hook to reload any driver that breaks on resume.
- Hibernation works: suspend-then-hibernate with a delay (for example 2 h), lid set to it.
- Deep fails: keep s2idle, reduce drain (wake sources, runtime power), and use
  suspend-then-hibernate so a closed lid powers off after the delay.

Every change keeps a backup and is listed in the manifest, like the other modules.

## Test results (2026-12-13)

| Test | What | Result |
|---|---|---|
| T1 | `systemctl suspend` with mem_sleep deep | S3 entered and resumed; keyboard, trackpad, Bluetooth dead. Power key did not wake, lid did. |
| T2 | Unload and reload applespi, spi_pxa2xx, hci_uart, 8250_lpss around sleep | Did not help: applespi "SPI transfer timed out" (-110). |
| T3 | `tools/lpss-sleep-test.py --fix-now` on a dead keyboard | Writing SPI 00:15.4 BAR0+0x800=0x80190005, 0x804=0x3, 0x818=0x3 revived keyboard and trackpad without reboot. Cause confirmed. |
| T3b | Same on a healthy machine | Healthy UART 00:15.5 (8086:9ce3): 0x800=0x80190031, 0x804=0x3. Unloading hci_uart and 8250_lpss by hand kills Bluetooth until reboot. |
| T5 | Module `lt_lpss_restore` loaded, deep sleep 7 min, clean boot | Everything works after wake: keyboard, trackpad, Bluetooth (mouse reconnected), sound. Both controllers logged "LPSS private context restored". |

Cause: deep sleep wipes the LPSS private registers (clock and reset) of the SPI
(keyboard, trackpad) and UART (Bluetooth) controllers; firmware and drivers do not
restore them. Found by jankowskirobert/macbook8-1-spi-resume; our module
`assets/sleep/lpss-restore/` adds the UART.

## S3 and S4 design (proposed)

`ltmb check` Sleep section:
- Sleep mode in use (`/sys/power/mem_sleep`): deep is OK, s2idle is Warning (drains about 4 W).
- `lt_lpss_restore` built for every installed kernel (DKMS) and loaded.
- Lid action and the old `70-macbook81-hibernate.conf` reported as information.

`ltmb install sleep`:
1. Copy the module source to `/usr/src/lt-lpss-restore-0.1.0`, `dkms add` and build for every kernel
   (same compiler choice as audio: Clang/LLVM for 7.x, GCC for LTS). DKMS rebuilds it on kernel updates.
2. `/etc/modules-load.d/lt-macbook81-sleep.conf` loads it at boot.
3. `/etc/systemd/sleep.conf.d/lt-macbook81-sleep.conf` with `[Sleep] MemorySleepMode=deep`.
   This makes systemd use deep sleep without touching the Limine command line
   (`mem_sleep_default=s2idle` stays as a harmless default; only systemd's choice changes).
4. Record everything in the manifest; `ltmb uninstall sleep` removes it and sleep falls back to s2idle.

Not in scope now: power key wake from deep sleep (lid works), hibernation.

Note for other MacBook8,1 users: sound after deep sleep needs a speaker re-heal (on the owner laptop: mb81-resume-recover.service from the old audio install). `ltmb install audio` does not add it yet.
