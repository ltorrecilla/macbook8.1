//! LT Macbook 8.1 core library.
//!
//! Read-only checks and the fixes behind them. Every file access goes through
//! [`system::System`], so tests run against a fixture folder instead of `/`.

pub mod components;
pub mod kernels;
pub mod manifest;
pub mod overview;
pub mod preflight;
pub mod status;
pub mod system;

use status::Report;
use system::System;

/// Run every read-only check: preflight first, then each component.
pub fn check_all(sys: &System) -> Report {
    let mut report = Report::default();
    report.extend(preflight::check(sys));
    report.extend(components::keyboard::check(sys));
    report.extend(components::cpu::check(sys));
    report.extend(components::camera::check(sys));
    report.extend(components::audio::check(sys));
    report.extend(components::bluetooth::check(sys));
    report.extend(components::sleep::check(sys));
    report.extend(components::printers::check(sys));
    report
}

#[cfg(test)]
pub(crate) mod testutil;
