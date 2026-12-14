# Printers plan (LT Macbook 8.1)

Status 2026-12-13: written (components/printers.rs, `ltmb install|uninstall printers`, window row), pkgrel 9, 89 tests. Name lookup is left alone where .local names already resolve. The only printer becomes the default (Luis: yes). Nothing is tied to one printer model.

## Goal

Luis: "an easy way to add printers, default CachyOS needs you to install and configure many things".
One install that makes network (Wi-Fi, cable) and USB printers show up and print without
hunting for packages, plus a check that says what is missing.

## State on the laptop (2026-12-13)

| Item | Value | Meaning |
|---|---|---|
| cups 2.4.21, cups-filters 2.0.1, ghostscript | installed | Print system present. |
| cups.socket, cups.service | enabled | Print system starts. |
| avahi 0.9rc5, avahi-daemon | installed, enabled | Network printer discovery service present. |
| nss-mdns | installed, but not in `/etc/nsswitch.conf` | `hosts:` line has no `mdns_minimal`, so `*.local` printer names only resolve if systemd-resolved does mDNS. |
| systemd-resolved | enabled | May also do mDNS; must not fight with avahi. |
| UFW firewall | active, default deny incoming, only KDE Connect allowed | Printer announcements (mDNS, UDP 5353) are blocked, so new network printers do not appear. |
| ipp-usb | not installed | Modern USB printers (driverless over USB) are not found. |
| print-manager | not installed | KDE System Settings has no Printers page; only system-config-printer. |
| cups-browsed | not installed | Not needed: CUPS 2.4 shows network printers as temporary queues by itself. |
| gutenprint, foomatic-db, cups-pdf | installed | Drivers for older printers, PDF printer. |
| Printers | Brother_DCP-9020CDW at ipp://BRN30055CEB9336.local:631/ipp/print, no default | Set up by hand; no default printer. |

## Design

`ltmb check` Printers section (read-only):
- print system: cups socket or service enabled and running;
- discovery: avahi-daemon enabled, `mdns_minimal [NOTFOUND=return]` in the `hosts:` line,
  firewall allows mDNS when UFW is active, systemd-resolved not also doing mDNS;
- USB: ipp-usb installed;
- settings page: print-manager installed (KDE);
- printers: each queue with its state; Warning when there is no default printer.

`ltmb install printers`:
1. `pacman -S --needed --noconfirm cups cups-filters ghostscript avahi nss-mdns ipp-usb print-manager`
   (needs internet; nothing is removed).
2. Enable `cups.socket` and `avahi-daemon.service`.
3. `/etc/nsswitch.conf`: add `mdns_minimal [NOTFOUND=return]` before `resolve` on the `hosts:` line
   (backup kept, recorded in the manifest).
4. systemd-resolved: `MulticastDNS=no` in `/etc/systemd/resolved.conf.d/lt-macbook81-printers.conf`
   only if it is on, so avahi alone answers mDNS.
5. UFW active: allow incoming mDNS (UDP 5353 from the local network), tagged `lt-macbook81`.
6. Optional: set the only printer as default when exactly one exists.

`ltmb uninstall printers` removes the nsswitch line, the resolved drop-in and the firewall rule.
Packages stay (other programs may use them); it says so.

Window row "Printers" (icon printer) with a Checks table and the list of printers.

## Open questions for Luis

- Does printing to the Brother work today?
- Should install also set a default printer when there is exactly one?
