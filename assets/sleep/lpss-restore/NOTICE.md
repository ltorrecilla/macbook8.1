# lt_lpss_restore

Restores the Intel LPSS private registers (BAR0 + 0x800) of the keyboard and
trackpad SPI controller and the Bluetooth UART after deep sleep (S3) on the
MacBook8,1. The firmware does not restore them, so without this the keyboard,
trackpad and Bluetooth are dead after waking.

Based on `lpss_ctx_restore` from
https://github.com/jankowskirobert/macbook8-1-spi-resume (source file marked
SPDX GPL-2.0). LT Macbook 8.1 adds the UART (Bluetooth) controllers and
renames the module. This module stays under GPL-2.0.
