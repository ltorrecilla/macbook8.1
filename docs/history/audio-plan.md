# Plan: audio module

Status: **in progress** (EQ retune, A1 to A5 done; A4 to check in the window) · 2026-12-13 · Follows [cpu-camera-plan.md](cpu-camera-plan.md) (keyboard, CPU and camera done)

## Goal (Luis, 2026-12-13)

The app installs the **full** speaker setup in one go: the patched driver, the speaker sink and the EQ sink, with the EQ sink as the default output. It must keep working after future CachyOS kernel updates with no manual steps. The current EQ still sounds slightly off, so it gets retuned as part of this work.

## What exists today

| Part | Where | What |
| --- | --- | --- |
| Driver | DKMS `macbook12-audio/0.1`, source `/usr/local/src/macbook81-audio-repair` (copy in `backup/macbook81-audio-details.tar.gz`) | Patched `snd-hda-codec-cs420x`, `snd-hda-codec-generic`, `snd-hda-intel`. Based on thomas-shirley/macbook8.1-speaker-driver with local changes |
| Driver options | `/etc/modprobe.d/mb81-singlecmd.conf` | Load cs420x first; `single_cmd=1 power_save=0` |
| Raw sink | `~/.config/wireplumber/wireplumber.conf.d/51-mb81-rawpcm-speaker.conf` | `MacBook_Speaker_Raw`, 4 channel output on `hw:1,2` (CS4208 Speaker) |
| EQ sink | `~/.config/pipewire/pipewire.conf.d/51-macbook81-speaker.conf` (tuned 17 Oct; older copies `.before-*`) | "MacBook Speaker (EQ)" filter chain that feeds the raw sink |
| Repair | `backup/scripts/repair-audio.py --repair` | Rebuilds the driver per kernel with the right compiler, then boot images |

What happened on 2026-12-13: no sound, because DKMS had not rebuilt the driver for the new kernels (7.3.8, LTS 6.18.67). `repair-audio.py --repair` rebuilt it for both and sound came back. Two lessons:

1. Nothing rebuilt the driver automatically. A pacman hook must do it, with the right compiler per kernel (GCC for LTS, Clang/LLVM for 7.x).
2. The build downloads kernel source from kernel.org every time. Offline updates fail.

## Steps

| # | Step | Done when |
| --- | --- | --- |
| A1 | **Check** (read only). Codec present; driver built for **every** installed kernel and matching it; driver options in place; patched modules loaded; raw sink and EQ sink exist; Warning if the EQ sink is not the default output | `ltmb check` on the laptop shows the real state, with a fix for each Warning or Error |
| A2 | **Survive kernel updates.** `ltmb hook audio` in the pacman hook (like keyboard). Picks the compiler from the kernel config. Downloads the kernel source once per version, checks it against kernel.org's sha256 list, and caches it in `/var/cache/lt-macbook81/` so rebuilds work offline. Rebuilds, checks module versions, regenerates boot images. Clear Error with the fix if a source is missing and there is no network | A kernel update (or a forced test with the LTS kernel) leaves working sound with no manual steps |
| A3 | **Full install and uninstall.** Ships a pinned copy of the driver source (your working copy, with credit to upstream) and installs: DKMS driver, driver options, raw sink and EQ sink as **system wide** configs in `/etc/pipewire` and `/etc/wireplumber`, with the EQ sink ranked first so it is the default output. Takes over your current install: moves your `~/.config` audio files to a dated backup folder (shown in the preview first) so there is one copy of each sink. Uninstall removes it all through DKMS and restores the stock drivers | Fake root tests; on the laptop, install gives sound through "MacBook Speaker (EQ)" after a reboot |
| A4 | **Window.** Row "Speakers" with the driver per kernel table, and a choice: EQ (default) or Raw | Picking Raw or EQ in the window changes the default output |
| A5 | **EQ retune.** Start from your 17 Oct tuning. Short listening rounds: I change one band at a time, you compare A/B with test tracks you know. The result becomes the shipped EQ | You say it sounds right |

The resume and jack switch helpers in `backup/` are not part of this plan; they come back only if sound fails after sleep or with headphones.

## Questions

1. EQ retune (A5) can happen any time, even before A1 to A4, because it is only a config file. Do you want to start with it, or with the driver steps?
2. If a kernel update arrives with no network and no cached source, the hook reports an Error with the fix ("connect and run `ltmb hook audio`"). OK?

## Progress

| # | State | Notes |
| --- | --- | --- |
| A5 | Done 2026-12-13 | Your 17 Oct EQ had every band at 0 dB. Test D (Apple curve, +6 dB preamp) chosen and written to `~/.config/pipewire/pipewire.conf.d/51-macbook81-speaker.conf` (old file kept as `.before-lt-eq-d`, test sinks renamed `.conf.off`). Raw sink was at 50% and ALSA Master at 63%: both now 100%, the installer will set them |
| A1 | Done 2026-12-13 | Confirmed on the laptop: 6 Audio rows, the LTS row showed the missing build.  `ltmb check` has an Audio section: driver per kernel, driver options, raw sink, EQ sink, default output, which driver is loaded |
| A2 | Done 2026-12-13 | Confirmed: after `dkms remove` for LTS, `sudo ltmb hook audio` downloaded and checked linux-6.18.67, built with GCC, rebuilt the boot images. DKMS warns that `CLEAN` in dkms.conf is deprecated: drop it in the A3 source.  `ltmb hook audio [--dry-run]`; package installs `/usr/share/libalpm/hooks/99-lt-macbook81-audio.hook`. Source cache `/var/cache/lt-macbook81/kernel-src`; the build gets a `wget` stand-in that serves only cached files |
| Design change | 2026-12-13 | One output instead of Raw + EQ (Luis): the EQ runs inside the speaker output as WirePlumber filter graphs (max 8 graphs of 511 bytes per ALSA output, so 6 graphs of 2 bands). Tested on the laptop: bands active, "sounds good" |
| A3 | Done 2026-12-13 | Confirmed on the laptop: kept the DKMS registration, moved the two per-user WirePlumber files to the backup folder, wrote the /etc speaker file, Master 100%; all 7 Audio checks OK.  `ltmb install audio` / `uninstall audio`. Ships the working driver source unchanged in `assets/audio/driver` (packaged to `/usr/share/lt-macbook81/audio-driver`), registers it with DKMS if needed (keeps an existing registration), builds for every kernel, writes `/etc/modprobe.d/lt-macbook81-audio.conf` only if options are missing, writes `/etc/wireplumber/wireplumber.conf.d/51-lt-macbook81-speaker.conf`, moves per-user speaker files to `~/.config/lt-macbook81-backup/<time>/`, sets Master 100% and saves it |
| A4 | Written 2026-12-13 | "Speakers" row in the window (icon volume-2): kernel table, Now line, notes; install and uninstall from the window. No EQ/Raw choice any more: one output by design |
| EQ retune 2 | Done 2026-12-13 | Luis: "a bit muffled", then "a bit deep". Tested as an extra graph, then folded into the shipped EQ: 12.8 kHz -14 to -8 dB, 3 kHz -5 to -2 dB, 258 Hz +4 to +1 dB. Luis: "we leave it there" |
