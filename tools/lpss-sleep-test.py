#!/usr/bin/env python3
"""Manual deep sleep test for the MacBook8,1 (LT Macbook 8.1, sleep slice S1).

Deep sleep (S3) wipes the LPSS private registers (BAR0 + 0x800) of the SPI
controller (keyboard, trackpad) and, probably, the UART (Bluetooth). The
firmware does not restore them, so every SPI transfer times out after resume.
Root cause found by github.com/jankowskirobert/macbook8-1-spi-resume.

This test, run as root:
1. unloads the keyboard, trackpad and Bluetooth drivers,
2. saves the private registers of 00:15.4 (SPI) and 00:15.5 (UART),
3. enters deep sleep,
4. on wake, writes the saved values back if they were lost,
5. loads the drivers again.
Nothing is changed permanently. Log: /var/tmp/lt-lpss-sleep-test.log

--fix-now skips the sleep: it only restores lost registers and reloads the
drivers (for a keyboard that is already dead after a deep sleep).
"""
import mmap
import os
import subprocess
import sys
import time

DEVICES = {"0000:00:15.4": "SPI (keyboard, trackpad)", "0000:00:15.5": "UART (Bluetooth)"}
REGS = [0x800, 0x804, 0x808, 0x80C, 0x818]  # clock, resets, general, sw ltr, cs ctrl
UNLOAD = ["applespi", "spi_pxa2xx_pci", "spi_pxa2xx_platform", "hci_uart", "8250_lpss"]
LOAD = ["8250_lpss", "hci_uart", "spi_pxa2xx_pci", "spi_pxa2xx_platform", "applespi"]
LOG = "/var/tmp/lt-lpss-sleep-test.log"
# Healthy SPI values on a MacBook8,1 (jankowskirobert/macbook8-1-spi-resume).
KNOWN_GOOD = {"0000:00:15.4": [0x80190005, 0x3, 0x0, 0x0, 0x3]}


def log(msg):
    line = f"{time.strftime('%H:%M:%S')} {msg}"
    print(line, flush=True)
    with open(LOG, "a") as f:
        f.write(line + "\n")


def sysfs(dev, name):
    with open(f"/sys/bus/pci/devices/{dev}/{name}") as f:
        return f.read().strip()


def open_regs(dev):
    fd = os.open(f"/sys/bus/pci/devices/{dev}/resource0", os.O_RDWR | os.O_SYNC)
    m = mmap.mmap(fd, 4096, mmap.MAP_SHARED, mmap.PROT_READ | mmap.PROT_WRITE)
    os.close(fd)
    return m, memoryview(m).cast("I")


def read(words):
    return [words[r // 4] for r in REGS]


def fmt(vals):
    return " ".join(f"{r:#x}={v:#010x}" for r, v in zip(REGS, vals))


def battery():
    try:
        with open("/sys/class/power_supply/BAT0/charge_now") as f:
            return f.read().strip()
    except OSError:
        return "?"


def usable(vals):
    return vals[0] not in (0, 0xFFFFFFFF) and vals[0] & 1 and vals[1] & 3 == 3


def restore(dev, words, good):
    now = read(words)
    log(f"{dev} now:      {fmt(now)}")
    if usable(now):
        log(f"{dev} kept its state")
        return
    if good is None:
        log(f"{dev} lost its state, no good values known, not restoring")
        return
    words[0x804 // 4] = good[1]
    time.sleep(0.001)
    for r, v in zip(REGS, good):
        if r != 0x804:
            words[r // 4] = v
    log(f"{dev} restored: {fmt(read(words))}")


def main():
    if os.geteuid() != 0:
        sys.exit("Error: run with sudo.")
    fix_now = "--fix-now" in sys.argv[1:]
    log(f"=== start{' (fix-now)' if fix_now else ''}, battery charge_now {battery()} uAh")
    # The kernel refuses to map registers a driver holds (EINVAL), so the
    # drivers go first.
    subprocess.run(["modprobe", "-r", "-a", *UNLOAD], check=False)
    maps, good = {}, {}
    for dev, what in DEVICES.items():
        log(f"{dev} {what}: id {sysfs(dev, 'vendor')}:{sysfs(dev, 'device')}")
        with open(f"/sys/bus/pci/devices/{dev}/power/control", "w") as f:
            f.write("on")
        maps[dev] = open_regs(dev)
        vals = read(maps[dev][1])
        log(f"{dev} before:   {fmt(vals)}")
        good[dev] = vals if usable(vals) else KNOWN_GOOD.get(dev)
    if not fix_now:
        with open("/sys/power/mem_sleep", "w") as f:
            f.write("deep")
        log("entering deep sleep")
        with open("/sys/power/state", "w") as f:
            f.write("mem")
        log(f"woke up, battery charge_now {battery()} uAh")
    for dev, (m, words) in maps.items():
        restore(dev, words, good[dev])
    for m, words in maps.values():
        words.release()
        m.close()
    subprocess.run(["modprobe", "-a", *LOAD], check=False)
    log("drivers loaded again; try the keyboard")


if __name__ == "__main__":
    main()
