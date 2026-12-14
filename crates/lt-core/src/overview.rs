//! Read-only overview for the window: preflight plus one view per component.
//!
//! Same checks as `ltmb check`, grouped so the window can show a components
//! table and a details panel without parsing messages.

use serde::Serialize;

use crate::components::{audio, bluetooth, camera, cpu, keyboard, printers, sleep};
use crate::manifest::Manifest;
use crate::preflight;
use crate::status::{Finding, Status};
use crate::system::System;

#[derive(Debug, Clone, Serialize)]
pub struct Overview {
    /// False when a preflight check failed; nothing can be installed then.
    pub supported: bool,
    pub preflight: Vec<Finding>,
    pub components: Vec<ComponentView>,
}

/// One row of the components table and its details panel.
#[derive(Debug, Clone, Serialize)]
pub struct ComponentView {
    pub id: &'static str,
    pub name: &'static str,
    /// One sentence: what the fix does.
    pub description: &'static str,
    /// Lucide icon name for the row.
    pub icon: &'static str,
    /// True when the module is installed (its files are in place).
    pub installed: bool,
    /// False while the app can only check this component, not install it.
    pub installable: bool,
    /// Worst status of everything below.
    pub status: Status,
    /// The reason behind `status`, for the table's Details column.
    pub summary: String,
    /// Heading of the `updates` line, for example "Automatic updates".
    pub updates_label: &'static str,
    /// How the fix stays in place (keyboard: the pacman hook; CPU: the service).
    pub updates: Finding,
    /// Heading of the per-item table and of its first column.
    pub rows_label: &'static str,
    pub row_header: &'static str,
    /// Per-item table, for example one row per kernel.
    pub rows: Vec<DetailRow>,
    /// A setting the user picks before installing, for example the CPU limit.
    pub choice: Option<Choice>,
    /// Keyboard: offer "remove added names" in Advanced options.
    pub remove_names_option: bool,
    /// An extra the user may want even when everything is OK (the CPU limit):
    /// the window keeps offering Install until it is installed.
    pub optional: bool,
    /// Problems that affect the whole component; shown as banners.
    pub notes: Vec<Finding>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Choice {
    pub label: &'static str,
    pub options: Vec<ChoiceOption>,
    /// The value in place now, or the suggested one when not installed.
    pub current: u32,
    /// Unit shown after the values, for example "MHz".
    pub unit: &'static str,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChoiceOption {
    pub value: u32,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DetailRow {
    pub label: String,
    pub status: Status,
    pub reason: String,
}

pub fn overview(sys: &System) -> Overview {
    let preflight = preflight::check(sys);
    let supported = !preflight.iter().any(|f| f.status == Status::Error);
    let mut components = Vec::new();
    if supported {
        components.extend(keyboard_view(sys));
        components.extend(cpu_view(sys));
        components.extend(camera_view(sys));
        components.extend(audio_view(sys));
        components.extend(bluetooth_view(sys));
        components.extend(sleep_view(sys));
        components.extend(printers_view(sys));
    }
    Overview {
        supported,
        preflight,
        components,
    }
}

fn keyboard_view(sys: &System) -> Option<ComponentView> {
    let state = keyboard::state(sys)?;
    let rows: Vec<DetailRow> = state
        .kernels
        .iter()
        .map(|k| DetailRow {
            label: if k.running {
                format!("{} (running)", k.version)
            } else {
                k.version.clone()
            },
            status: k.status,
            reason: k.reason.clone(),
        })
        .collect();

    let (status, summary) = worst(
        &state.notes,
        &state.hook,
        &rows,
        format!("Working for {} kernels, updates covered.", rows.len()),
    );

    Some(ComponentView {
        id: "keyboard",
        name: "Keyboard and trackpad",
        description: "Keeps the built-in keyboard and trackpad working, also after kernel updates.",
        icon: "keyboard",
        installed: state.hook_installed,
        installable: true,
        status,
        summary,
        updates_label: "Automatic updates",
        updates: state.hook,
        rows_label: "Kernels",
        row_header: "Kernel",
        rows,
        choice: None,
        remove_names_option: true,
        optional: false,
        notes: state.notes,
    })
}

/// The worst item decides a row's status; its reason becomes the summary.
fn worst(
    notes: &[Finding],
    updates: &Finding,
    rows: &[DetailRow],
    all_ok: String,
) -> (Status, String) {
    let mut items: Vec<(Status, String)> = notes
        .iter()
        .map(|f| (f.status, f.message.clone()))
        .chain(std::iter::once((updates.status, updates.message.clone())))
        .chain(
            rows.iter()
                .map(|r| (r.status, format!("{}: {}", r.label, r.reason))),
        )
        .collect();
    items.sort_by_key(|b| std::cmp::Reverse(b.0));
    match items.into_iter().next() {
        Some((status, reason)) if status != Status::Ok => (status, reason),
        _ => (Status::Ok, all_ok),
    }
}

fn cpu_view(sys: &System) -> Option<ComponentView> {
    let state = cpu::state(sys)?;
    let rows: Vec<DetailRow> = state
        .policies
        .iter()
        .map(|p| DetailRow {
            label: p.name.clone(),
            status: p.status,
            reason: p.reason.clone(),
        })
        .collect();
    let all_ok = match state.limit {
        Some(khz) => format!("Limited to {} MHz at every startup.", khz / 1000),
        None => "Not installed (optional).".to_string(),
    };
    let (status, summary) = worst(&state.notes, &state.service, &rows, all_ok);
    let hw_mhz = (state.hardware_max / 1000) as u32;
    let current = state
        .limit
        .map(|k| (k / 1000) as u32)
        .unwrap_or_else(|| (cpu::resolve_khz(sys, None) / 1000) as u32);
    let mut options: Vec<ChoiceOption> = cpu::PROFILES
        .iter()
        .filter(|(m, _)| *m <= hw_mhz)
        .map(|(m, name)| ChoiceOption {
            value: *m,
            label: format!("{name}, {m} MHz"),
        })
        .collect();
    if !options.iter().any(|o| o.value == current) {
        options.push(ChoiceOption {
            value: current,
            label: format!("Custom, {current} MHz"),
        });
    }
    Some(ComponentView {
        id: "cpu",
        name: "CPU limit",
        description: "Lowers the top speed of the fanless CPU so it runs cooler. A ceiling, not a temperature guarantee.",
        icon: "gauge",
        installed: state.installed,
        installable: true,
        status,
        summary,
        updates_label: "At startup",
        updates: state.service,
        rows_label: "CPU policies",
        row_header: "Policy",
        rows,
        choice: Some(Choice {
            label: "Limit",
            options,
            current,
            unit: "MHz",
        }),
        remove_names_option: false,
        optional: true,
        notes: state.notes,
    })
}

fn camera_view(sys: &System) -> Option<ComponentView> {
    let state = camera::state(sys)?;
    let rows: Vec<DetailRow> = state
        .firmware
        .iter()
        .chain(&state.kernels)
        .map(|r| DetailRow {
            label: r.label.clone(),
            status: r.status,
            reason: r.reason.clone(),
        })
        .collect();
    let (status, summary) = worst(
        &state.notes,
        &state.running,
        &rows,
        format!("Working, driver built for {} kernels.", state.kernels.len()),
    );
    Some(ComponentView {
        id: "camera",
        name: "FaceTime HD camera",
        description: "The facetimehd driver and its firmware. DKMS rebuilds the driver after kernel updates when the headers are installed. Install downloads them (needs internet) and keeps an install made another way.",
        icon: "camera",
        installed: Manifest::load(sys)
            .map(|m| m.components.contains_key("camera"))
            .unwrap_or(false),
        installable: true,
        status,
        summary,
        updates_label: "Now",
        updates: state.running,
        rows_label: "Firmware and kernels",
        row_header: "Item",
        rows,
        choice: None,
        remove_names_option: false,
        optional: false,
        notes: state.notes,
    })
}

fn audio_view(sys: &System) -> Option<ComponentView> {
    let state = audio::state(sys, audio::user_home(sys).as_deref())?;
    let rows: Vec<DetailRow> = state
        .kernels
        .iter()
        .map(|r| DetailRow {
            label: r.label.clone(),
            status: r.status,
            reason: r.reason.clone(),
        })
        .collect();
    let (status, summary) = worst(
        &state.notes,
        &state.running,
        &rows,
        format!("Working, driver built for {} kernels.", state.kernels.len()),
    );
    Some(ComponentView {
        id: "audio",
        name: "Speakers",
        description: "The patched speaker driver (rebuilt automatically after kernel updates) and one \"MacBook Speaker\" output with the EQ built in. Install needs internet to download the kernel source once per kernel.",
        icon: "speaker",
        installed: Manifest::load(sys)
            .map(|m| m.components.contains_key("audio"))
            .unwrap_or(false),
        installable: true,
        status,
        summary,
        updates_label: "Now",
        updates: state.running,
        rows_label: "Kernels",
        row_header: "Kernel",
        rows,
        choice: None,
        remove_names_option: false,
        optional: false,
        notes: state.notes,
    })
}

fn printers_view(sys: &System) -> Option<ComponentView> {
    let state = printers::state(sys)?;
    let rows: Vec<DetailRow> = state
        .rows
        .iter()
        .map(|r| DetailRow {
            label: r.label.to_string(),
            status: r.status,
            reason: r.reason.clone(),
        })
        .collect();
    let (status, summary) = worst(&[], &state.running, &rows, state.running.message.clone());
    Some(ComponentView {
        id: "printers",
        name: "Printers",
        description: "What CachyOS leaves out for easy printing: the System Settings Printers page, driverless USB printers and network printer discovery (also through the UFW firewall). Your printers are found by themselves; nothing is tied to one model. Install needs internet.",
        icon: "printer",
        installed: Manifest::load(sys)
            .map(|m| m.components.contains_key("printers"))
            .unwrap_or(false),
        installable: true,
        status,
        summary,
        updates_label: "Now",
        updates: state.running,
        rows_label: "Checks",
        row_header: "Item",
        rows,
        choice: None,
        remove_names_option: false,
        optional: false,
        notes: Vec::new(),
    })
}

fn sleep_view(sys: &System) -> Option<ComponentView> {
    let state = sleep::state(sys)?;
    let rows: Vec<DetailRow> = state
        .kernels
        .iter()
        .map(|r| DetailRow {
            label: r.label.clone(),
            status: r.status,
            reason: r.reason.clone(),
        })
        .collect();
    let (status, summary) = worst(
        &state.notes,
        &state.running,
        &rows,
        "Working, deep sleep in use.".to_string(),
    );
    Some(ComponentView {
        id: "sleep",
        name: "Sleep",
        description: "Deep sleep, so a closed lid stops draining the battery, plus a small module (rebuilt by DKMS after kernel updates) that brings the keyboard, trackpad and Bluetooth back on wake. Open the lid or press the power key to wake it.",
        icon: "moon",
        installed: Manifest::load(sys)
            .map(|m| m.components.contains_key("sleep"))
            .unwrap_or(false),
        installable: true,
        status,
        summary,
        updates_label: "Now",
        updates: state.running,
        rows_label: "Checks",
        row_header: "Item",
        rows,
        choice: None,
        remove_names_option: false,
        optional: false,
        notes: state.notes,
    })
}

fn bluetooth_view(sys: &System) -> Option<ComponentView> {
    let findings = bluetooth::check(sys);
    let (first, rest) = findings.split_first()?;
    let rows: Vec<DetailRow> = rest
        .iter()
        .map(|f| {
            let m = f.message.as_str();
            let label = if m.contains("ACPI table") && !m.contains("boot hook") {
                "ACPI table"
            } else if m.contains("boot hook") {
                "Boot hook"
            } else if m.contains("bluetooth.service") {
                "Service"
            } else {
                "Check"
            };
            DetailRow {
                label: label.to_string(),
                status: f.status,
                reason: f.message.clone(),
            }
        })
        .collect();
    let (status, summary) = worst(
        &[],
        first,
        &rows,
        "Working, patched ACPI table active.".to_string(),
    );
    Some(ComponentView {
        id: "bluetooth",
        name: "Bluetooth",
        description: "A patched ACPI table without Apple's SSDC device, which blocks the Bluetooth driver, added to every boot image. Install builds it from this MacBook's own table (needs acpica) and keeps a fix made another way. Reboot after installing.",
        icon: "bluetooth",
        installed: bluetooth::installed_by_app(sys),
        installable: true,
        status,
        summary,
        updates_label: "Now",
        updates: first.clone(),
        rows_label: "Checks",
        row_header: "Item",
        rows,
        choice: None,
        remove_names_option: false,
        optional: false,
        notes: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    const N451: &str = "__initstub__kmod_dw_dmac_pci__451_139_dw_pci_driver_init6";

    fn machine(model: &str) -> TempDir {
        let d = TempDir::new("overview");
        d.write("sys/class/dmi/id/product_name", model);
        d.write("etc/os-release", "ID=cachyos\n");
        d.write(
            "etc/default/limine",
            &format!("KERNEL_CMDLINE[default]+=\"initcall_blacklist={N451}\"\n"),
        );
        d.write("proc/sys/kernel/osrelease", "7.3.8-1-cachyos");
        d.write("proc/kallsyms", &format!("x t {N451}\n"));
        d.write("proc/cmdline", &format!("initcall_blacklist={N451}"));
        for (v, pkg) in [
            ("7.3.8-1-cachyos", "linux-cachyos"),
            ("6.18.67-1-cachyos-lts", "linux-cachyos-lts"),
        ] {
            d.write(&format!("usr/lib/modules/{v}/vmlinuz"), "");
            d.write(&format!("usr/lib/modules/{v}/pkgbase"), pkg);
        }
        d.write(
            "usr/lib/modules/6.18.67-1-cachyos-lts/build/System.map",
            "x t dw_pci_driver_init\n",
        );
        d
    }

    #[test]
    fn wrong_hardware_has_no_components() {
        let d = machine("MacBookPro12,1");
        let o = overview(&System::at(d.path()));
        assert!(!o.supported);
        assert!(o.components.is_empty());
    }

    #[test]
    fn keyboard_row_summarises_the_worst_item() {
        let d = machine("MacBook8,1");
        let sys = System::at(d.path());
        let o = overview(&sys);
        assert!(o.supported);
        let k = &o.components[0];
        // LTS name missing from the boot line -> Error, and that is the summary.
        assert_eq!(k.status, Status::Error);
        assert!(
            k.summary.starts_with("6.18.67-1-cachyos-lts:"),
            "{}",
            k.summary
        );
        assert_eq!(k.rows[1].label, "7.3.8-1-cachyos (running)");
        assert!(!k.installed);

        d.write(
            "etc/default/limine",
            &format!("KERNEL_CMDLINE[default]+=\"initcall_blacklist={N451},dw_pci_driver_init\"\n"),
        );
        d.write(keyboard::HOOK_PATH, "x");
        let k = &overview(&sys).components[0];
        assert_eq!(k.status, Status::Ok);
        assert!(k.installed);
        assert_eq!(k.summary, "Working for 2 kernels, updates covered.");
    }
}
