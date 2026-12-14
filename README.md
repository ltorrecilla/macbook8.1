<p align="center">
  <img src="img/logo.svg" alt="LT Macbook 8.1 logo" width="96" height="96">
</p>

<h1 align="center">LT Macbook 8.1</h1>

<p align="center">
  <a href="https://github.com/ltorrecilla/macbook8.1/releases/download/v0.1.0/lt-macbook81-0.1.0-12-x86_64.pkg.tar.zst"><img src="https://img.shields.io/badge/Download-0.1.0-6366f1?style=for-the-badge" alt="Download LT Macbook 8.1 0.1.0 (pacman package)"></a>
  <br>
  <sub><a href="https://github.com/ltorrecilla/macbook8.1/releases">All releases</a></sub>
</p>

Fixes for CachyOS on the 12-inch MacBook (Early 2015, MacBook8,1), in one app. Pick the fixes in a window, see what would change, apply them with your admin password, and keep them working across kernel updates. Personal project.

<p align="center">
  <img src="img/screenshot.png" alt="The LT Macbook 8.1 window: one row per fix with its status, details of the selected fix on the right" width="800">
</p>

## What it fixes

| Module | Without it | With it |
| --- | --- | --- |
| Keyboard and trackpad | Dead after some kernel updates | A pacman hook adds the boot option for every new kernel |
| Speakers | No sound, or quiet and harsh | Patched driver rebuilt after every kernel update, one speaker output with a built-in EQ: an Apple-style curve (bass lift, tamed mids and harsh highs), then fine-tuned by ear on a MacBook8,1 |
| Bluetooth | No controller | Patched ACPI table in every boot image |
| Sleep | Light sleep drains the battery; deep sleep kills keyboard, trackpad and Bluetooth | Deep sleep with a small module that restores them on wake; battery use per sleep in `ltmb sleep-log` |
| CPU limit | Runs hot | Top speed capped at 1300, 1600 or 2000 MHz |
| Camera | No FaceTime HD camera | Driver (DKMS) and firmware |
| Printers | Many packages and settings to find by hand | Print service, network discovery, USB printers and the KDE Printers page |

### Battery with the lid closed

Measured overnight on a MacBook8,1 with the Sleep fix installed (`ltmb sleep-log`):

| Sleep mode | Lid closed | Battery used | Average power | Battery level |
| --- | --- | --- | --- | --- |
| Deep sleep (with this app) | 8 h 30 min | 120 mAh | 0.12 W | 92% to 89% |
| Light sleep (CachyOS default) | | | about 4 W | |

About 3% per night, so a full battery lasts roughly 11 days closed. In light sleep the 39.7 Wh battery would be empty in about 10 hours. Keyboard, trackpad and Bluetooth work after waking (lid or power key).

Status, open work and test results: [tracker](docs/tracker.md). Hibernation does not work yet.

## Install

**You need an external keyboard and mouse first.** On a fresh CachyOS install the built-in keyboard and trackpad do not work until the keyboard fix is installed. The MacBook has a single USB-C port, so connect them through a USB-C dongle or hub (USB or a wireless receiver).

Needs a MacBook8,1 with CachyOS and the Limine boot loader, and the headers of every installed kernel (`linux-cachyos-headers`, `linux-cachyos-lts-headers`).

**Easiest:** download [lt-macbook81-0.1.0-12-x86_64.pkg.tar.zst](https://github.com/ltorrecilla/macbook8.1/releases/download/v0.1.0/lt-macbook81-0.1.0-12-x86_64.pkg.tar.zst) (or the newest from [Releases](https://github.com/ltorrecilla/macbook8.1/releases)) and install it:

```fish
sudo pacman -U ~/Downloads/lt-macbook81-*-x86_64.pkg.tar.zst
```

**Or build it yourself** from a clone of this repository (needs Rust: `sudo pacman -S rust`):

```fish
cd packaging; and makepkg -si
```

This installs the window (**LT Macbook 8.1** in the app menu, or `lt-macbook81`), the `ltmb` command, the polkit policy and the hooks. Nothing is changed on the system until you install a module.

## Use

Open **LT Macbook 8.1**. Each row shows a module with its status; **Install** on the row installs that one, or tick several and use **Install selected**. A dialog shows what will change before anything happens, and a results dialog shows each step.

The same from a terminal:

```bash
ltmb check                                # read-only report
sudo ltmb install keyboard                # add missing names, install the pacman hook
sudo ltmb uninstall keyboard              # remove the hook (names stay, harmless)
sudo ltmb uninstall keyboard --remove-names   # also remove the names this tool added
sudo ltmb install cpu --mhz 1600          # limit the CPU at every startup (1300, 1600, 2000)
sudo ltmb uninstall cpu                   # remove the limit, previous top speed comes back
sudo ltmb install camera                  # FaceTime HD driver and firmware (needs internet)
sudo ltmb uninstall camera                # remove what install camera added
sudo ltmb install audio                   # speaker driver, options, one speaker output with EQ
sudo ltmb uninstall audio                 # remove what install audio added
sudo ltmb install bluetooth               # patched ACPI table for Bluetooth (keeps an existing fix)
sudo ltmb uninstall bluetooth             # remove what install bluetooth added
sudo ltmb install sleep                   # deep sleep + restore module (keyboard, trackpad, Bluetooth on wake)
sudo ltmb uninstall sleep                 # back to light sleep (s2idle)
ltmb sleep-log                            # every sleep with its length and battery drain
sudo ltmb install printers                # printers page, USB printers, network discovery, firewall
sudo ltmb uninstall printers              # undo the settings (packages and printers stay)
sudo ltmb hook audio --dry-run            # show what the speaker driver rebuild would do
sudo ltmb hook audio                      # build the speaker driver for kernels that lack it
```

What was installed is recorded in `/var/lib/lt-macbook81/manifest.json`, so uninstall removes only what this app added. Files it edits are backed up first.

## Kernel updates

Once the modules are installed, pacman runs `ltmb hook keyboard` and `ltmb hook audio` after every kernel or headers install. DKMS rebuilds the camera and sleep modules. If something cannot be done (missing headers, no internet for a first kernel source download), pacman shows an Error with the fix and nothing is changed.

## Remove

Uninstall each module from the window or with `sudo ltmb uninstall <module>`, then `sudo pacman -R lt-macbook81`. Removing the package uninstalls the keyboard hook first.

## Development

```fish
cargo test --workspace; and cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p ltmb; and sudo install -Dm755 target/release/ltmb /usr/bin/ltmb
cargo build --release -p lt-app; and ./target/release/lt-macbook81
```

`LT_MACBOOK81_ROOT=<folder>` points the window at a copy of the system files instead of the real one. `ltmb --root <folder>` does the same for the command line.

- [Architecture](docs/architecture.md)
- [Tracker](docs/tracker.md)
- [Coding guidelines](docs/guidelines/app-refactoring-guidelines.md), [design guide](docs/guidelines/design-guide.md)

## Credits and licences

The app is MIT licensed ([LICENSE](LICENSE)). The speaker driver is GPL-2.0-or-later, from omnidecker/macbook8.1-speaker-driver, building on davidjo's snd_hda_macbookpro and leifliddy's macbook12-audio-driver ([NOTICE](assets/audio/NOTICE.md)). The sleep restore module is GPL-2.0, based on jankowskirobert/macbook8-1-spi-resume ([NOTICE](assets/sleep/lpss-restore/NOTICE.md)). Icons: [Lucide](https://lucide.dev) (ISC).
