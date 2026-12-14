//! Installed CachyOS kernels and the running one.

use crate::system::System;

/// One kernel found under `/usr/lib/modules/<version>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kernel {
    /// Folder name, for example `7.3.8-1-cachyos`.
    pub version: String,
    /// Package that owns it, for example `linux-cachyos-lts`.
    pub pkgbase: String,
}

/// Kernels that have a `vmlinuz` and a `pkgbase` starting with `linux-cachyos`.
/// Leftover module folders from removed kernels have no `vmlinuz` and are skipped.
pub fn installed(sys: &System) -> Vec<Kernel> {
    sys.list_dir("/usr/lib/modules")
        .into_iter()
        .filter_map(|version| {
            let dir = format!("/usr/lib/modules/{version}");
            if !sys.is_file(&format!("{dir}/vmlinuz")) {
                return None;
            }
            let pkgbase = sys.read(&format!("{dir}/pkgbase"))?.trim().to_string();
            pkgbase
                .starts_with("linux-cachyos")
                .then_some(Kernel { version, pkgbase })
        })
        .collect()
}

/// Version of the running kernel, read from `/proc/sys/kernel/osrelease`.
pub fn running(sys: &System) -> Option<String> {
    sys.read("/proc/sys/kernel/osrelease")
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn finds_cachyos_kernels_only() {
        let d = TempDir::new("kernels");
        d.write("usr/lib/modules/7.3.8-1-cachyos/vmlinuz", "");
        d.write("usr/lib/modules/7.3.8-1-cachyos/pkgbase", "linux-cachyos\n");
        d.write("usr/lib/modules/6.18.55-2-cachyos-lts/vmlinuz", "");
        d.write(
            "usr/lib/modules/6.18.55-2-cachyos-lts/pkgbase",
            "linux-cachyos-lts\n",
        );
        d.write("usr/lib/modules/7.3.0-2-cachyos/modules.dep", ""); // leftover, no vmlinuz
        d.write("usr/lib/modules/6.12.1-arch1/vmlinuz", "");
        d.write("usr/lib/modules/6.12.1-arch1/pkgbase", "linux\n");
        d.write("proc/sys/kernel/osrelease", "7.3.8-1-cachyos\n");
        let sys = System::at(d.path());
        let versions: Vec<_> = installed(&sys).into_iter().map(|k| k.version).collect();
        assert_eq!(versions, ["6.18.55-2-cachyos-lts", "7.3.8-1-cachyos"]);
        assert_eq!(running(&sys).as_deref(), Some("7.3.8-1-cachyos"));
    }
}
