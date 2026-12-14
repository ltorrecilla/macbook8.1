//! Sleep (deep sleep, S3).
//!
//! CachyOS on the MacBook8,1 sleeps in `s2idle` by default. That mode has no
//! real low-power state on this chip, so a closed lid drains the battery
//! (about 4 W measured). Deep sleep (S3) works, but it wipes the private
//! registers (clock and reset, BAR0 + 0x800) of two Intel LPSS controllers:
//! the SPI one behind the keyboard and trackpad (00:15.4, 8086:9ce6) and the
//! UART behind Bluetooth (00:15.5, 8086:9ce3). Neither the firmware nor the
//! drivers restore them, so all three are dead after waking.
//!
//! The fix is the small kernel module `lt_lpss_restore` (assets/sleep): it
//! saves those registers just before sleep and writes them back first thing on
//! wake. Install builds it with DKMS for every kernel, loads it at boot, and
//! tells systemd to use deep sleep (`MemorySleepMode=deep`). The Limine boot
//! line is not touched.

use crate::components::audio::{self, Exec};
use crate::components::camera::Row;
use crate::components::keyboard::headers_package;
use crate::kernels;
use crate::manifest::{ComponentRecord, Manifest, MANIFEST_PATH};
use crate::status::{Finding, Report, Status};
use crate::system::System;

const ITEM: &str = "Sleep";
const ID: &str = "sleep";
pub const PACKAGE: &str = "lt-lpss-restore";
pub const VERSION: &str = "0.1.0";
const MODULE: &str = "lt_lpss_restore";
const SRC_DIR: &str = "/usr/src/lt-lpss-restore-0.1.0";
const SOURCES: [(&str, &str); 3] = [
    (
        "lt_lpss_restore.c",
        include_str!("../../../../assets/sleep/lpss-restore/lt_lpss_restore.c"),
    ),
    (
        "Makefile",
        include_str!("../../../../assets/sleep/lpss-restore/Makefile"),
    ),
    (
        "dkms.conf",
        include_str!("../../../../assets/sleep/lpss-restore/dkms.conf"),
    ),
];
pub const LOAD_PATH: &str = "/etc/modules-load.d/lt-macbook81-sleep.conf";
const LOAD_CONF: &str = "\
# LT Macbook 8.1 (ltmb install sleep): restore the keyboard, trackpad and
# Bluetooth controllers after deep sleep.
lt_lpss_restore
";
pub const SLEEP_PATH: &str = "/etc/systemd/sleep.conf.d/lt-macbook81-sleep.conf";
const SLEEP_CONF: &str = "\
# LT Macbook 8.1 (ltmb install sleep): use deep sleep (S3). s2idle drains the
# battery on this MacBook. Needs the lt_lpss_restore module.
[Sleep]
MemorySleepMode=deep
";
/// `MemorySleepMode=` exists since systemd 256.
const MIN_SYSTEMD: u32 = 256;
const SLEEP_DIRS: [&str; 3] = [
    "/usr/lib/systemd/sleep.conf.d",
    "/run/systemd/sleep.conf.d",
    "/etc/systemd/sleep.conf.d",
];
const TOOLS: [(&str, &str); 3] = [("dkms", "dkms"), ("make", "make"), ("modprobe", "kmod")];

/// True when the keyboard's SPI controller (Wildcat Point-LP GSPI1) is present.
pub fn present(sys: &System) -> bool {
    sys.list_dir("/sys/bus/pci/devices").iter().any(|d| {
        let id = |f: &str| sys.read(&format!("/sys/bus/pci/devices/{d}/{f}"));
        id("vendor").is_some_and(|v| v.trim() == "0x8086")
            && id("device").is_some_and(|v| v.trim() == "0x9ce6")
    })
}

fn registered(sys: &System) -> bool {
    sys.exists_or_link(&format!("/var/lib/dkms/{PACKAGE}/{VERSION}/source"))
}

fn built(sys: &System, version: &str) -> bool {
    audio::module_built(sys, version, MODULE)
}

fn loaded(sys: &System) -> bool {
    sys.exists(&format!("/sys/module/{MODULE}"))
}

/// systemd's version, from the name of its shared library.
fn systemd_version(sys: &System) -> Option<u32> {
    sys.list_dir("/usr/lib/systemd").iter().find_map(|f| {
        f.strip_prefix("libsystemd-shared-")?
            .split(['.', '-'])
            .next()?
            .parse()
            .ok()
    })
}

/// The `MemorySleepMode=` systemd uses: the last one set in `sleep.conf` and
/// its drop-ins, read in systemd's order (drop-ins sorted by name, `/etc` wins).
pub fn memory_sleep_mode(sys: &System) -> Option<String> {
    let mut files = vec!["/etc/systemd/sleep.conf".to_string()];
    let mut drop_ins: Vec<(String, String)> = Vec::new();
    for dir in SLEEP_DIRS {
        for f in sys.list_dir(dir) {
            if f.ends_with(".conf") {
                drop_ins.retain(|(name, _)| name != &f);
                drop_ins.push((f.clone(), format!("{dir}/{f}")));
            }
        }
    }
    drop_ins.sort();
    files.extend(drop_ins.into_iter().map(|(_, p)| p));
    let mut mode = None;
    for f in files {
        let Some(text) = sys.read(&f) else { continue };
        let mut in_sleep = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                in_sleep = line == "[Sleep]";
            } else if in_sleep {
                if let Some(v) = line.strip_prefix("MemorySleepMode=") {
                    mode = Some(v.trim().to_string());
                }
            }
        }
    }
    mode.filter(|m| !m.is_empty())
}

/// The kernel's current choice in `/sys/power/mem_sleep` (the one in brackets).
fn kernel_mode(sys: &System) -> Option<String> {
    let text = sys.read("/sys/power/mem_sleep")?;
    text.split_whitespace()
        .find(|w| w.starts_with('['))
        .map(|w| w.trim_matches(['[', ']']).to_string())
}

/// True when a sleep would use deep sleep: systemd is told to, or the kernel
/// already defaults to it.
fn deep_sleep(sys: &System) -> bool {
    match memory_sleep_mode(sys) {
        Some(m) => m.split_whitespace().next() == Some("deep"),
        None => kernel_mode(sys).as_deref() == Some("deep"),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// Module registered with DKMS or built for some kernel.
    pub installed: bool,
    /// Now: which sleep mode is used and whether wake-up is covered.
    pub running: Finding,
    pub notes: Vec<Finding>,
    pub kernels: Vec<Row>,
}

impl State {
    pub fn findings(&self) -> Vec<Finding> {
        let mut out = self.notes.clone();
        out.push(self.running.clone());
        out.extend(
            self.kernels
                .iter()
                .map(|r| Finding::new(r.status, ITEM, format!("{}: {}", r.label, r.reason))),
        );
        out
    }
}

/// Read-only check; `None` on another model or without the SPI controller.
pub fn state(sys: &System) -> Option<State> {
    if !crate::preflight::is_supported_model(sys) || !present(sys) {
        return None;
    }
    let all = kernels::installed(sys);
    let installed = registered(sys) || all.iter().any(|k| built(sys, &k.version));
    let deep = deep_sleep(sys);
    let is_loaded = loaded(sys);
    let running = match (deep, is_loaded) {
        (true, true) => Finding::ok(
            ITEM,
            "deep sleep in use; keyboard, trackpad and Bluetooth are restored on wake.",
        ),
        (true, false) => Finding::error(
            ITEM,
            "deep sleep is set but lt_lpss_restore is not loaded, so the keyboard, trackpad and Bluetooth stay dead after waking. Run `sudo ltmb install sleep`.",
        ),
        (false, _) if installed => Finding::warning(
            ITEM,
            "light sleep (s2idle) in use although the restore module is installed, so a closed lid drains the battery. Run `sudo ltmb install sleep`.",
        ),
        (false, _) => Finding::warning(
            ITEM,
            "light sleep (s2idle) in use, so a closed lid drains the battery (about 4 W). Run `sudo ltmb install sleep` for deep sleep.",
        ),
    };
    let kernels: Vec<Row> = if installed {
        all.iter()
            .map(|k| {
                let v = &k.version;
                let (status, reason) = if built(sys, v) {
                    (Status::Ok, "restore module built.".to_string())
                } else if !audio::has_headers(sys, v) {
                    (
                        Status::Error,
                        format!(
                            "restore module not built, headers missing. Install {}, then run `sudo ltmb install sleep`.",
                            headers_package(k)
                        ),
                    )
                } else {
                    (
                        Status::Error,
                        "restore module not built. Run `sudo ltmb install sleep`.".to_string(),
                    )
                };
                Row {
                    label: v.clone(),
                    status,
                    reason,
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut kernels = kernels;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    kernels.extend(last_sleep_row(sys, now));
    let mut notes = Vec::new();
    if installed && !is_loaded && !deep {
        // Covered by `running` when deep sleep is set.
        notes.push(Finding::warning(
            ITEM,
            "lt_lpss_restore is not loaded. It loads at the next boot, or run `sudo modprobe lt_lpss_restore`.",
        ));
    }
    Some(State {
        installed,
        running,
        notes,
        kernels,
    })
}

pub fn check(sys: &System) -> Vec<Finding> {
    state(sys).map(|s| s.findings()).unwrap_or_default()
}

// ---- Battery log -------------------------------------------------------------

/// One line per sleep and wake, written by the systemd-sleep hook
/// (`ltmb sleep-log pre|post <kind>`), so the battery drain of every sleep can
/// be read later. Tab separated: unix time, phase, kind, charge (µAh),
/// voltage (µV), capacity (%), battery status.
pub const LOG_PATH: &str = "/var/log/lt-macbook81/sleep.log";
const BATTERY: &str = "/sys/class/power_supply/BAT0";
const LOG_KEEP: usize = 1000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    pub time: u64,
    pub phase: String,
    pub kind: String,
    pub charge: Option<u64>,
    pub voltage: Option<u64>,
    pub capacity: Option<u64>,
    pub status: String,
}

fn battery_value(sys: &System, name: &str) -> Option<u64> {
    sys.read(&format!("{BATTERY}/{name}"))?.trim().parse().ok()
}

fn opt(v: Option<u64>) -> String {
    v.map(|n| n.to_string()).unwrap_or_else(|| "-".to_string())
}

/// Append one entry with the battery's state now. Keeps the last
/// [`LOG_KEEP`] lines.
pub fn log_event(sys: &System, phase: &str, kind: &str, now: u64) -> Result<(), String> {
    if !matches!(phase, "pre" | "post") {
        return Err(format!("unknown phase {phase}, expected pre or post"));
    }
    let kind: String = kind
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect();
    let status = sys
        .read(&format!("{BATTERY}/status"))
        .map(|s| s.trim().replace(char::is_whitespace, "_"))
        .unwrap_or_else(|| "-".to_string());
    let line = format!(
        "{now}\t{phase}\t{kind}\t{}\t{}\t{}\t{status}\n",
        opt(battery_value(sys, "charge_now")),
        opt(battery_value(sys, "voltage_now")),
        opt(battery_value(sys, "capacity")),
    );
    let mut text = sys.read(LOG_PATH).unwrap_or_default();
    text.push_str(&line);
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(LOG_KEEP);
    let kept = lines[start..].join("\n") + "\n";
    sys.write_file(LOG_PATH, &kept, 0o644)
        .map_err(|e| format!("cannot write {LOG_PATH}: {e}"))
}

pub fn read_log(sys: &System) -> Vec<LogEntry> {
    let num = |s: &str| s.parse().ok();
    sys.read(LOG_PATH)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            if f.len() != 7 {
                return None;
            }
            Some(LogEntry {
                time: f[0].parse().ok()?,
                phase: f[1].to_string(),
                kind: f[2].to_string(),
                charge: num(f[3]),
                voltage: num(f[4]),
                capacity: num(f[5]),
                status: f[6].to_string(),
            })
        })
        .collect()
}

/// One sleep: its start and, when it woke up normally, its end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SleepRecord {
    pub start: LogEntry,
    pub end: Option<LogEntry>,
}

/// Pair each `pre` with the `post` that follows it. A `pre` followed by
/// another `pre` (or nothing) never woke up normally.
pub fn sleeps(entries: &[LogEntry]) -> Vec<SleepRecord> {
    let mut out: Vec<SleepRecord> = Vec::new();
    for e in entries {
        match e.phase.as_str() {
            "pre" => out.push(SleepRecord {
                start: e.clone(),
                end: None,
            }),
            "post" => {
                if let Some(last) = out.last_mut().filter(|r| r.end.is_none()) {
                    last.end = Some(e.clone());
                }
            }
            _ => {}
        }
    }
    out
}

pub fn duration_text(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min", s / 60),
        s => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}

/// Charge used (mAh) and average power (W) over a sleep, when both ends have
/// readings and it lasted at least a minute.
pub fn drain(r: &SleepRecord) -> Option<(f64, f64, u64)> {
    let end = r.end.as_ref()?;
    let secs = end.time.checked_sub(r.start.time)?;
    let (c0, c1) = (r.start.charge? as f64, end.charge? as f64);
    let volts = match (r.start.voltage, end.voltage) {
        (Some(a), Some(b)) => (a + b) as f64 / 2.0 / 1e6,
        (Some(a), None) | (None, Some(a)) => a as f64 / 1e6,
        (None, None) => return None,
    };
    if secs < 60 {
        return None;
    }
    let used_mah = (c0 - c1) / 1000.0;
    let watts = used_mah / 1000.0 * volts / (secs as f64 / 3600.0);
    Some((used_mah, watts, secs))
}

/// The "Last sleep" row for the check, from the newest sleep in the log.
fn last_sleep_row(sys: &System, now: u64) -> Option<Row> {
    let all = sleeps(&read_log(sys));
    let r = all.last()?;
    let ago = duration_text(now.saturating_sub(r.start.time));
    let kind = &r.start.kind;
    let (status, reason) = match (&r.end, drain(r)) {
        (None, _) => (
            Status::Warning,
            format!("a {kind} started {ago} ago never woke up normally (the laptop was forced off or crashed). `ltmb sleep-log` lists every sleep."),
        ),
        (Some(_), Some((mah, watts, secs))) => {
            let on_battery = r.start.status == "Discharging";
            let text = format!(
                "{kind} for {}, {mah:.0} mAh used (about {watts:.2} W){}, ended {} ago.",
                duration_text(secs),
                if on_battery { "" } else { ", on the charger" },
                duration_text(now.saturating_sub(r.end.as_ref().map(|e| e.time).unwrap_or(now)))
            );
            if on_battery && kind == "suspend" && secs >= 1800 && watts > 1.0 {
                (Status::Warning, format!("{text} That is high for deep sleep; check that deep sleep is in use."))
            } else {
                (Status::Ok, text)
            }
        }
        (Some(e), None) => (
            Status::Ok,
            format!("{kind} for {}, too short or no battery reading to measure the drain.", duration_text(e.time.saturating_sub(r.start.time))),
        ),
    };
    Some(Row {
        label: "Last sleep".to_string(),
        status,
        reason,
    })
}

/// Text table of the logged sleeps, newest last, for `ltmb sleep-log`.
pub fn history_text(sys: &System, now: u64) -> String {
    let all = sleeps(&read_log(sys));
    if all.is_empty() {
        return format!("No sleeps logged yet ({LOG_PATH}).\n");
    }
    let mut out = String::from(
        "Started      Kind                     Length       Used      Power   Battery\n",
    );
    for r in all.iter().rev().take(20).rev() {
        let started = format!("{} ago", duration_text(now.saturating_sub(r.start.time)));
        let (length, used, power) = match (&r.end, drain(r)) {
            (None, _) => ("no wake".to_string(), "-".to_string(), "-".to_string()),
            (Some(_), Some((mah, w, secs))) => (
                duration_text(secs),
                format!("{mah:.0} mAh"),
                format!("{w:.2} W"),
            ),
            (Some(e), None) => (
                duration_text(e.time.saturating_sub(r.start.time)),
                "-".to_string(),
                "-".to_string(),
            ),
        };
        let battery = match (r.start.capacity, r.end.as_ref().and_then(|e| e.capacity)) {
            (Some(a), Some(b)) => format!("{a}% to {b}%"),
            (Some(a), None) => format!("{a}%"),
            _ => "-".to_string(),
        };
        out.push_str(&format!(
            "{started:<12} {:<24} {length:<12} {used:<9} {power:<7} {battery}\n",
            r.start.kind
        ));
    }
    out
}

// ---- Install and uninstall --------------------------------------------------

struct Plan {
    source: bool,
    build: Vec<kernels::Kernel>,
    load_conf: bool,
    sleep_conf: bool,
    blockers: Vec<String>,
}

fn plan(sys: &System) -> Result<Plan, String> {
    if !crate::preflight::is_supported_model(sys) {
        return Err(format!("this is not a {}", crate::preflight::MODEL));
    }
    if !present(sys) {
        return Err("no keyboard SPI controller (8086:9ce6) found".to_string());
    }
    let source = !registered(sys);
    let build: Vec<kernels::Kernel> = kernels::installed(sys)
        .into_iter()
        .filter(|k| !built(sys, &k.version))
        .collect();
    let mut blockers = Vec::new();
    let mut missing: Vec<&str> = TOOLS
        .iter()
        .filter(|(t, _)| !sys.has_tool(t))
        .map(|(_, p)| *p)
        .collect();
    missing.dedup();
    if !missing.is_empty() {
        blockers.push(format!(
            "missing programs. Install them first: `sudo pacman -S --needed {}`",
            missing.join(" ")
        ));
    }
    match systemd_version(sys) {
        Some(v) if v < MIN_SYSTEMD => blockers.push(format!(
            "systemd {v} is too old for MemorySleepMode (needs {MIN_SYSTEMD}). Update the system first"
        )),
        _ => {}
    }
    if source && sys.exists_or_link(SRC_DIR) {
        blockers.push(format!(
            "{SRC_DIR} exists but DKMS does not know it. Move it away first; it is not overwritten"
        ));
    }
    for k in &build {
        if !audio::has_headers(sys, &k.version) {
            blockers.push(format!(
                "no headers for {}. Install {} first",
                k.version,
                headers_package(k)
            ));
        }
    }
    Ok(Plan {
        source,
        build,
        load_conf: sys.read(LOAD_PATH).as_deref() != Some(LOAD_CONF),
        sleep_conf: sys.read(SLEEP_PATH).as_deref() != Some(SLEEP_CONF),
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
        if p.source {
            out.push(format!(
                "Copy the restore module source to {SRC_DIR} and register it with DKMS."
            ));
        }
        for k in &p.build {
            out.push(format!(
                "Build the restore module for {} (under a minute).",
                k.version
            ));
        }
        if p.load_conf {
            out.push(format!(
                "Write {LOAD_PATH}, so the module loads at every boot."
            ));
        }
        if p.sleep_conf {
            out.push(format!(
                "Write {SLEEP_PATH}: sleep and a closed lid use deep sleep."
            ));
        }
        if !loaded(sys) {
            out.push("Load the module now.".to_string());
        }
        if !Manifest::load(sys)?.components.contains_key(ID) {
            out.push(format!("Record what was added in {MANIFEST_PATH}."));
        }
        return Ok(out);
    }
    let Some(r) = Manifest::load(sys)?.components.get(ID).cloned() else {
        return Ok(out);
    };
    if !r.dkms.is_empty() {
        out.push(format!(
            "Remove the restore module from DKMS and delete {SRC_DIR}."
        ));
    }
    for f in &r.files {
        out.push(format!("Delete {f}."));
    }
    out.push("Sleep goes back to light sleep (s2idle), which drains the battery.".to_string());
    Ok(out)
}

fn record_file(record: &mut ComponentRecord, path: &str) {
    if !record.files.iter().any(|f| f == path) {
        record.files.push(path.to_string());
    }
}

/// Install deep sleep: restore module (DKMS, built for every kernel, loaded
/// now and at boot) and `MemorySleepMode=deep`. Safe to run again. `exec` is
/// `None` on a copy of the system files: then only files are written.
pub fn install(
    sys: &System,
    now: u64,
    mut exec: Option<&mut Exec>,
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
    let mut record = manifest
        .components
        .get(ID)
        .cloned()
        .unwrap_or(ComponentRecord {
            installed_at: now,
            ..Default::default()
        });
    let mut changed = false;

    // 1. Module source and DKMS registration.
    if p.source {
        let mut step = Ok(());
        for (name, text) in SOURCES {
            if step.is_ok() {
                step = sys
                    .write_file(&format!("{SRC_DIR}/{name}"), text, 0o644)
                    .map_err(|e| format!("cannot write {SRC_DIR}/{name}: {e}"));
            }
        }
        if let Err(e) = step {
            sys.discard(SRC_DIR);
            report.refuse(ITEM, e, emit);
            return (report, false);
        }
        match exec.as_mut() {
            None => {
                // Recorded, so uninstall removes the source again.
                record.dkms.push(format!("{PACKAGE}/{VERSION}"));
                changed = true;
                report.push_emit(
                    Finding::warning(ITEM, format!("source written to {SRC_DIR} but not registered, because this is a copy of the system files (DKMS needs the real system).")),
                    emit,
                );
            }
            Some(run) => match run("dkms", &["add", "-m", PACKAGE, "-v", VERSION], &[]) {
                Ok(()) => {
                    record.dkms.push(format!("{PACKAGE}/{VERSION}"));
                    changed = true;
                    report.push_emit(
                        Finding::ok(
                            ITEM,
                            format!("module source in {SRC_DIR}, registered with DKMS."),
                        ),
                        emit,
                    );
                }
                Err(e) => {
                    sys.discard(SRC_DIR);
                    report.refuse(ITEM, format!("`dkms add` failed: {e}"), emit);
                    return (report, false);
                }
            },
        }
    }

    // 2. Build for every kernel that lacks it, with the kernel's own compiler.
    let mut running_built = kernels::running(sys).is_some_and(|v| built(sys, &v));
    if registered(sys) {
        for k in &p.build {
            let v = k.version.as_str();
            let (cc, env) = match audio::compiler(sys, v) {
                Ok(c) => c,
                Err(e) => {
                    report.push_emit(Finding::error(ITEM, format!("{v}: not built, {e}.")), emit);
                    continue;
                }
            };
            let Some(run) = exec.as_mut() else {
                report.push_emit(
                    Finding::warning(
                        ITEM,
                        format!("{v}: not built, because this is a copy of the system files."),
                    ),
                    emit,
                );
                continue;
            };
            let mut full_env = env.clone();
            full_env.push(("LC_ALL", "C"));
            match run("dkms", &["install", "-m", PACKAGE, "-v", VERSION, "-k", v], &full_env) {
                Ok(()) if built(sys, v) => {
                    changed = true;
                    if kernels::running(sys).as_deref() == Some(v) {
                        running_built = true;
                    }
                    report.push_emit(
                        Finding::ok(ITEM, format!("{v}: restore module built with {cc}.")),
                        emit,
                    );
                }
                Ok(()) => report.push_emit(
                    Finding::error(ITEM, format!("{v}: DKMS finished but the module is missing. Run `dkms status` and read its log.")),
                    emit,
                ),
                Err(e) => report.push_emit(
                    Finding::error(ITEM, format!("{v}: build failed ({e}). The log is /var/lib/dkms/{PACKAGE}/{VERSION}/build/make.log.")),
                    emit,
                ),
            }
        }
    }

    // 3. Load at boot.
    if p.load_conf {
        match sys.write_file(LOAD_PATH, LOAD_CONF, 0o644) {
            Ok(()) => {
                record_file(&mut record, LOAD_PATH);
                changed = true;
                report.push_emit(
                    Finding::ok(ITEM, format!("module loads at boot ({LOAD_PATH}).")),
                    emit,
                );
            }
            Err(e) => report.push_emit(
                Finding::error(ITEM, format!("cannot write {LOAD_PATH}: {e}.")),
                emit,
            ),
        }
    }

    // 4. Load now, before deep sleep is switched on.
    if !loaded(sys) {
        if let Some(run) = exec.as_mut() {
            if running_built {
                match run("modprobe", &[MODULE], &[]) {
                    Ok(()) => report.push_emit(Finding::ok(ITEM, "restore module loaded."), emit),
                    Err(e) => report.push_emit(
                        Finding::error(ITEM, format!("cannot load the restore module ({e}). Check `journalctl -k -g lt_lpss`.")),
                        emit,
                    ),
                }
            }
        }
    }

    // 5. Deep sleep, only when the module is there to restore the controllers.
    let safe = loaded(sys) || exec.is_none();
    if p.sleep_conf && safe {
        match sys.write_file(SLEEP_PATH, SLEEP_CONF, 0o644) {
            Ok(()) => {
                record_file(&mut record, SLEEP_PATH);
                changed = true;
                report.push_emit(
                    Finding::ok(ITEM, format!("deep sleep switched on ({SLEEP_PATH}).")),
                    emit,
                );
            }
            Err(e) => report.push_emit(
                Finding::error(ITEM, format!("cannot write {SLEEP_PATH}: {e}.")),
                emit,
            ),
        }
    } else if p.sleep_conf {
        report.push_emit(
            Finding::error(ITEM, "deep sleep not switched on, because the restore module is not loaded (the keyboard would be dead after waking). Fix the errors above and run this again."),
            emit,
        );
    } else {
        report.push_emit(Finding::ok(ITEM, "deep sleep already switched on."), emit);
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
    if report.worst() != Status::Error {
        report.push_emit(
            Finding::ok(
                ITEM,
                "done. Close the lid to sleep; open it or press the power key to wake.",
            ),
            emit,
        );
    }
    (report, changed)
}

/// Remove what install added. The module stays loaded until the next boot,
/// which is harmless.
pub fn uninstall(
    sys: &System,
    mut exec: Option<&mut Exec>,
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
            Finding::ok(ITEM, "not installed by this app, nothing to do."),
            emit,
        );
        return (report, false);
    };
    // The sleep setting goes first, so deep sleep never runs without the module.
    let mut files = record.files.clone();
    files.sort_by_key(|f| f != SLEEP_PATH);
    for f in &files {
        match sys.remove_file(f) {
            Ok(()) => report.push_emit(Finding::ok(ITEM, format!("removed {f}.")), emit),
            Err(e) => {
                report.push_emit(
                    Finding::error(ITEM, format!("cannot remove {f}: {e}.")),
                    emit,
                );
                if f == SLEEP_PATH {
                    report.push_emit(
                        Finding::error(
                            ITEM,
                            "the restore module is kept, because deep sleep is still set.",
                        ),
                        emit,
                    );
                    return (report, false);
                }
            }
        }
    }
    if !record.dkms.is_empty() {
        if let Some(run) = exec.as_mut() {
            if let Err(e) = run(
                "dkms",
                &["remove", "-m", PACKAGE, "-v", VERSION, "--all"],
                &[],
            ) {
                report.push_emit(
                    Finding::error(ITEM, format!("`dkms remove` failed: {e}.")),
                    emit,
                );
            }
        }
        match sys.remove_dir_all(SRC_DIR) {
            Ok(()) => report.push_emit(
                Finding::ok(
                    ITEM,
                    format!("restore module removed from DKMS and {SRC_DIR}."),
                ),
                emit,
            ),
            Err(e) => report.push_emit(
                Finding::error(ITEM, format!("cannot remove {SRC_DIR}: {e}.")),
                emit,
            ),
        }
    }
    super::forget(sys, &mut manifest, ID, ITEM, &mut report, emit);
    report.push_emit(
        Finding::ok(ITEM, "sleep is back to light sleep (s2idle)."),
        emit,
    );
    (report, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    const RUNNING: &str = "7.3.8-1-cachyos";
    const LTS: &str = "6.18.67-1-cachyos-lts";

    fn machine() -> TempDir {
        let d = TempDir::new("sleep");
        d.write("sys/class/dmi/id/product_name", "MacBook8,1\n");
        d.write("sys/bus/pci/devices/0000:00:15.4/vendor", "0x8086\n");
        d.write("sys/bus/pci/devices/0000:00:15.4/device", "0x9ce6\n");
        d.write("sys/power/mem_sleep", "[s2idle] deep\n");
        d.write("proc/sys/kernel/osrelease", &format!("{RUNNING}\n"));
        d.write("usr/lib/systemd/libsystemd-shared-259.5-1.so", "");
        for t in ["dkms", "make", "modprobe"] {
            d.write(&format!("usr/bin/{t}"), "");
        }
        d.write("usr/bin/clang", "");
        d.write("usr/bin/ld.lld", "");
        d.write("usr/bin/gcc", "");
        for (v, base, cc) in [
            (RUNNING, "linux-cachyos", "CLANG"),
            (LTS, "linux-cachyos-lts", "GCC"),
        ] {
            d.write(&format!("usr/lib/modules/{v}/vmlinuz"), "");
            d.write(
                &format!("usr/lib/modules/{v}/pkgbase"),
                &format!("{base}\n"),
            );
            d.write(&format!("usr/lib/modules/{v}/build/Makefile"), "");
            d.write(
                &format!("usr/lib/modules/{v}/build/.config"),
                &format!("CONFIG_CC_IS_{cc}=y\n"),
            );
        }
        d
    }

    fn statuses(f: &[Finding]) -> Vec<Status> {
        f.iter().map(|f| f.status).collect()
    }

    #[test]
    fn not_installed_is_a_warning() {
        let d = machine();
        let sys = System::at(d.path());
        let s = state(&sys).unwrap();
        assert!(!s.installed);
        assert_eq!(s.running.status, Status::Warning);
        assert!(s.running.message.contains("s2idle"));
        assert!(s.kernels.is_empty());
        d.write("sys/class/dmi/id/product_name", "MacBookPro12,1\n");
        assert!(check(&System::at(d.path())).is_empty());
    }

    #[test]
    fn deep_without_module_is_an_error() {
        let d = machine();
        d.write(
            "etc/systemd/sleep.conf.d/x.conf",
            "[Sleep]\nMemorySleepMode=deep\n",
        );
        let s = state(&System::at(d.path())).unwrap();
        assert_eq!(s.running.status, Status::Error);
    }

    #[test]
    fn sleep_mode_follows_systemd_order() {
        let d = machine();
        let sys = System::at(d.path());
        assert_eq!(memory_sleep_mode(&sys), None);
        d.write(
            "etc/systemd/sleep.conf",
            "[Sleep]\nMemorySleepMode=s2idle\n",
        );
        d.write(
            "usr/lib/systemd/sleep.conf.d/50-a.conf",
            "[Sleep]\nMemorySleepMode=deep\n",
        );
        assert_eq!(memory_sleep_mode(&sys).as_deref(), Some("deep"));
        // /etc wins over /usr/lib for the same name; later names win.
        d.write(
            "etc/systemd/sleep.conf.d/50-a.conf",
            "[Sleep]\n#x\nMemorySleepMode=s2idle\n",
        );
        assert_eq!(memory_sleep_mode(&sys).as_deref(), Some("s2idle"));
        d.write(
            "etc/systemd/sleep.conf.d/90-b.conf",
            "[Other]\nMemorySleepMode=x\n[Sleep]\nMemorySleepMode=deep s2idle\n",
        );
        assert_eq!(memory_sleep_mode(&sys).as_deref(), Some("deep s2idle"));
        assert!(deep_sleep(&sys));
    }

    #[test]
    fn install_on_a_copy_writes_files_and_uninstall_removes_them() {
        let d = machine();
        let sys = System::at(d.path());
        let preview_lines = preview(&sys, true).unwrap();
        assert!(preview_lines.iter().any(|l| l.contains(SLEEP_PATH)));
        assert!(preview_lines.iter().any(|l| l.contains(RUNNING)));
        let (report, changed) = install(&sys, 7, None, &mut |_| {});
        assert!(changed, "{}", report.to_text(true));
        assert_eq!(sys.read(SLEEP_PATH).as_deref(), Some(SLEEP_CONF));
        assert_eq!(sys.read(LOAD_PATH).as_deref(), Some(LOAD_CONF));
        for (name, text) in SOURCES {
            assert_eq!(
                sys.read(&format!("{SRC_DIR}/{name}")).as_deref(),
                Some(text)
            );
        }
        let m = Manifest::load(&sys).unwrap();
        assert_eq!(m.components[ID].files.len(), 2);
        let (_, changed) = uninstall(&sys, None, &mut |_| {});
        assert!(changed);
        assert!(!sys.exists(SLEEP_PATH) && !sys.exists(LOAD_PATH) && !sys.exists(SRC_DIR));
        assert!(!Manifest::load(&sys).unwrap().components.contains_key(ID));
    }

    #[test]
    fn install_builds_loads_then_switches_on_deep_sleep() {
        let d = machine();
        let sys = System::at(d.path());
        let mut calls: Vec<String> = Vec::new();
        let root = d.path().to_path_buf();
        let mut run = |prog: &str, args: &[&str], env: &[(&str, &str)]| -> Result<(), String> {
            calls.push(format!(
                "{prog} {} {}",
                args.join(" "),
                env.iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            ));
            let w = |rel: &str| {
                let p = root.join(rel);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, "").unwrap();
            };
            match (prog, args) {
                ("dkms", ["add", ..]) => w(&format!(
                    "var/lib/dkms/{PACKAGE}/{VERSION}/source/dkms.conf"
                )),
                ("dkms", ["install", .., k]) => {
                    w(&format!("usr/lib/modules/{k}/updates/dkms/{MODULE}.ko.zst"))
                }
                ("modprobe", [m]) => w(&format!("sys/module/{m}/refcnt")),
                _ => {}
            }
            Ok(())
        };
        let (report, changed) = install(&sys, 7, Some(&mut run), &mut |_| {});
        assert!(changed);
        assert_ne!(report.worst(), Status::Error, "{}", report.to_text(true));
        assert!(calls[0].starts_with("dkms add"));
        assert!(calls
            .iter()
            .any(|c| c.contains(&format!("-k {RUNNING}")) && c.contains("LLVM=1")));
        assert!(calls
            .iter()
            .any(|c| c.contains(&format!("-k {LTS}")) && c.contains("CC=gcc")));
        assert!(calls
            .last()
            .unwrap()
            .starts_with("modprobe lt_lpss_restore"));
        assert!(sys.is_file(SLEEP_PATH));
        let s = state(&sys).unwrap();
        assert_eq!(s.running.status, Status::Ok, "{:?}", s.running);
        assert_eq!(
            statuses(
                &s.kernels
                    .iter()
                    .map(|r| Finding::new(r.status, ITEM, ""))
                    .collect::<Vec<_>>()
            ),
            [Status::Ok, Status::Ok]
        );
        // Running again changes nothing.
        let (_, again) = install(
            &sys,
            8,
            Some(&mut |_: &str, _: &[&str], _: &[(&str, &str)]| Ok(())),
            &mut |_| {},
        );
        assert!(!again);
    }

    #[test]
    fn deep_sleep_stays_off_when_the_module_does_not_load() {
        let d = machine();
        let sys = System::at(d.path());
        let root = d.path().to_path_buf();
        let mut run = |prog: &str, args: &[&str], _: &[(&str, &str)]| -> Result<(), String> {
            if prog == "modprobe" {
                return Err("exit status 1".into());
            }
            if let ("dkms", ["install", .., k]) = (prog, args) {
                let p = root.join(format!("usr/lib/modules/{k}/updates/dkms/{MODULE}.ko"));
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, "").unwrap();
            }
            if let ("dkms", ["add", ..]) = (prog, args) {
                let p = root.join(format!("var/lib/dkms/{PACKAGE}/{VERSION}/source"));
                std::fs::create_dir_all(p).unwrap();
            }
            Ok(())
        };
        let (report, _) = install(&sys, 7, Some(&mut run), &mut |_| {});
        assert_eq!(report.worst(), Status::Error);
        assert!(!sys.exists(SLEEP_PATH));
    }

    #[test]
    fn battery_log_pairs_sleeps_and_measures_drain() {
        let d = machine();
        let sys = System::at(d.path());
        let bat = |charge: &str, volt: &str, cap: &str| {
            d.write("sys/class/power_supply/BAT0/charge_now", charge);
            d.write("sys/class/power_supply/BAT0/voltage_now", volt);
            d.write("sys/class/power_supply/BAT0/capacity", cap);
            d.write("sys/class/power_supply/BAT0/status", "Discharging\n");
        };
        bat("4200000\n", "8000000\n", "90\n");
        log_event(&sys, "pre", "suspend", 1000).unwrap();
        bat("4100000\n", "7900000\n", "88\n");
        log_event(&sys, "post", "suspend", 1000 + 8 * 3600).unwrap();
        // A hibernate that never came back, then a normal boot.
        log_event(&sys, "pre", "hibernate", 40000).unwrap();
        assert!(log_event(&sys, "bogus", "x", 1).is_err());
        let all = sleeps(&read_log(&sys));
        assert_eq!(all.len(), 2);
        let (mah, watts, secs) = drain(&all[0]).unwrap();
        assert_eq!(secs, 8 * 3600);
        assert!((mah - 100.0).abs() < 0.01);
        assert!((watts - 0.0994).abs() < 0.001, "{watts}");
        assert!(all[1].end.is_none());
        let row = last_sleep_row(&sys, 40100).unwrap();
        assert_eq!(row.status, Status::Warning);
        assert!(row.reason.contains("never woke up"));
        let text = history_text(&sys, 40100);
        assert!(
            text.contains("100 mAh") && text.contains("no wake") && text.contains("90% to 88%"),
            "{text}"
        );
        // A good, measured last sleep is OK.
        log_event(&sys, "post", "hibernate", 41000).unwrap();
        let row = last_sleep_row(&sys, 41000).unwrap();
        assert_eq!(row.status, Status::Ok, "{}", row.reason);
    }

    #[test]
    fn high_drain_in_a_long_suspend_is_a_warning() {
        let d = machine();
        let sys = System::at(d.path());
        d.write("sys/class/power_supply/BAT0/status", "Discharging\n");
        d.write("sys/class/power_supply/BAT0/voltage_now", "8000000\n");
        d.write("sys/class/power_supply/BAT0/charge_now", "4200000\n");
        log_event(&sys, "pre", "suspend", 0).unwrap();
        d.write("sys/class/power_supply/BAT0/charge_now", "3700000\n");
        log_event(&sys, "post", "suspend", 3600).unwrap();
        let row = last_sleep_row(&sys, 3600).unwrap();
        assert_eq!(row.status, Status::Warning, "{}", row.reason);
        assert!(row.reason.contains("4.00 W"));
    }

    #[test]
    fn blockers_stop_before_changes() {
        let d = machine();
        d.write("usr/lib/systemd/libsystemd-shared-255.so", "");
        std::fs::remove_file(
            d.path()
                .join("usr/lib/systemd/libsystemd-shared-259.5-1.so"),
        )
        .unwrap();
        std::fs::remove_file(
            d.path()
                .join(format!("usr/lib/modules/{LTS}/build/Makefile")),
        )
        .unwrap();
        let sys = System::at(d.path());
        let err = preview(&sys, true).unwrap_err();
        assert!(
            err.contains("systemd 255") && err.contains("linux-cachyos-lts-headers"),
            "{err}"
        );
        let (report, changed) = install(&sys, 7, None, &mut |_| {});
        assert!(!changed && report.worst() == Status::Error);
        assert!(!sys.exists(SRC_DIR));
    }
}
