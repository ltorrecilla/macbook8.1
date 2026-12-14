# Speaker driver source

`driver/` is the MacBook8,1 speaker driver (DKMS package `macbook12-audio/0.1`),
copied unchanged on 2026-12-13 from the copy that works on the author's laptop
(`/usr/local/src/macbook81-audio-repair`, git remote
https://github.com/omnidecker/macbook8.1-speaker-driver).

It builds patched versions of three Linux sound modules (`snd-hda-codec-cs420x`,
`snd-hda-codec-generic`, `snd-hda-intel`). The C sources are derived from the
Linux kernel and are licensed GPL-2.0-or-later (see the SPDX lines in each file),
not under this repository's MIT license. The project builds on davidjo's
snd_hda_macbookpro and leifliddy's macbook12-audio-driver.

The build needs `python3`, `make`, a compiler matching the kernel (GCC or
Clang + lld) and the kernel source from kernel.org, which `ltmb` downloads,
checks and caches.
