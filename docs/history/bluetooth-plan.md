# Plan: Bluetooth module

Status: **draft for review** · 2026-12-13 · Follows [audio-plan.md](audio-plan.md)

## How it works today (found on the laptop)

The Bluetooth chip (Broadcom, on the serial line UART `0000:00:15.5`) only works when Linux's `hci_bcm` driver can attach to that serial line. Apple's ACPI table (DSDT) declares an extra device there, `SSDC` (`apple-uart-ssdc`, 1 250 000 baud), which blocks it. The fix is a patched DSDT without that one device:

| Part | Where |
| --- | --- |
| Original and patched table | `/etc/macbook81/acpi/dsdt.orig.dsl`, `dsdt.dsl`, `dsdt.aml`. Only change: `Device (SSDC)` removed, OEM revision 0x00080001 to 0x00080002 |
| Boot hook | `/etc/initcpio/install/macbook81-acpi`: puts `dsdt.aml` in the early part of every boot image (`add_file_early`) |
| Enabled by | `/etc/mkinitcpio.conf.d/macbook81_acpi.conf`: `HOOKS+=(macbook81-acpi)` |

Confirmed 2026-12-13: the kernel log shows "ACPI: Table Upgrade: override [DSDT-APPLE - MacBook]" with revision 00080002, `hci0` sits on `serial0-0` of that UART, `bluetooth.service` is enabled, `acpica` is installed.

Because every boot image gets the table, the fix already survives kernel updates. The open risks are different from audio:

1. A boot image built without the hook (hook file or setting removed) silently drops Bluetooth.
2. A firmware update that changes Apple's table: the old patched table would still replace it. Unlikely on this 2015 model, but the check should notice it.
3. Other MacBooks have no install path.

## Steps

| # | Step | Done when |
| --- | --- | --- |
| B1 | **Check** (read only). Bluetooth controller present on the UART; patched table active (the running table has no `SSDC`; with root, also its revision); boot hook and setting in place, its table file present; `bluetooth.service` enabled. Your current files show as "installed outside this app", OK when all is fine | `ltmb check` shows a Bluetooth section, all OK on the laptop |
| B2 | **Install and uninstall** for other MacBooks. Reads that machine's own table, decompiles it with `iasl`, removes only `Device (SSDC)`, raises the revision, compiles it again and checks the result (compiles cleanly, `SSDC` gone, nothing else changed). Installs the table, hook and setting under LT names, rebuilds the boot images; Bluetooth works after a reboot. An existing fix like yours is kept, never replaced. Uninstall removes only what install added | Fake root tests; on the laptop install says "already in place" |
| B3 | **Window.** Row "Bluetooth" with the check, install and uninstall | Shows OK on the laptop |

Building the table from each machine's own copy is safer than shipping yours: it stays right if firmware versions differ.

**Safety for B2:** a broken ACPI table can stop a machine from booting, and both kernels get the same table. So install refuses unless the compiled table passes every check, keeps a copy of the original table, and the preview says how to undo it from the boot menu if needed (Limine snapshot entry, or boot with the hook removed). It is never installed automatically.

## Question

Your files use the names `macbook81-acpi` and `/etc/macbook81`. B1 accepts them as they are. Should B2 also offer to move them to the LT names (`lt-macbook81-acpi`, `/etc/lt-macbook81/acpi`) so uninstall can manage them, or leave them alone? I suggest leaving them alone: they work, and renaming a boot hook has risk for no gain.

## Progress

| # | State | Notes |
| --- | --- | --- |
| B1 | Done 2026-12-13 | Confirmed on the laptop: 4 Bluetooth lines OK, revision 0x00080002, hook macbook81-acpi recognised as installed outside this app. Luis: leave his files as they are |
| B2 | Written 2026-12-13 | `ltmb install bluetooth` / `uninstall bluetooth`. Patches the decompiled table in Rust (removes only `Device (SSDC)`, raises the revision, refuses anything unexpected); on the laptop's own table the result is identical to the hand-made `dsdt.dsl`. Compiles with `iasl`, checks the result, then writes `/etc/lt-macbook81/acpi`, hook `lt-macbook81-acpi`, rebuilds boot images. On the laptop it reports "already in place" |
| B3 | Written 2026-12-13 | "Bluetooth" row in the window with a Checks table |
