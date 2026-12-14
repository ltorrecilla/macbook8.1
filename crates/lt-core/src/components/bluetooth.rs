//! Bluetooth (Broadcom controller on the serial line, driver `hci_bcm`).
//!
//! Apple's ACPI table (DSDT) declares an extra device, `SSDC`
//! (`apple-uart-ssdc`), on the serial line the Bluetooth chip uses, and that
//! keeps `hci_bcm` from attaching. The fix is a patched DSDT without that
//! device, put into the early part of every boot image by a mkinitcpio hook
//! (`add_file_early ... /kernel/firmware/acpi/dsdt.aml`). The kernel then
//! replaces Apple's table at boot ("ACPI: Table Upgrade: override").
//!
//! This module checks that chain. A fix installed by hand (for example a hook
//! named `macbook81-acpi`) is recognised and left as it is.

use crate::components::keyboard::Regenerate;
use crate::manifest::{ComponentRecord, Manifest, MANIFEST_PATH};
use crate::status::{Finding, Report, Status};
use crate::system::System;

const ITEM: &str = "Bluetooth";
/// Where an early-cpio ACPI override must land for the kernel to use it.
const OVERRIDE_TARGET: &str = "kernel/firmware/acpi/dsdt.aml";
const HOOK_DIRS: [&str; 2] = ["/etc/initcpio/install", "/usr/lib/initcpio/install"];

/// True when the running ACPI namespace still has Apple's `SSDC` device,
/// meaning the patched table is not active. Readable without root.
fn ssdc_in_namespace(sys: &System) -> bool {
    sys.list_dir("/sys/bus/acpi/devices").iter().any(|d| {
        sys.read(&format!("/sys/bus/acpi/devices/{d}/path"))
            .is_some_and(|p| p.trim().ends_with(".SSDC"))
    })
}

/// The Bluetooth controllers that sit on a serial line, such as `hci0`.
fn serial_controllers(sys: &System) -> Vec<String> {
    sys.list_dir("/sys/class/bluetooth")
        .into_iter()
        .filter(|h| h.starts_with("hci") && !h.contains(':'))
        .filter(|h| {
            std::fs::read_link(sys.path(&format!("/sys/class/bluetooth/{h}")))
                .is_ok_and(|l| l.to_string_lossy().contains("/serial"))
        })
        .collect()
}

/// OEM revision of the running DSDT (bytes 24..28), when readable (root).
fn running_revision(sys: &System) -> Option<u32> {
    let b = sys.read_bytes("/sys/firmware/acpi/tables/DSDT")?;
    (b.len() >= 36 && &b[0..4] == b"DSDT").then(|| u32::from_le_bytes([b[24], b[25], b[26], b[27]]))
}

/// A mkinitcpio hook that puts a DSDT override into the boot image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OverrideHook {
    pub name: String,
    pub install_file: String,
    /// The table file the hook copies, when it can be read from the hook.
    pub table: Option<String>,
    /// Named in a `HOOKS` setting, so mkinitcpio runs it.
    pub enabled: bool,
}

/// Lines of `/etc/mkinitcpio.conf` and `/etc/mkinitcpio.conf.d/*.conf` that set HOOKS.
fn hooks_lines(sys: &System) -> Vec<String> {
    let mut files = vec!["/etc/mkinitcpio.conf".to_string()];
    files.extend(
        sys.list_dir("/etc/mkinitcpio.conf.d")
            .into_iter()
            .filter(|f| f.ends_with(".conf"))
            .map(|f| format!("/etc/mkinitcpio.conf.d/{f}")),
    );
    files
        .iter()
        .filter_map(|f| sys.read(f))
        .flat_map(|t| {
            t.lines()
                .map(|l| l.split('#').next().unwrap_or("").trim().to_string())
                .filter(|l| l.starts_with("HOOKS"))
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Every hook that installs a DSDT override, enabled or not.
pub fn override_hooks(sys: &System) -> Vec<OverrideHook> {
    let hooks = hooks_lines(sys);
    let mut out = Vec::new();
    for dir in HOOK_DIRS {
        for name in sys.list_dir(dir) {
            let install_file = format!("{dir}/{name}");
            let Some(text) = sys.read(&install_file) else {
                continue;
            };
            if !text.contains(OVERRIDE_TARGET) {
                continue;
            }
            let table = text.lines().find_map(|l| {
                let mut w = l.split_whitespace();
                (w.next() == Some("add_file_early"))
                    .then(|| w.next().map(|s| s.trim_matches('"').to_string()))
                    .flatten()
            });
            let enabled = hooks.iter().any(|l| {
                l.split(|c: char| c.is_whitespace() || "()=+\"'".contains(c))
                    .any(|w| w == name)
            });
            if !out.iter().any(|h: &OverrideHook| h.name == name) {
                out.push(OverrideHook {
                    name,
                    install_file,
                    table,
                    enabled,
                });
            }
        }
    }
    out
}

/// True when this app installed the fix (for the window's Installed state).
pub fn installed_by_app(sys: &System) -> bool {
    Manifest::load(sys).is_ok_and(|m| m.components.contains_key(ID))
}

/// Read-only check. Always reports on a MacBook8,1 (the chip is built in).
pub fn check(sys: &System) -> Vec<Finding> {
    if !crate::preflight::is_supported_model(sys) {
        return Vec::new();
    }
    let mut out = Vec::new();
    let controllers = serial_controllers(sys);
    let ssdc = ssdc_in_namespace(sys);

    out.push(match (controllers.first(), ssdc) {
        (Some(h), _) => Finding::ok(ITEM, format!("controller {h} is up on the serial line.")),
        (None, true) => Finding::error(
            ITEM,
            "no Bluetooth controller: Apple's ACPI table is in use, and its SSDC device blocks the Bluetooth driver. Run `sudo ltmb install bluetooth`, then reboot.",
        ),
        (None, false) => Finding::warning(
            ITEM,
            "no Bluetooth controller although the patched ACPI table is active. Check `journalctl -k -b -g 'hci_bcm|Bluetooth'`.",
        ),
    });

    let revision = running_revision(sys)
        .map(|r| format!(", revision 0x{r:08x}"))
        .unwrap_or_default();
    if ssdc {
        // Already covered above when there is no controller.
        if !controllers.is_empty() {
            out.push(Finding::warning(
                ITEM,
                format!("Apple's ACPI table is in use{revision}, so Bluetooth may stop working. Check the boot hook below, then rebuild the boot images and reboot."),
            ));
        }
    } else {
        out.push(Finding::ok(
            ITEM,
            format!("patched ACPI table active (no SSDC device){revision}."),
        ));
    }

    let hooks = override_hooks(sys);
    let enabled: Vec<&OverrideHook> = hooks.iter().filter(|h| h.enabled).collect();
    match enabled.as_slice() {
        [] if hooks.is_empty() => out.push(Finding::error(
            ITEM,
            "no boot hook adds the patched ACPI table, so the next boot image loses it. Run `sudo ltmb install bluetooth`.",
        )),
        [] => out.push(Finding::error(
            ITEM,
            format!(
                "boot hook {} exists but is not in any HOOKS setting, so the next boot image loses the patched table. Add `HOOKS+=({})` to a file in /etc/mkinitcpio.conf.d, then run `sudo limine-mkinitcpio`.",
                hooks[0].install_file, hooks[0].name
            ),
        )),
        [h] => {
            let (status, table_note) = match &h.table {
                Some(t) if sys.is_file(t) => (Status::Ok, format!(", table {t}")),
                Some(t) => (
                    Status::Error,
                    format!(", but its table {t} is missing: the next boot image fails to build or loses Bluetooth"),
                ),
                None => (Status::Ok, String::new()),
            };
            let origin = if h.name.starts_with("lt-macbook81") {
                ""
            } else {
                " (installed outside this app)"
            };
            out.push(Finding::new(
                status,
                ITEM,
                format!("boot hook {} adds the patched table to every boot image{table_note}{origin}.", h.name),
            ));
        }
        many => out.push(Finding::warning(
            ITEM,
            format!(
                "{} boot hooks add an ACPI table override ({}); only the last one counts. Keep one.",
                many.len(),
                many.iter().map(|h| h.name.as_str()).collect::<Vec<_>>().join(", ")
            ),
        )),
    }

    let service =
        sys.exists_or_link("/etc/systemd/system/bluetooth.target.wants/bluetooth.service");
    out.push(if service {
        Finding::ok(ITEM, "bluetooth.service is enabled.")
    } else {
        Finding::warning(
            ITEM,
            "bluetooth.service is not enabled, so Bluetooth is off after a restart. Run `sudo systemctl enable --now bluetooth`.",
        )
    });
    out
}

// ---- Install and uninstall --------------------------------------------------

const ID: &str = "bluetooth";
const HOOK_NAME: &str = "lt-macbook81-acpi";
pub const TABLE_DIR: &str = "/etc/lt-macbook81/acpi";
const HOOK_PATH: &str = "/etc/initcpio/install/lt-macbook81-acpi";
const HOOK_CONF: &str = "/etc/mkinitcpio.conf.d/lt-macbook81-acpi.conf";
const RUNNING_TABLE: &str = "/sys/firmware/acpi/tables/DSDT";
const SERVICE_LINK: &str = "/etc/systemd/system/bluetooth.target.wants/bluetooth.service";

/// Runs a program: (program, arguments, working folder). `None` on a copy of
/// the system files.
pub type Run<'a> = dyn FnMut(&str, &[&str], Option<&str>) -> Result<(), String> + 'a;

fn hook_contents() -> String {
    format!(
        "#!/bin/bash
# LT Macbook 8.1: put the patched ACPI table (DSDT without Apple's SSDC device,
# so the Bluetooth driver can use the serial line) into the early part of every
# boot image, where the kernel's ACPI table upgrade finds it.
# Installed by `ltmb install bluetooth`; removed by `ltmb uninstall bluetooth`.

build() {{
    if ! declare -F add_file_early >/dev/null 2>&1; then
        error \"mkinitcpio too old: add_file_early is missing (need mkinitcpio >= 38)\"
        return 1
    fi
    add_file_early {TABLE_DIR}/dsdt.aml /{OVERRIDE_TARGET} 644
}}

help() {{
    echo \"LT Macbook 8.1: patched DSDT for MacBook8,1 Bluetooth.\"
}}
"
    )
}

/// Remove Apple's `Device (SSDC)` block from a decompiled DSDT and raise the
/// table's OEM revision by one, so the kernel accepts it as an upgrade.
/// Refuses anything unexpected: no SSDC, more than one, or SSDC still named
/// elsewhere afterwards.
pub fn patch_dsl(dsl: &str) -> Result<String, String> {
    let lines: Vec<&str> = dsl.lines().collect();
    let starts: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| l.trim() == "Device (SSDC)")
        .map(|(i, _)| i)
        .collect();
    let start = match starts.as_slice() {
        [s] => *s,
        [] => return Err("the ACPI table has no SSDC device; nothing to patch".into()),
        _ => return Err("the ACPI table has more than one SSDC device; not patched".into()),
    };
    if lines.get(start + 1).map(|l| l.trim()) != Some("{") {
        return Err("unexpected layout after Device (SSDC); not patched".into());
    }
    let mut depth = 0i32;
    let mut end = None;
    for (i, l) in lines.iter().enumerate().skip(start + 1) {
        let code = l.split("//").next().unwrap_or("");
        depth += code.matches('{').count() as i32 - code.matches('}').count() as i32;
        if depth == 0 {
            end = Some(i);
            break;
        }
    }
    let end = end.ok_or("Device (SSDC) is not closed; not patched")?;
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut bumped = false;
    for (i, l) in lines.iter().enumerate() {
        if (start..=end).contains(&i) {
            continue;
        }
        if !bumped && l.trim_start().starts_with("DefinitionBlock (") {
            let (head, rest) = l
                .rsplit_once("0x")
                .ok_or("cannot read the table revision")?;
            let hex: String = rest.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            let tail = &rest[hex.len()..];
            let rev =
                u32::from_str_radix(&hex, 16).map_err(|_| "cannot read the table revision")?;
            out.push(format!(
                "{head}0x{:0width$X}{tail}",
                rev + 1,
                width = hex.len()
            ));
            bumped = true;
            continue;
        }
        out.push((*l).to_string());
    }
    if !bumped {
        return Err("no DefinitionBlock line; not patched".into());
    }
    let text = out.join("\n") + "\n";
    if text
        .lines()
        .any(|l| l.split("//").next().unwrap_or("").contains("SSDC"))
    {
        return Err("SSDC is still named elsewhere in the table; not patched".into());
    }
    Ok(text)
}

/// The fix this app manages, or one installed another way, is in place.
fn existing_fix(sys: &System) -> Option<OverrideHook> {
    override_hooks(sys)
        .into_iter()
        .find(|h| h.enabled && h.table.as_deref().is_some_and(|t| sys.is_file(t)))
}

fn plan(sys: &System) -> Result<Option<Vec<String>>, String> {
    if !crate::preflight::is_supported_model(sys) {
        return Err("not a MacBook8,1".into());
    }
    if existing_fix(sys).is_some() {
        return Ok(None);
    }
    let mut blockers = Vec::new();
    if !sys.has_tool("iasl") {
        blockers.push(
            "the ACPI compiler is missing. Install it first: `sudo pacman -S --needed acpica`"
                .to_string(),
        );
    }
    if !sys.has_tool("limine-mkinitcpio") {
        blockers
            .push("limine-mkinitcpio is missing, so the boot images cannot be rebuilt".to_string());
    }
    if !sys.exists(RUNNING_TABLE) {
        blockers.push(format!("{RUNNING_TABLE} is missing"));
    }
    for f in [HOOK_PATH, HOOK_CONF] {
        if sys.exists(f) {
            blockers.push(format!(
                "{f} exists but is not a working fix. Move it away first"
            ));
        }
    }
    Ok(Some(blockers))
}

/// What install or uninstall would change, for the check-before-acting dialog.
pub fn preview(sys: &System, install: bool) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if install {
        let Some(blockers) = plan(sys)? else {
            return Ok(out);
        };
        if !blockers.is_empty() {
            return Err(format!("{}.", blockers.join(". ")));
        }
        out.push("Read this MacBook's ACPI table, remove Apple's SSDC device (it blocks the Bluetooth driver) and raise the table revision; nothing else changes.".to_string());
        out.push(format!(
            "Compile and check the new table; the original is kept in {TABLE_DIR}."
        ));
        out.push(format!(
            "Add the boot hook {HOOK_NAME} ({HOOK_PATH}, {HOOK_CONF}) and rebuild the boot images."
        ));
        if !sys.exists_or_link(SERVICE_LINK) {
            out.push("Enable bluetooth.service.".to_string());
        }
        out.push("Bluetooth works after a reboot. If a boot fails, pick a snapshot entry in the boot menu, then run `sudo ltmb uninstall bluetooth`.".to_string());
        return Ok(out);
    }
    let Some(r) = Manifest::load(sys)?.components.get(ID).cloned() else {
        return Ok(out);
    };
    for f in &r.files {
        out.push(format!("Delete {f}."));
    }
    out.push("Rebuild the boot images. Bluetooth stops working after the next reboot.".to_string());
    Ok(out)
}

/// Install the Bluetooth fix: patched DSDT built from this machine's own
/// table, boot hook, boot images rebuilt. An existing fix is kept.
pub fn install(
    sys: &System,
    now: u64,
    mut run: Option<&mut Run>,
    regenerate: Regenerate,
    emit: &mut dyn FnMut(&Finding),
) -> (Report, bool) {
    let mut report = Report::default();
    let stop = |report: &mut Report, emit: &mut dyn FnMut(&Finding), e: String| {
        report.refuse(ITEM, e, emit);
    };
    let mut manifest = match Manifest::load(sys) {
        Ok(m) => m,
        Err(e) => {
            stop(&mut report, emit, e);
            return (report, false);
        }
    };
    let blockers = match plan(sys) {
        Err(e) => {
            stop(&mut report, emit, e);
            return (report, false);
        }
        Ok(None) => {
            let h = existing_fix(sys).expect("checked by plan");
            let origin = if h.name == HOOK_NAME {
                ""
            } else {
                " (installed outside this app, kept as it is)"
            };
            report.push_emit(
                Finding::ok(
                    ITEM,
                    format!(
                        "fix already in place: boot hook {}{origin}, nothing to change.",
                        h.name
                    ),
                ),
                emit,
            );
            return (report, false);
        }
        Ok(Some(b)) => b,
    };
    if !blockers.is_empty() {
        for b in blockers {
            stop(&mut report, emit, b);
        }
        return (report, false);
    }
    let Some(run) = run.as_mut() else {
        report.push_emit(
            Finding::warning(ITEM, "nothing installed, because this is a copy of the system files (the ACPI compiler needs the real system)."),
            emit,
        );
        return (report, false);
    };

    // Build and check the table in a private work folder.
    let work = format!(
        "/var/tmp/lt-macbook81-bluetooth-{now}-{}",
        std::process::id()
    );
    if let Err(e) = sys.create_private_dir(&work) {
        stop(&mut report, emit, format!("cannot create {work}: {e}"));
        return (report, false);
    }
    let real = |abs: &str| sys.path(abs).to_string_lossy().into_owned();
    let built = (|| -> Result<(String, Vec<u8>), String> {
        let original = sys
            .read_bytes(RUNNING_TABLE)
            .ok_or(format!("cannot read {RUNNING_TABLE}"))?;
        if original.len() < 36 || &original[0..4] != b"DSDT" {
            return Err(format!("{RUNNING_TABLE} is not a DSDT"));
        }
        sys.write_bytes(&format!("{work}/dsdt.dat"), &original, 0o600)
            .map_err(|e| format!("cannot write {work}/dsdt.dat: {e}"))?;
        run("iasl", &["-d", "dsdt.dat"], Some(&real(&work)))
            .map_err(|e| format!("cannot decompile the ACPI table ({e})"))?;
        let dsl = sys
            .read(&format!("{work}/dsdt.dsl"))
            .ok_or("the decompiled table is missing")?;
        let patched = patch_dsl(&dsl)?;
        sys.write_file(&format!("{work}/patched/dsdt.dsl"), &patched, 0o600)
            .map_err(|e| format!("cannot write the patched table: {e}"))?;
        run(
            "iasl",
            &["dsdt.dsl"],
            Some(&real(&format!("{work}/patched"))),
        )
        .map_err(|e| format!("the patched table does not compile ({e})"))?;
        let aml = sys
            .read_bytes(&format!("{work}/patched/dsdt.aml"))
            .ok_or("the compiled table is missing")?;
        if aml.len() < 36 || &aml[0..4] != b"DSDT" {
            return Err("the compiled table is not a DSDT".into());
        }
        if aml.windows(4).any(|w| w == b"SSDC") {
            return Err("the compiled table still contains SSDC".into());
        }
        let old_rev = u32::from_le_bytes([original[24], original[25], original[26], original[27]]);
        let new_rev = u32::from_le_bytes([aml[24], aml[25], aml[26], aml[27]]);
        if new_rev <= old_rev {
            return Err(format!(
                "the compiled table revision 0x{new_rev:08x} is not above 0x{old_rev:08x}"
            ));
        }
        Ok((patched, aml))
    })();
    let original_dsl = sys.read(&format!("{work}/dsdt.dsl"));
    let original = sys.read_bytes(RUNNING_TABLE);
    sys.discard(&work);
    let (patched, aml) = match built {
        Ok(b) => b,
        Err(e) => {
            stop(&mut report, emit, e);
            return (report, false);
        }
    };
    report.push_emit(
        Finding::ok(
            ITEM,
            "patched ACPI table built and checked: only the SSDC device removed, revision raised.",
        ),
        emit,
    );

    let mut record = ComponentRecord {
        installed_at: now,
        ..Default::default()
    };
    let mut written = Vec::new();
    let mut write = |path: &str, bytes: &[u8], mode: u32| -> Result<(), String> {
        sys.write_bytes(path, bytes, mode)
            .map_err(|e| format!("cannot write {path}: {e}"))?;
        written.push(path.to_string());
        Ok(())
    };
    let files = (|| -> Result<(), String> {
        write(
            &format!("{TABLE_DIR}/dsdt.orig.dat"),
            &original.unwrap_or_default(),
            0o644,
        )?;
        write(
            &format!("{TABLE_DIR}/dsdt.orig.dsl"),
            original_dsl.unwrap_or_default().as_bytes(),
            0o644,
        )?;
        write(&format!("{TABLE_DIR}/dsdt.dsl"), patched.as_bytes(), 0o644)?;
        write(&format!("{TABLE_DIR}/dsdt.aml"), &aml, 0o644)?;
        write(HOOK_PATH, hook_contents().as_bytes(), 0o644)?;
        write(
            HOOK_CONF,
            format!("# LT Macbook 8.1: patched ACPI table for Bluetooth.\nHOOKS+=({HOOK_NAME})\n")
                .as_bytes(),
            0o644,
        )?;
        Ok(())
    })();
    record.files = written;
    if let Err(e) = files {
        for f in &record.files {
            sys.discard(f);
        }
        stop(&mut report, emit, e);
        return (report, false);
    }
    report.push_emit(
        Finding::ok(
            ITEM,
            format!("table in {TABLE_DIR}, boot hook {HOOK_NAME} added."),
        ),
        emit,
    );
    if let Some(r) = regenerate {
        match r() {
        Ok(()) => report.push_emit(Finding::ok(ITEM, "boot images rebuilt."), emit),
        Err(e) => report.push_emit(
            Finding::error(ITEM, format!("boot images were not rebuilt: {e}. Run `sudo limine-mkinitcpio` before rebooting.")),
            emit,
        ),
    }
    }
    if !sys.exists_or_link(SERVICE_LINK) {
        let f = match run("systemctl", &["enable", "bluetooth.service"], None) {
            Ok(()) => Finding::ok(ITEM, "bluetooth.service enabled."),
            Err(e) => Finding::warning(
                ITEM,
                format!(
                    "cannot enable bluetooth.service ({e}). Run `sudo systemctl enable bluetooth`."
                ),
            ),
        };
        report.push_emit(f, emit);
    }
    manifest.components.insert(ID.to_string(), record);
    match manifest.save(sys) {
        Ok(()) => report.push_emit(
            Finding::ok(ITEM, format!("recorded what was added in {MANIFEST_PATH}.")),
            emit,
        ),
        Err(e) => report.push_emit(
            Finding::error(ITEM, format!("{e}. Uninstall may miss changes.")),
            emit,
        ),
    }
    report.push_emit(Finding::ok(ITEM, "done. Reboot to use Bluetooth."), emit);
    (report, true)
}

/// Remove what install added and rebuild the boot images. A fix installed
/// another way stays.
pub fn uninstall(
    sys: &System,
    regenerate: Regenerate,
    emit: &mut dyn FnMut(&Finding),
) -> (Report, bool) {
    let mut report = Report::default();
    let mut manifest = match Manifest::load(sys) {
        Ok(m) => m,
        Err(e) => {
            report.refuse(ITEM, e, emit);
            return (report, false);
        }
    };
    let Some(record) = manifest.components.get(ID).cloned() else {
        report.push_emit(
            Finding::ok(
                ITEM,
                "not installed by this app, nothing to do. A fix installed another way stays.",
            ),
            emit,
        );
        return (report, false);
    };
    super::remove_files(sys, ITEM, &record.files, &mut report, emit);
    if let Some(r) = regenerate {
        match r() {
            Ok(()) => report.push_emit(
                Finding::ok(
                    ITEM,
                    "boot images rebuilt; Bluetooth stops working after the next reboot.",
                ),
                emit,
            ),
            Err(e) => report.push_emit(
                Finding::error(
                    ITEM,
                    format!("boot images were not rebuilt: {e}. Run `sudo limine-mkinitcpio`."),
                ),
                emit,
            ),
        }
    }
    super::forget(sys, &mut manifest, ID, ITEM, &mut report, emit);
    (report, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    const HOOK: &str = "build() {\n    add_file_early /etc/macbook81/acpi/dsdt.aml /kernel/firmware/acpi/dsdt.aml 644\n}\n";

    fn laptop() -> TempDir {
        let d = TempDir::new("bluetooth");
        d.write("sys/class/dmi/id/product_name", "MacBook8,1\n");
        let dev = d
            .path()
            .join("sys/devices/pci0000:00/0000:00:15.5/serial0/serial0-0/bluetooth/hci0");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::create_dir_all(d.path().join("sys/class/bluetooth")).unwrap();
        std::os::unix::fs::symlink(
            "../../devices/pci0000:00/0000:00:15.5/serial0/serial0-0/bluetooth/hci0",
            d.path().join("sys/class/bluetooth/hci0"),
        )
        .unwrap();
        d.write(
            "sys/bus/acpi/devices/BCM2E7C:00/path",
            "\\_SB_.PCI0.UA00.BLTH\n",
        );
        d.write("etc/initcpio/install/macbook81-acpi", HOOK);
        d.write(
            "etc/mkinitcpio.conf.d/macbook81_acpi.conf",
            "HOOKS+=(macbook81-acpi)\n",
        );
        d.write("etc/macbook81/acpi/dsdt.aml", "table");
        d.write("etc/mkinitcpio.conf", "HOOKS=(base systemd autodetect)\n");
        d.write(
            "etc/systemd/system/bluetooth.target.wants/bluetooth.service",
            "",
        );
        let mut dsdt = b"DSDT".to_vec();
        dsdt.extend([0u8; 20]);
        dsdt.extend(0x0008_0002u32.to_le_bytes());
        dsdt.extend([0u8; 8]);
        std::fs::create_dir_all(d.path().join("sys/firmware/acpi/tables")).unwrap();
        std::fs::write(d.path().join("sys/firmware/acpi/tables/DSDT"), dsdt).unwrap();
        d
    }

    fn text(f: &[Finding]) -> Vec<String> {
        f.iter()
            .map(|f| format!("{} {}", f.status.word(), f.message))
            .collect()
    }

    #[test]
    fn working_laptop_is_all_ok() {
        let d = laptop();
        let f = check(&System::at(d.path()));
        let t = text(&f);
        assert!(f.iter().all(|f| f.status == Status::Ok), "{t:#?}");
        assert!(t.iter().any(|l| l.contains("controller hci0")), "{t:#?}");
        assert!(
            t.iter().any(|l| l.contains("revision 0x00080002")),
            "{t:#?}"
        );
        assert!(
            t.iter().any(|l| l.contains("boot hook macbook81-acpi")
                && l.contains("(installed outside this app)")),
            "{t:#?}"
        );
    }

    #[test]
    fn apple_table_and_no_hook_are_errors() {
        let d = laptop();
        std::fs::remove_file(d.path().join("sys/class/bluetooth/hci0")).unwrap();
        d.write(
            "sys/bus/acpi/devices/device:4a/path",
            "\\_SB_.PCI0.UA00.SSDC\n",
        );
        std::fs::remove_file(d.path().join("etc/initcpio/install/macbook81-acpi")).unwrap();
        std::fs::remove_file(
            d.path()
                .join("etc/systemd/system/bluetooth.target.wants/bluetooth.service"),
        )
        .unwrap();
        let f = check(&System::at(d.path()));
        let t = text(&f);
        assert!(
            t[0].starts_with("Error no Bluetooth controller: Apple's ACPI table"),
            "{t:#?}"
        );
        assert!(
            t.iter().any(|l| l.starts_with("Error no boot hook")),
            "{t:#?}"
        );
        assert!(
            t.iter()
                .any(|l| l.starts_with("Warning bluetooth.service is not enabled")),
            "{t:#?}"
        );
    }

    #[test]
    fn hook_not_enabled_or_table_missing() {
        let d = laptop();
        d.write(
            "etc/mkinitcpio.conf.d/macbook81_acpi.conf",
            "# HOOKS+=(macbook81-acpi)\n",
        );
        let t = text(&check(&System::at(d.path())));
        assert!(t.iter().any(|l| l.starts_with("Error boot hook /etc/initcpio/install/macbook81-acpi exists but is not in any HOOKS")), "{t:#?}");

        d.write(
            "etc/mkinitcpio.conf.d/macbook81_acpi.conf",
            "HOOKS+=(macbook81-acpi)\n",
        );
        std::fs::remove_file(d.path().join("etc/macbook81/acpi/dsdt.aml")).unwrap();
        let t = text(&check(&System::at(d.path())));
        assert!(
            t.iter().any(
                |l| l.starts_with("Error boot hook macbook81-acpi") && l.contains("is missing")
            ),
            "{t:#?}"
        );
    }

    #[test]
    fn finds_hook_name_in_main_config_too() {
        let d = laptop();
        std::fs::remove_file(d.path().join("etc/mkinitcpio.conf.d/macbook81_acpi.conf")).unwrap();
        d.write(
            "etc/mkinitcpio.conf",
            "HOOKS=(base systemd macbook81-acpi autodetect)\n",
        );
        let hooks = override_hooks(&System::at(d.path()));
        assert_eq!(hooks.len(), 1);
        assert!(hooks[0].enabled);
        assert_eq!(
            hooks[0].table.as_deref(),
            Some("/etc/macbook81/acpi/dsdt.aml")
        );
    }
    const DSL: &str = "DefinitionBlock (\"\", \"DSDT\", 3, \"APPLE \", \"MacBook\", 0x00080001)
{
    Scope (_SB.PCI0.UA00)
    {
                Device (SSDC)
                {
                    Name (_CID, \"apple-uart-ssdc\")  // _CID: Compatible ID
                    Method (_DSM, 4, NotSerialized)  // _DSM: Device-Specific Method
                    {
                        Local0 = Package (0x02)
                            {
                                \"baud\",
                                Buffer (0x08)
                                {
                                     0xD0, 0x12, 0x13, 0x00, 0x00, 0x00, 0x00, 0x00   // ........
                                }
                            }
                        Return (Local0)
                    }
                }
        Device (BLTH)
        {
        }
    }
}
";

    #[test]
    fn patch_removes_only_ssdc_and_raises_revision() {
        let out = patch_dsl(DSL).unwrap();
        assert!(!out.contains("SSDC"));
        assert!(out.contains("Device (BLTH)"));
        assert!(out.starts_with(
            "DefinitionBlock (\"\", \"DSDT\", 3, \"APPLE \", \"MacBook\", 0x00080002)\n"
        ));
        assert_eq!(DSL.lines().count() - out.lines().count(), 16);
        assert!(patch_dsl(&out).unwrap_err().contains("no SSDC device"));
        let twice = DSL.replace("Device (BLTH)", "Device (SSDC)");
        assert!(patch_dsl(&twice).unwrap_err().contains("more than one"));
        let named = DSL
            .replace("Device (BLTH)", "Device (BLTH) // Notify (SSDC)")
            .replace(
                "        {\n        }\n    }",
                "        {\n            Notify (SSDC, 0x80)\n        }\n    }",
            );
        assert!(patch_dsl(&named)
            .unwrap_err()
            .contains("still named elsewhere"));
    }

    /// With LT_DSDT_DIR pointing at a folder holding the laptop's
    /// dsdt.orig.dsl and its hand-made dsdt.dsl, the patch must match it.
    #[test]
    fn patch_matches_the_hand_made_table() {
        let Ok(dir) = std::env::var("LT_DSDT_DIR") else {
            return;
        };
        let orig = std::fs::read_to_string(format!("{dir}/dsdt.orig.dsl")).unwrap();
        let hand = std::fs::read_to_string(format!("{dir}/dsdt.dsl")).unwrap();
        let body = |s: &str| {
            s[s.find("DefinitionBlock").unwrap()..]
                .trim_end()
                .to_string()
        };
        assert_eq!(body(&patch_dsl(&orig).unwrap()), body(&hand));
    }

    #[test]
    fn install_builds_checks_and_records_then_uninstalls() {
        let d = laptop();
        std::fs::remove_file(d.path().join("etc/initcpio/install/macbook81-acpi")).unwrap();
        std::fs::remove_file(
            d.path()
                .join("etc/systemd/system/bluetooth.target.wants/bluetooth.service"),
        )
        .unwrap();
        d.write("usr/bin/iasl", "");
        d.write("usr/bin/limine-mkinitcpio", "");
        let sys = System::at(d.path());
        assert!(preview(&sys, true)
            .unwrap()
            .iter()
            .any(|l| l.contains("Enable bluetooth.service")));
        let mut calls = Vec::new();
        let mut run = |prog: &str, args: &[&str], cwd: Option<&str>| -> Result<(), String> {
            calls.push(format!("{prog} {}", args.join(" ")));
            match (prog, args) {
                ("iasl", ["-d", "dsdt.dat"]) => {
                    std::fs::write(format!("{}/dsdt.dsl", cwd.unwrap()), DSL)
                        .map_err(|e| e.to_string())
                }
                ("iasl", ["dsdt.dsl"]) => {
                    let mut aml = b"DSDT".to_vec();
                    aml.extend([0u8; 20]);
                    aml.extend(0x0008_0003u32.to_le_bytes());
                    aml.extend(b"BLTH-and-more-bytes");
                    std::fs::write(format!("{}/dsdt.aml", cwd.unwrap()), aml)
                        .map_err(|e| e.to_string())
                }
                ("systemctl", _) => Ok(()),
                _ => Err("unexpected".into()),
            }
        };
        let mut regen = 0;
        let mut rebuild = || {
            regen += 1;
            Ok(())
        };
        let mut msgs = Vec::new();
        let (report, changed) = install(&sys, 5, Some(&mut run), Some(&mut rebuild), &mut |f| {
            msgs.push(f.message.clone())
        });
        assert!(changed, "{msgs:#?}");
        assert_eq!(report.worst(), Status::Ok, "{msgs:#?}");
        assert_eq!(regen, 1);
        assert_eq!(
            calls,
            [
                "iasl -d dsdt.dat",
                "iasl dsdt.dsl",
                "systemctl enable bluetooth.service"
            ]
        );
        assert!(sys.read(HOOK_PATH).unwrap().contains(
            "add_file_early /etc/lt-macbook81/acpi/dsdt.aml /kernel/firmware/acpi/dsdt.aml"
        ));
        assert!(!sys
            .read(&format!("{TABLE_DIR}/dsdt.dsl"))
            .unwrap()
            .contains("SSDC"));
        assert!(sys
            .read(&format!("{TABLE_DIR}/dsdt.orig.dsl"))
            .unwrap()
            .contains("SSDC"));
        let rec = Manifest::load(&sys).unwrap().components[ID].clone();
        assert_eq!(rec.files.len(), 6);
        assert!(sys.list_dir("/var/tmp").is_empty(), "work folder removed");
        // The check now finds the new hook.
        assert!(override_hooks(&sys)
            .iter()
            .any(|h| h.name == HOOK_NAME && h.enabled));
        // Running again keeps it.
        let (_, changed) = install(&sys, 6, None, None, &mut |_| {});
        assert!(!changed);

        let (_, changed) = uninstall(&sys, None, &mut |_| {});
        assert!(changed);
        assert!(!sys.exists(HOOK_PATH) && !sys.exists(HOOK_CONF));
    }

    #[test]
    fn install_keeps_an_existing_fix_and_refuses_bad_builds() {
        let d = laptop();
        let sys = System::at(d.path());
        let mut msgs = Vec::new();
        let (_, changed) = install(&sys, 1, None, None, &mut |f| msgs.push(f.message.clone()));
        assert!(!changed);
        assert!(
            msgs[0].contains("macbook81-acpi (installed outside this app, kept as it is)"),
            "{msgs:#?}"
        );

        std::fs::remove_file(d.path().join("etc/initcpio/install/macbook81-acpi")).unwrap();
        d.write("usr/bin/iasl", "");
        d.write("usr/bin/limine-mkinitcpio", "");
        // A compiled table that still has SSDC is refused, nothing written.
        let mut run = |prog: &str, args: &[&str], cwd: Option<&str>| -> Result<(), String> {
            let dir = cwd.unwrap();
            match (prog, args) {
                ("iasl", ["-d", _]) => {
                    std::fs::write(format!("{dir}/dsdt.dsl"), DSL).map_err(|e| e.to_string())
                }
                _ => std::fs::write(
                    format!("{dir}/dsdt.aml"),
                    b"DSDT0000000000000000000000000000000000SSDC",
                )
                .map_err(|e| e.to_string()),
            }
        };
        let mut regen = || -> Result<(), String> { panic!("no rebuild after a refused table") };
        let (report, changed) = install(&sys, 2, Some(&mut run), Some(&mut regen), &mut |_| {});
        assert!(!changed);
        assert!(
            report.findings[0].message.contains("still contains SSDC"),
            "{:?}",
            report.findings
        );
        assert!(!sys.exists(HOOK_PATH));
    }
}
