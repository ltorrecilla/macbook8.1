//! FaceTime HD camera (Broadcom PCIe `14e4:1570`).
//!
//! Needs the out-of-tree `facetimehd` driver, built by DKMS for every kernel,
//! plus firmware 5.60.0 and the sensor calibration file `1675_01XX.dat` in
//! `/usr/lib/firmware/facetimehd`. DKMS rebuilds the driver after a kernel
//! update when that kernel's headers package is installed; a missing headers
//! package or a failed build leaves the camera dead after the next reboot.
//!
//! Install (`ltmb install camera`, as root) fetches pinned upstream commits with
//! git, extracts the firmware from Apple's macOS 10.12.6 update with the
//! upstream extractor, checks both firmware checksums, registers the driver
//! with DKMS and builds it for every kernel that has headers. An existing
//! install made by hand or by a package is never taken over: only missing
//! pieces are added, and uninstall removes only what this tool added.

use sha2::{Digest, Sha256};

use crate::components::keyboard::headers_package;
use crate::kernels;
use crate::manifest::{ComponentRecord, Manifest, MANIFEST_PATH};
use crate::status::{Finding, Report, Status};
use crate::system::System;

const ITEM: &str = "Camera";
const MODULE: &str = "facetimehd";
const FW_DIR: &str = "/usr/lib/firmware/facetimehd";
/// Firmware 5.60.0 and calibration, as extracted by facetimehd-firmware
/// 60ee21228d9ca00a7bd84fdaefaff00a81f1db91 (the earlier camera-common.sh script).
#[cfg(not(test))]
const FIRMWARE: [(&str, &str); 2] = [
    (
        "firmware.bin",
        "240ef2e991f1d089d8228ce11d92b66bfa4b3d7289ec4fee228b64a713024330",
    ),
    (
        "1675_01XX.dat",
        "b7a38aef2755721bb28c92d84a15654b17e9fb3b0a0f088a384a981fc8fe16d6",
    ),
];
/// Tests use stand-in contents ("test firmware", "test calibration").
#[cfg(test)]
const FIRMWARE: [(&str, &str); 2] = [
    (
        "firmware.bin",
        "ef7dbbe324eab86ab67a198f95b46d7fbf79d5ebf4a4c2c72fc7da9d724aac96",
    ),
    (
        "1675_01XX.dat",
        "45e7b38d274b8df24f0a3ce4ec016cb556c67efa9bfdc8f720255743c9cadd53",
    ),
];

/// True when the FaceTime HD PCI device is present.
pub fn present(sys: &System) -> bool {
    sys.list_dir("/sys/bus/pci/devices").iter().any(|d| {
        let base = format!("/sys/bus/pci/devices/{d}");
        sys.read(&format!("{base}/vendor"))
            .as_deref()
            .map(str::trim)
            == Some("0x14e4")
            && sys
                .read(&format!("{base}/device"))
                .as_deref()
                .map(str::trim)
                == Some("0x1570")
    })
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// One row in the details table: a firmware file or a kernel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub status: Status,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// Driver built for at least one kernel and firmware present.
    pub installed: bool,
    /// Now: module loaded and video device present.
    pub running: Finding,
    pub notes: Vec<Finding>,
    pub firmware: Vec<Row>,
    pub kernels: Vec<Row>,
}

impl State {
    pub fn findings(&self) -> Vec<Finding> {
        let mut out = self.notes.clone();
        out.push(self.running.clone());
        out.extend(
            self.firmware
                .iter()
                .chain(&self.kernels)
                .map(|r| Finding::new(r.status, ITEM, format!("{}: {}", r.label, r.reason))),
        );
        out
    }
}

/// DKMS puts the module in `updates/dkms` (Arch) or the `extra` folder named in dkms.conf.
fn built_for(sys: &System, version: &str) -> bool {
    ["updates/dkms", "extra"].iter().any(|sub| {
        sys.list_dir(&format!("/usr/lib/modules/{version}/{sub}"))
            .iter()
            .any(|f| f == &format!("{MODULE}.ko") || f.starts_with(&format!("{MODULE}.ko.")))
    })
}

/// Read-only check; `None` when this MacBook has no FaceTime HD camera.
pub fn state(sys: &System) -> Option<State> {
    if !present(sys) {
        return None;
    }
    let mut notes = Vec::new();

    let firmware: Vec<Row> = FIRMWARE
        .iter()
        .map(|(name, hash)| {
            let path = format!("{FW_DIR}/{name}");
            let (status, reason) = match sys.read_bytes(&path) {
                Some(bytes) if sha256_hex(&bytes) == *hash => {
                    (Status::Ok, "present, checksum matches.".to_string())
                }
                Some(_) => (
                    Status::Error,
                    "present but not the expected version 5.60.0. Reinstall the camera firmware."
                        .to_string(),
                ),
                None if sys.exists(&format!("{path}.zst")) || sys.exists(&format!("{path}.xz")) => {
                    (
                        Status::Warning,
                        "present compressed, checksum not checked.".to_string(),
                    )
                }
                None if sys.exists(&path) => (
                    Status::Warning,
                    format!("{path} is not readable. Run `sudo ltmb check`."),
                ),
                None => (
                    Status::Error,
                    format!("missing from {FW_DIR}. The camera cannot start without it."),
                ),
            };
            Row {
                label: (*name).to_string(),
                status,
                reason,
            }
        })
        .collect();

    let running_version = kernels::running(sys);
    let all = kernels::installed(sys);
    let kernel_rows: Vec<Row> = all
        .iter()
        .map(|k| {
            let running = running_version.as_deref() == Some(k.version.as_str());
            let label = if running { format!("{} (running)", k.version) } else { k.version.clone() };
            let (status, reason) = if built_for(sys, &k.version) {
                (Status::Ok, "driver built by DKMS.".to_string())
            } else if !sys.exists(&format!("/usr/lib/modules/{}/build/Makefile", k.version)) {
                (
                    Status::Error,
                    format!(
                        "driver not built, headers missing. Install {}; DKMS then builds it.",
                        headers_package(k)
                    ),
                )
            } else {
                (
                    Status::Error,
                    format!(
                        "driver not built although headers are installed. Run `sudo dkms autoinstall -k {}` and read its log.",
                        k.version
                    ),
                )
            };
            Row { label, status, reason }
        })
        .collect();

    let installed = kernel_rows.iter().any(|r| r.status == Status::Ok)
        || firmware.iter().any(|r| r.status != Status::Error);
    if !sys.has_tool("dkms") && installed {
        notes.push(Finding::error(
            ITEM,
            "dkms is not installed, so kernel updates will not rebuild the driver. Install dkms.",
        ));
    }

    let loaded = sys.exists(&format!("/sys/module/{MODULE}"));
    let video = !sys.list_dir("/sys/class/video4linux").is_empty();
    let running = match (loaded, video) {
        (true, true) => Finding::ok(ITEM, "driver loaded, camera available as a video device."),
        (true, false) => Finding::warning(
            ITEM,
            "driver loaded but no video device. Check `journalctl -k -g facetimehd`.",
        ),
        (false, _) if installed => Finding::warning(
            ITEM,
            format!("driver not loaded. Run `sudo modprobe {MODULE}` or reboot."),
        ),
        (false, _) => Finding::error(
            ITEM,
            "driver not installed, the camera does not work. Run `sudo ltmb install camera`.",
        ),
    };

    Some(State {
        installed,
        running,
        notes,
        firmware,
        kernels: kernel_rows,
    })
}

pub fn check(sys: &System) -> Vec<Finding> {
    state(sys).map(|s| s.findings()).unwrap_or_default()
}

// ---- Install and uninstall ---------------------------------------------------

const ID: &str = "camera";
pub const DKMS_VERSION: &str = "0.7.0.1";
const DRIVER_URL: &str = "https://github.com/patjak/facetimehd";
/// Release 0.7.2 (adds Linux 7.2 support); its dkms.conf still says 0.7.0.1.
const DRIVER_COMMIT: &str = "54fb8f25fcf76d4d5af682875f044dc0b6fa0b65";
const FIRMWARE_URL: &str = "https://github.com/patjak/facetimehd-firmware";
const FIRMWARE_COMMIT: &str = "60ee21228d9ca00a7bd84fdaefaff00a81f1db91";
const SRC_DIR: &str = "/usr/src/facetimehd-0.7.0.1";
const DKMS_DIR: &str = "/var/lib/dkms/facetimehd";
/// Programs the install needs, with the Arch package that has them.
const TOOLS: [(&str, &str); 8] = [
    ("git", "git"),
    ("make", "make"),
    ("gcc", "gcc"),
    ("curl", "curl"),
    ("xzcat", "xz"),
    ("hexdump", "util-linux"),
    ("sha256sum", "coreutils"),
    ("dkms", "dkms"),
];

/// Runs an external program: (program, arguments, working folder). `None` on a
/// copy of the system files.
pub type Run<'a> = dyn FnMut(&str, &[&str], Option<&str>) -> Result<(), String> + 'a;
pub type Runner<'a> = Option<&'a mut Run<'a>>;

fn firmware_ok(sys: &System, name: &str, hash: &str) -> bool {
    sys.read_bytes(&format!("{FW_DIR}/{name}"))
        .is_some_and(|b| sha256_hex(&b) == hash)
}

/// Kernels that have headers (DKMS can build for them) but no built driver.
fn kernels_to_build(sys: &System) -> Vec<String> {
    kernels::installed(sys)
        .into_iter()
        .filter(|k| sys.exists(&format!("/usr/lib/modules/{}/build/Makefile", k.version)))
        .filter(|k| !built_for(sys, &k.version))
        .map(|k| k.version)
        .collect()
}

/// Kernels without headers: the driver cannot be built for them.
fn kernels_without_headers(sys: &System) -> Vec<kernels::Kernel> {
    kernels::installed(sys)
        .into_iter()
        .filter(|k| !sys.exists(&format!("/usr/lib/modules/{}/build/Makefile", k.version)))
        .filter(|k| !built_for(sys, &k.version))
        .collect()
}

/// What install would do; also the refusals (missing tools, headers).
struct Plan {
    firmware: bool,
    source: bool,
    build: Vec<String>,
    blockers: Vec<String>,
}

fn plan(sys: &System) -> Result<Plan, String> {
    if !present(sys) {
        return Err("no FaceTime HD camera (PCI 14e4:1570) in this MacBook".to_string());
    }
    let firmware = FIRMWARE.iter().any(|(n, h)| !firmware_ok(sys, n, h));
    let source = !sys.exists(SRC_DIR);
    let build = kernels_to_build(sys);
    let mut blockers = Vec::new();
    if firmware || source || !build.is_empty() {
        let missing: Vec<&str> = TOOLS
            .iter()
            .filter(|(t, _)| !sys.has_tool(t))
            .map(|(_, p)| *p)
            .collect();
        if !missing.is_empty() {
            blockers.push(format!(
                "missing programs. Install them first: `sudo pacman -S --needed {}`",
                missing.join(" ")
            ));
        }
    }
    if source && build.is_empty() {
        let none: Vec<String> = kernels_without_headers(sys)
            .iter()
            .map(headers_package)
            .collect();
        if !none.is_empty() {
            blockers.push(format!(
                "no kernel headers to build the driver against. Install {} first",
                none.join(" and ")
            ));
        }
    }
    if firmware {
        for (name, hash) in FIRMWARE {
            let path = format!("{FW_DIR}/{name}");
            if sys.exists(&path) && !firmware_ok(sys, name, hash) {
                blockers.push(format!(
                    "{path} exists with other contents. Move it away first; it is not overwritten"
                ));
            }
        }
    }
    if source && sys.exists(DKMS_DIR) {
        blockers.push(format!(
            "DKMS already knows another facetimehd version ({DKMS_DIR}). Remove it with `sudo dkms remove facetimehd/<version> --all` first"
        ));
    }
    Ok(Plan {
        firmware,
        source,
        build,
        blockers,
    })
}

/// What install or uninstall would change, for the check-before-acting dialog.
pub fn preview(sys: &System, install: bool) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if install {
        let p = plan(sys)?;
        if !p.blockers.is_empty() {
            return Err(format!("{}.", p.blockers.join(". ")));
        }
        if p.firmware {
            out.push("Download firmware 5.60.0 from Apple's macOS 10.12.6 update (about 30 MB) with the pinned facetimehd-firmware extractor, check its checksums and copy firmware.bin and 1675_01XX.dat to /usr/lib/firmware/facetimehd.".to_string());
        }
        if p.source {
            out.push(format!(
                "Download the facetimehd driver (release 0.7.2, commit {}) to {SRC_DIR} and register it with DKMS.",
                &DRIVER_COMMIT[..12]
            ));
        }
        for k in &p.build {
            out.push(format!("Build the driver for {k} (takes a minute)."));
        }
        if !out.is_empty() {
            out.push("Load the driver. Needs an internet connection.".to_string());
            if !Manifest::load(sys)?.components.contains_key(ID) {
                out.push(format!("Record what was added in {MANIFEST_PATH}."));
            }
        }
        return Ok(out);
    }
    let Some(r) = Manifest::load(sys)?.components.get(ID).cloned() else {
        return Ok(out);
    };
    if !r.dkms.is_empty() {
        out.push("Unload the driver (close camera apps first).".to_string());
        out.push(format!("Remove the driver from DKMS and delete {SRC_DIR}."));
    }
    for f in &r.files {
        out.push(format!("Delete {f}."));
    }
    out.push(
        "Anything that was there before this app (installed by hand or by a package) stays."
            .to_string(),
    );
    Ok(out)
}

/// Fetch one pinned commit with git into `dir` and check it really is that commit.
fn fetch(sys: &System, run: &mut Run, url: &str, commit: &str, dir: &str) -> Result<(), String> {
    let real = sys.path(dir).to_string_lossy().into_owned();
    run("git", &["init", "-q", &real], None)?;
    run(
        "git",
        &["-C", &real, "fetch", "-q", "--depth", "1", url, commit],
        None,
    )
    .map_err(|e| format!("{e}. Check the internet connection"))?;
    run(
        "git",
        &["-C", &real, "checkout", "-q", "--detach", "FETCH_HEAD"],
        None,
    )?;
    let head = sys.read(&format!("{dir}/.git/HEAD")).unwrap_or_default();
    if head.trim() != commit {
        return Err(format!("downloaded {url} is not commit {commit}"));
    }
    Ok(())
}

/// Install the camera driver and firmware. Safe to run again.
pub fn install(
    sys: &System,
    now: u64,
    mut runner: Runner,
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
    let p = match plan(sys) {
        Ok(p) => p,
        Err(e) => {
            report.refuse(ITEM, e, emit);
            return (report, false);
        }
    };
    if !p.blockers.is_empty() {
        for b in p.blockers {
            report.refuse(ITEM, b, emit);
        }
        return (report, false);
    }
    if !p.firmware && !p.source && p.build.is_empty() {
        report.push_emit(
            Finding::ok(
                ITEM,
                "driver and firmware already in place, nothing to change.",
            ),
            emit,
        );
        return (report, false);
    }
    let Some(run) = runner.as_mut() else {
        report.push_emit(
            Finding::warning(ITEM, "nothing installed, because this is a copy of the system files (downloads and builds need the real system)."),
            emit,
        );
        return (report, false);
    };

    let mut record = manifest
        .components
        .get(ID)
        .cloned()
        .unwrap_or(ComponentRecord {
            installed_at: now,
            ..Default::default()
        });
    let mut changed = false;
    let work = format!("/var/tmp/lt-macbook81-camera-{now}-{}", std::process::id());
    if let Err(e) = sys.create_private_dir(&work) {
        report.push_emit(
            Finding::error(
                ITEM,
                format!("cannot create {work}: {e}. Nothing was changed."),
            ),
            emit,
        );
        return (report, false);
    }

    let result = (|| -> Result<(), String> {
        if p.firmware {
            report.push_emit(
                Finding::ok(
                    ITEM,
                    "downloading and extracting firmware 5.60.0, please wait...",
                ),
                emit,
            );
            let dir = format!("{work}/firmware");
            fetch(sys, &mut **run, FIRMWARE_URL, FIRMWARE_COMMIT, &dir)?;
            let real = sys.path(&dir).to_string_lossy().into_owned();
            run("make", &["-C", &real, "FW_VER=5.60.0"], None)
                .map_err(|e| format!("firmware extraction failed: {e}"))?;
            for (name, hash) in FIRMWARE {
                let bytes = sys.read_bytes(&format!("{dir}/{name}")).unwrap_or_default();
                if sha256_hex(&bytes) != hash {
                    return Err(format!(
                        "extracted {name} has the wrong checksum; nothing was installed from it"
                    ));
                }
            }
            for (name, hash) in FIRMWARE {
                let target = format!("{FW_DIR}/{name}");
                if firmware_ok(sys, name, hash) {
                    continue;
                }
                let bytes = sys.read_bytes(&format!("{dir}/{name}")).unwrap_or_default();
                sys.write_bytes(&target, &bytes, 0o644)
                    .map_err(|e| format!("cannot write {target}: {e}"))?;
                if !record.files.contains(&target) {
                    record.files.push(target.clone());
                }
                changed = true;
                report.push_emit(
                    Finding::ok(ITEM, format!("installed {target}, checksum matches.")),
                    emit,
                );
            }
        }
        if p.source {
            report.push_emit(
                Finding::ok(ITEM, "downloading the facetimehd driver..."),
                emit,
            );
            let dir = format!("{work}/driver");
            fetch(sys, &mut **run, DRIVER_URL, DRIVER_COMMIT, &dir)?;
            let conf = sys.read(&format!("{dir}/dkms.conf")).unwrap_or_default();
            if !conf
                .lines()
                .any(|l| l.trim() == format!("PACKAGE_VERSION={DKMS_VERSION}"))
            {
                return Err(format!(
                    "the driver's dkms.conf does not say version {DKMS_VERSION}"
                ));
            }
            sys.copy_tree(&dir, SRC_DIR, ".git")
                .map_err(|e| format!("cannot copy the driver to {SRC_DIR}: {e}"))?;
            run("dkms", &["add", "-m", MODULE, "-v", DKMS_VERSION], None)
                .map_err(|e| format!("`dkms add` failed: {e}"))?;
            record.dkms.push(format!("{MODULE}/{DKMS_VERSION}"));
            changed = true;
            report.push_emit(
                Finding::ok(
                    ITEM,
                    format!("driver source in {SRC_DIR}, registered with DKMS."),
                ),
                emit,
            );
        }
        for k in kernels_to_build(sys) {
            report.push_emit(
                Finding::ok(ITEM, format!("building the driver for {k}...")),
                emit,
            );
            run(
                "dkms",
                &["install", "-m", MODULE, "-v", DKMS_VERSION, "-k", &k],
                None,
            )
            .map_err(|e| {
                format!(
                    "building for {k} failed: {e}. Log: {DKMS_DIR}/{DKMS_VERSION}/build/make.log"
                )
            })?;
            changed = true;
            report.push_emit(Finding::ok(ITEM, format!("driver built for {k}.")), emit);
        }
        if !sys.exists(&format!("/sys/module/{MODULE}")) {
            let f = match run("modprobe", &[MODULE], None) {
                Ok(()) => Finding::ok(ITEM, "driver loaded."),
                Err(e) => Finding::warning(
                    ITEM,
                    format!("driver built but not loaded ({e}). Reboot, then check again."),
                ),
            };
            report.push_emit(f, emit);
        }
        Ok(())
    })();
    sys.discard(&work);
    if let Err(e) = result {
        report.push_emit(Finding::error(ITEM, format!("{e}.")), emit);
    }

    if changed {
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
    }
    (report, changed)
}

/// Remove what install added: the DKMS driver it registered and the firmware
/// files it wrote. Anything installed another way stays.
pub fn uninstall(
    sys: &System,
    mut runner: Runner,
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
            Finding::ok(ITEM, "not installed by this app, nothing to do. A driver installed by hand or by a package stays."),
            emit,
        );
        return (report, false);
    };
    if !record.dkms.is_empty() {
        if let Some(run) = runner.as_mut() {
            if sys.exists(&format!("/sys/module/{MODULE}")) {
                if let Err(e) = run("modprobe", &["-r", MODULE], None) {
                    report.push_emit(
                        Finding::error(ITEM, format!("cannot unload the driver ({e}). Close camera apps and try again. Nothing was removed.")),
                        emit,
                    );
                    return (report, false);
                }
            }
            if let Err(e) = run(
                "dkms",
                &["remove", "-m", MODULE, "-v", DKMS_VERSION, "--all"],
                None,
            ) {
                report.push_emit(
                    Finding::error(ITEM, format!("`dkms remove` failed: {e}.")),
                    emit,
                );
                return (report, false);
            }
        }
        match sys.remove_dir_all(SRC_DIR) {
            Ok(()) => report.push_emit(
                Finding::ok(ITEM, format!("driver removed from DKMS and {SRC_DIR}.")),
                emit,
            ),
            Err(e) => report.push_emit(
                Finding::error(ITEM, format!("cannot remove {SRC_DIR}: {e}.")),
                emit,
            ),
        }
    }
    super::remove_files(sys, ITEM, &record.files, &mut report, emit);
    super::forget(sys, &mut manifest, ID, ITEM, &mut report, emit);
    (report, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn machine() -> TempDir {
        let d = TempDir::new("camera");
        d.write("sys/bus/pci/devices/0000:02:00.0/vendor", "0x14e4\n");
        d.write("sys/bus/pci/devices/0000:02:00.0/device", "0x1570\n");
        d.write("proc/sys/kernel/osrelease", "7.3.8-1-cachyos\n");
        for (v, pkg) in [
            ("7.3.8-1-cachyos", "linux-cachyos"),
            ("6.18.67-1-cachyos-lts", "linux-cachyos-lts"),
        ] {
            d.write(&format!("usr/lib/modules/{v}/vmlinuz"), "");
            d.write(&format!("usr/lib/modules/{v}/pkgbase"), pkg);
        }
        d
    }

    #[test]
    fn hashes_known_text() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn no_camera_no_row() {
        let d = TempDir::new("nocam");
        assert!(state(&System::at(d.path())).is_none());
    }

    #[test]
    fn missing_driver_and_firmware() {
        let d = machine();
        let s = state(&System::at(d.path())).unwrap();
        assert!(!s.installed);
        assert_eq!(s.running.status, Status::Error);
        assert!(s.firmware.iter().all(|r| r.status == Status::Error));
        assert!(s.kernels[0].reason.contains("headers missing"));
        assert!(s
            .kernels
            .iter()
            .any(|r| r.reason.contains("linux-cachyos-lts-headers")));
    }

    #[test]
    fn built_for_one_kernel_only() {
        let d = machine();
        d.write(
            "usr/lib/modules/7.3.8-1-cachyos/updates/dkms/facetimehd.ko.zst",
            "",
        );
        d.write("usr/lib/modules/6.18.67-1-cachyos-lts/build/Makefile", "");
        d.write(&format!("{FW_DIR}/firmware.bin"), "not the real firmware");
        d.write("sys/module/facetimehd/refcnt", "0");
        d.write("sys/class/video4linux/video0/name", "x");
        d.write("usr/bin/dkms", "");
        let s = state(&System::at(d.path())).unwrap();
        assert!(s.installed);
        assert_eq!(s.running.status, Status::Ok);
        let by_label = |l: &str| {
            s.kernels
                .iter()
                .find(|r| r.label.starts_with(l))
                .unwrap()
                .clone()
        };
        assert_eq!(by_label("7.3.8").status, Status::Ok);
        assert!(by_label("7.3.8").label.ends_with("(running)"));
        let lts = by_label("6.18");
        assert_eq!(lts.status, Status::Error);
        assert!(lts.reason.contains("dkms autoinstall"));
        assert_eq!(
            s.firmware[0].status,
            Status::Error,
            "wrong firmware contents"
        );
    }

    fn noop(_: &Finding) {}

    /// A machine ready for install: tools present, headers for both kernels.
    fn ready() -> TempDir {
        let d = machine();
        for (t, _) in TOOLS {
            d.write(&format!("usr/bin/{t}"), "");
        }
        for v in ["7.3.8-1-cachyos", "6.18.67-1-cachyos-lts"] {
            d.write(&format!("usr/lib/modules/{v}/build/Makefile"), "");
        }
        d
    }

    /// Stand-in for git, make, dkms and modprobe that does what they would.
    fn fake_runner<'a>(
        root: std::path::PathBuf,
        calls: &'a mut Vec<String>,
        firmware: &'static str,
    ) -> impl FnMut(&str, &[&str], Option<&str>) -> Result<(), String> + 'a {
        move |prog: &str, args: &[&str], _cwd: Option<&str>| {
            calls.push(format!("{prog} {}", args.join(" ")));
            let w = |rel: &str, text: &str| {
                let p = std::path::Path::new(rel);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, text).unwrap();
            };
            match (prog, args) {
                ("git", ["-C", dir, "checkout", ..]) => {
                    let commit = if dir.ends_with("firmware") {
                        FIRMWARE_COMMIT
                    } else {
                        DRIVER_COMMIT
                    };
                    w(&format!("{dir}/.git/HEAD"), &format!("{commit}\n"));
                    if dir.ends_with("driver") {
                        w(
                            &format!("{dir}/dkms.conf"),
                            "PACKAGE_NAME=facetimehd\nPACKAGE_VERSION=0.7.0.1\n",
                        );
                        w(&format!("{dir}/fthd_drv.c"), "");
                    }
                }
                ("make", ["-C", dir, ..]) => {
                    w(&format!("{dir}/firmware.bin"), firmware);
                    w(&format!("{dir}/1675_01XX.dat"), "test calibration");
                }
                ("dkms", ["install", .., k]) => {
                    let p = root.join(format!(
                        "usr/lib/modules/{k}/updates/dkms/facetimehd.ko.zst"
                    ));
                    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                    std::fs::write(p, "").unwrap();
                }
                ("dkms", ["remove", ..]) => {
                    for k in ["7.3.8-1-cachyos", "6.18.67-1-cachyos-lts"] {
                        let _ = std::fs::remove_file(root.join(format!(
                            "usr/lib/modules/{k}/updates/dkms/facetimehd.ko.zst"
                        )));
                    }
                }
                _ => {}
            }
            Ok(())
        }
    }

    #[test]
    fn install_everything_then_uninstall_removes_only_ours() {
        let d = ready();
        let sys = System::at(d.path());
        let p = preview(&sys, true).unwrap();
        assert!(p.iter().any(|l| l.contains("firmware 5.60.0")), "{p:?}");
        assert_eq!(
            p.iter()
                .filter(|l| l.starts_with("Build the driver"))
                .count(),
            2
        );

        let mut calls = Vec::new();
        let mut run = fake_runner(d.path().to_path_buf(), &mut calls, "test firmware");
        let (r, changed) = install(&sys, 7, Some(&mut run), &mut noop);
        assert!(changed);
        assert_eq!(r.exit_code(), 0, "{:?}", r.findings);
        assert!(firmware_ok(&sys, "firmware.bin", FIRMWARE[0].1));
        assert!(sys.exists("/usr/src/facetimehd-0.7.0.1/dkms.conf"));
        assert!(!sys.exists("/usr/src/facetimehd-0.7.0.1/.git"));
        assert!(sys.list_dir("/var/tmp").is_empty(), "work folder removed");
        let s = state(&sys).unwrap();
        assert!(s.kernels.iter().all(|k| k.status == Status::Ok));
        let m = Manifest::load(&sys).unwrap();
        assert_eq!(m.components["camera"].dkms, ["facetimehd/0.7.0.1"]);
        assert_eq!(m.components["camera"].files.len(), 2);
        drop(run);
        assert!(calls.iter().any(|c| c == "modprobe facetimehd"));

        // Second run: nothing to do.
        let (_, again) = install(
            &sys,
            8,
            Some(&mut |_: &str, _: &[&str], _: Option<&str>| panic!("no commands")),
            &mut noop,
        );
        assert!(!again);

        let mut calls2 = Vec::new();
        let mut run2 = fake_runner(d.path().to_path_buf(), &mut calls2, "");
        let (r, changed) = uninstall(&sys, Some(&mut run2), &mut noop);
        assert!(changed, "{:?}", r.findings);
        assert!(!sys.exists("/usr/src/facetimehd-0.7.0.1"));
        assert!(!sys.exists(&format!("{FW_DIR}/firmware.bin")));
    }

    #[test]
    fn existing_manual_install_is_not_taken_over() {
        let d = ready();
        d.write(&format!("{FW_DIR}/firmware.bin"), "test firmware");
        d.write(&format!("{FW_DIR}/1675_01XX.dat"), "test calibration");
        d.write("usr/src/facetimehd-0.7.0.1/dkms.conf", "");
        d.write(
            "usr/lib/modules/7.3.8-1-cachyos/updates/dkms/facetimehd.ko.zst",
            "",
        );
        let sys = System::at(d.path());
        // Only the LTS build is missing.
        let mut calls = Vec::new();
        let mut run = fake_runner(d.path().to_path_buf(), &mut calls, "");
        let (r, changed) = install(&sys, 7, Some(&mut run), &mut noop);
        assert!(changed && r.exit_code() == 0, "{:?}", r.findings);
        drop(run);
        assert_eq!(
            calls[0],
            "dkms install -m facetimehd -v 0.7.0.1 -k 6.18.67-1-cachyos-lts"
        );
        let m = Manifest::load(&sys).unwrap();
        assert!(m.components["camera"].dkms.is_empty() && m.components["camera"].files.is_empty());
        // Uninstall leaves the manual install alone.
        uninstall(&sys, None, &mut noop);
        assert!(sys.exists("/usr/src/facetimehd-0.7.0.1/dkms.conf"));
        assert!(sys.exists(&format!("{FW_DIR}/firmware.bin")));
    }

    #[test]
    fn refuses_without_tools_and_on_bad_firmware() {
        let d = machine();
        d.write("usr/lib/modules/7.3.8-1-cachyos/build/Makefile", "");
        let sys = System::at(d.path());
        let e = preview(&sys, true).unwrap_err();
        assert!(
            e.contains("pacman -S --needed git make gcc curl xz util-linux coreutils dkms"),
            "{e}"
        );

        let d = ready();
        let sys = System::at(d.path());
        let mut calls = Vec::new();
        let mut run = fake_runner(d.path().to_path_buf(), &mut calls, "tampered");
        let (r, _) = install(&sys, 7, Some(&mut run), &mut noop);
        assert_eq!(r.exit_code(), 2);
        assert!(r
            .findings
            .iter()
            .any(|f| f.message.contains("wrong checksum")));
        assert!(!sys.exists(&format!("{FW_DIR}/firmware.bin")));
        assert!(
            !sys.exists("/usr/src/facetimehd-0.7.0.1"),
            "stops before the driver"
        );
    }
}
