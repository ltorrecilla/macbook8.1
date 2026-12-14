//! Checks that must pass before any component is checked or changed.

use crate::kernels;
use crate::status::Finding;
use crate::system::System;

const ITEM: &str = "Preflight";
pub const MODEL: &str = "MacBook8,1";
pub const LIMINE_CONFIG: &str = "/etc/default/limine";

/// True when this machine is the supported model. Fixes refuse to run otherwise.
pub fn is_supported_model(sys: &System) -> bool {
    sys.read("/sys/class/dmi/id/product_name")
        .map(|s| s.trim() == MODEL)
        .unwrap_or(false)
}

/// The `ID=` value of `/etc/os-release`, without quotes.
fn os_id(sys: &System) -> Option<String> {
    let text = sys.read("/etc/os-release")?;
    text.lines()
        .find_map(|l| l.strip_prefix("ID="))
        .map(|v| v.trim().trim_matches('"').to_string())
}

pub fn check(sys: &System) -> Vec<Finding> {
    let mut out = Vec::new();

    let model = sys
        .read("/sys/class/dmi/id/product_name")
        .map(|s| s.trim().to_string());
    match model.as_deref() {
        Some(MODEL) => out.push(Finding::ok(ITEM, format!("hardware is {MODEL}."))),
        other => out.push(Finding::error(
            ITEM,
            format!(
                "hardware is \"{}\", these fixes are only for {MODEL}. Nothing will be changed.",
                other.unwrap_or("unknown")
            ),
        )),
    }

    match os_id(sys).as_deref() {
        Some("cachyos") => out.push(Finding::ok(ITEM, "system is CachyOS.")),
        other => out.push(Finding::error(
            ITEM,
            format!(
                "system is \"{}\", only CachyOS is supported.",
                other.unwrap_or("unknown")
            ),
        )),
    }

    if sys.is_file(LIMINE_CONFIG) {
        out.push(Finding::ok(
            ITEM,
            format!("Limine settings found in {LIMINE_CONFIG}."),
        ));
    } else {
        out.push(Finding::error(
            ITEM,
            format!("{LIMINE_CONFIG} not found, only the Limine bootloader is supported."),
        ));
    }

    let count = kernels::installed(sys).len();
    if count >= 2 {
        out.push(Finding::ok(
            ITEM,
            format!("{count} kernels installed, so a fallback exists."),
        ));
    } else {
        out.push(Finding::warning(
            ITEM,
            format!(
                "{count} kernel installed, no fallback if an update breaks booting. Install linux-cachyos-lts."
            ),
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Status;
    use crate::testutil::TempDir;

    fn kernel(d: &TempDir, version: &str, pkg: &str) {
        d.write(&format!("usr/lib/modules/{version}/vmlinuz"), "");
        d.write(&format!("usr/lib/modules/{version}/pkgbase"), pkg);
    }

    #[test]
    fn all_ok() {
        let d = TempDir::new("pre-ok");
        d.write("sys/class/dmi/id/product_name", "MacBook8,1\n");
        d.write("etc/os-release", "NAME=\"CachyOS Linux\"\nID=cachyos\n");
        d.write("etc/default/limine", "");
        kernel(&d, "7.3.8-1-cachyos", "linux-cachyos");
        kernel(&d, "6.18.55-2-cachyos-lts", "linux-cachyos-lts");
        let sys = System::at(d.path());
        assert!(is_supported_model(&sys));
        assert!(check(&sys).iter().all(|f| f.status == Status::Ok));
    }

    #[test]
    fn wrong_machine_and_single_kernel() {
        let d = TempDir::new("pre-bad");
        d.write("sys/class/dmi/id/product_name", "MacBookPro12,1\n");
        d.write("etc/os-release", "ID=\"arch\"\n");
        kernel(&d, "7.3.8-1-cachyos", "linux-cachyos");
        let sys = System::at(d.path());
        assert!(!is_supported_model(&sys));
        let statuses: Vec<_> = check(&sys).iter().map(|f| f.status).collect();
        assert_eq!(
            statuses,
            [Status::Error, Status::Error, Status::Error, Status::Warning]
        );
    }
}
