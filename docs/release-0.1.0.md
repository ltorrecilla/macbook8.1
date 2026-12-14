# LT Macbook 8.1 0.1.0

First public release. An app that makes CachyOS work well on the 12-inch MacBook (Early 2015, `MacBook8,1`): pick the fixes in a window, see what will change, apply them with your admin password, and keep them working after kernel updates.

## What it fixes

- **Keyboard and trackpad:** keeps the built-in keyboard and trackpad working after every kernel update (pacman hook adds the needed boot option for each new kernel).
- **Speakers:** patched CS4208 driver, rebuilt automatically after kernel updates, plus one speaker output with a built-in EQ. The EQ starts from an Apple-style curve (bass lift, tamed mids and harsh highs, +6 dB preamp) and was then fine-tuned by ear on a MacBook8,1. It is an approximation, not Apple's own tuning.
- **Bluetooth:** builds a patched ACPI table from your own machine's table, so the Bluetooth controller is found.
- **Sleep:** real deep sleep. A small kernel module restores the keyboard, trackpad and Bluetooth controllers on wake; the lid or the power key wakes the laptop. Measured: about 0.12 W while closed (roughly 3% battery per night), against about 4 W with the default light sleep. `ltmb sleep-log` shows the battery used by every sleep.
- **CPU limit:** optional cap at 1300, 1600 or 2000 MHz to keep it cooler.
- **Camera:** FaceTime HD driver and firmware.
- **Printers:** print service, network printer discovery, USB printers and the KDE Printers page in one step.

Every change is recorded, files are backed up before they are edited, and uninstall removes only what the app added.

## Requirements

- MacBook8,1 (the app checks and refuses other models)
- An external keyboard and mouse for the first steps, connected through a USB-C dongle or hub: the built-in keyboard and trackpad only work once the keyboard fix is installed
- CachyOS with the Limine boot loader
- Headers for every installed kernel (`linux-cachyos-headers`, `linux-cachyos-lts-headers`)

## Install

```fish
git clone https://github.com/ltorrecilla/macbook8.1
cd macbook8.1/packaging; and makepkg -si
```

Or install the attached `lt-macbook81-0.1.0-12-x86_64.pkg.tar.zst` with `sudo pacman -U`. Then open **LT Macbook 8.1** from the app menu, or use `ltmb check` and `sudo ltmb install <module>` in a terminal. See the [README](../README.md) for all commands.

## Known limits

- Hibernation does not work yet (the kernel never writes the image on this model), so there is no sleep-then-hibernate.
- Sound after deep sleep may need the codec re-heal service that is not part of the app yet.
- Tested on one MacBook8,1 with kernels 7.3.8 (Clang) and 6.18 LTS (GCC).

## Credits

Speaker driver from omnidecker/macbook8.1-speaker-driver, building on davidjo's snd_hda_macbookpro and leifliddy's macbook12-audio-driver (GPL-2.0-or-later). Sleep restore module based on jankowskirobert/macbook8-1-spi-resume (GPL-2.0). Icons: Lucide (ISC). The app itself is MIT licensed.
