//! CPU frequency limit.
//!
//! The Core M-5Y51 in the MacBook8,1 has no fan. Lowering the cpufreq
//! `scaling_max_freq` of every policy keeps it cooler; it is a ceiling for the
//! frequency the kernel may ask for, not a temperature guarantee. Kernel thermal
//! protection is untouched.
//!
//! A systemd oneshot service runs `ltmb cpu apply` at boot and `ltmb cpu
//! restore` when stopped. `apply` checks every policy before changing any, and
//! remembers each previous value in `/run`; `restore` puts it back only when the
//! value is still the one we set (another tool may have changed it since).
//!
//! Replaces the bash version installed by the earlier `install-cpu-limit.sh` script
//! (`macbook81-cpu-cap.service`); install takes that over and keeps its value.

use serde::Serialize;

use crate::manifest::{ComponentRecord, Manifest, MANIFEST_PATH};
use crate::status::{Finding, Report, Status};
use crate::system::System;

const ITEM: &str = "CPU limit";
const ID: &str = "cpu";
pub const CPUFREQ_DIR: &str = "/sys/devices/system/cpu/cpufreq";
pub const CONFIG_PATH: &str = "/etc/lt-macbook81/cpu-cap-khz";
pub const UNIT_NAME: &str = "lt-macbook81-cpu-cap.service";
pub const UNIT_PATH: &str = "/etc/systemd/system/lt-macbook81-cpu-cap.service";
const WANTS_PATH: &str = "/etc/systemd/system/multi-user.target.wants/lt-macbook81-cpu-cap.service";
const RUN_DIR: &str = "/run/lt-macbook81/cpu-cap";
const UNIT_MARK: &str = "# Managed by LT Macbook 8.1";

/// The bash version from before the app (install-cpu-limit.sh).
const OLD_UNIT_NAME: &str = "macbook81-cpu-cap.service";
const OLD_UNIT: &str = "/etc/systemd/system/macbook81-cpu-cap.service";
const OLD_UNIT_MARK: &str = "# Managed by macbook81-starter";
const OLD_HELPER: &str = "/usr/local/libexec/macbook81-cpu-cap";
const OLD_HELPER_MARK: &str = "# macbook81-cpu-cap runtime helper.";
const OLD_CONFIG: &str = "/etc/macbook81-cpu-cap.max-khz";
const OLD_MARKER: &str = "/etc/macbook81-cpu-cap.max-khz.owner";

/// Services that set CPU frequency limits themselves and may undo ours.
const CONFLICTS: [&str; 3] = ["cpupower.service", "tuned.service", "auto-cpufreq.service"];

/// Suggested limits in MHz. Starting points, not measured thermal targets.
pub const PROFILES: [(u32, &str); 3] = [(1300, "Cool"), (1600, "Balanced"), (2000, "Performance")];
pub const DEFAULT_MHZ: u32 = 1600;

/// Runs `systemctl` with the given arguments. `None` on a copy of the system
/// files, where there is no systemd to talk to.
pub type Systemctl<'a> = Option<&'a mut dyn FnMut(&[&str]) -> Result<(), String>>;

/// One cpufreq policy, values in kHz.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub name: String,
    pub min: u64,
    pub max: u64,
    pub hardware_max: u64,
}

fn read_khz(sys: &System, path: &str) -> Result<u64, String> {
    let text = sys
        .read(path)
        .ok_or_else(|| format!("cannot read {path}"))?;
    text.trim()
        .parse()
        .map_err(|_| format!("{path} does not hold a number"))
}

/// Every policy under `/sys/devices/system/cpu/cpufreq`, sorted by number.
pub fn policies(sys: &System) -> Result<Vec<Policy>, String> {
    let mut names: Vec<String> = sys
        .list_dir(CPUFREQ_DIR)
        .into_iter()
        .filter(|n| {
            n.strip_prefix("policy")
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
        })
        .collect();
    names.sort_by_key(|n| n[6..].parse::<u32>().unwrap_or(0));
    if names.is_empty() {
        return Err(format!("no CPU frequency policies in {CPUFREQ_DIR}"));
    }
    names
        .into_iter()
        .map(|name| {
            let dir = format!("{CPUFREQ_DIR}/{name}");
            Ok(Policy {
                min: read_khz(sys, &format!("{dir}/scaling_min_freq"))?,
                max: read_khz(sys, &format!("{dir}/scaling_max_freq"))?,
                hardware_max: read_khz(sys, &format!("{dir}/cpuinfo_max_freq"))?,
                name,
            })
        })
        .collect()
}

fn mhz(khz: u64) -> u64 {
    khz / 1000
}

/// The configured limit in kHz, if any.
pub fn configured_khz(sys: &System) -> Option<u64> {
    sys.read(CONFIG_PATH)?.trim().parse().ok()
}

fn old_install(sys: &System) -> bool {
    sys.read(OLD_UNIT)
        .is_some_and(|u| u.lines().any(|l| l.starts_with(OLD_UNIT_MARK)))
}

/// cpupower's settings files (old and new package layout): true when one sets
/// a maximum frequency, which would undo the limit when cpupower starts.
fn cpupower_sets_max(sys: &System) -> bool {
    ["/etc/default/cpupower", "/etc/cpupower-service.conf"]
        .iter()
        .filter_map(|p| sys.read(p))
        .any(|t| {
            t.lines().any(|l| {
                let l = l.trim().to_ascii_lowercase();
                l.starts_with("max_freq=") && l.len() > "max_freq=".len() && !l.ends_with("=\"\"")
            })
        })
}

/// Check `khz` against every policy; the error names the first one it does not fit.
fn validate(policies: &[Policy], khz: u64) -> Result<(), String> {
    for p in policies {
        if khz < p.min || khz > p.hardware_max {
            return Err(format!(
                "{} MHz is outside {} to {} MHz allowed by {}",
                mhz(khz),
                mhz(p.min),
                mhz(p.hardware_max),
                p.name
            ));
        }
    }
    Ok(())
}

// ---- apply and restore (run by the service as root) -------------------------

/// Lower every policy's maximum to the configured limit. Checks all policies
/// before changing any. Keeps the first previous value per policy in /run.
pub fn apply(sys: &System) -> Report {
    let mut report = Report::default();
    let Some(khz) = configured_khz(sys) else {
        report.push(Finding::error(
            ITEM,
            format!("{CONFIG_PATH} is missing or not a number. Run `sudo ltmb install cpu`."),
        ));
        return report;
    };
    let policies = match policies(sys).and_then(|p| validate(&p, khz).map(|_| p)) {
        Ok(p) => p,
        Err(e) => {
            report.push(Finding::error(ITEM, format!("{e}. Nothing was changed.")));
            return report;
        }
    };
    let mut written = Vec::new();
    for p in &policies {
        let dir = format!("{CPUFREQ_DIR}/{}", p.name);
        if p.max > khz {
            let state = format!("{RUN_DIR}/{}", p.name);
            if !sys.exists(&state) {
                if let Err(e) = sys.write_file(&state, &format!("{} {khz}\n", p.max), 0o600) {
                    report.push(Finding::error(
                        ITEM,
                        format!("cannot write {state}: {e}. {} was not changed.", p.name),
                    ));
                    continue;
                }
            }
            if let Err(e) =
                sys.write_in_place(&format!("{dir}/scaling_max_freq"), &format!("{khz}\n"))
            {
                report.push(Finding::error(ITEM, format!("cannot set {}: {e}.", p.name)));
                continue;
            }
        }
        written.push(p.name.clone());
    }
    // The kernel applies a new maximum in the background (cpufreq schedules a
    // policy update), so reading it back at once can still show the old value.
    // Wait up to one second for every policy to settle.
    let read_all = || -> Vec<(String, u64)> {
        written
            .iter()
            .map(|n| {
                let v = read_khz(sys, &format!("{CPUFREQ_DIR}/{n}/scaling_max_freq")).unwrap_or(0);
                (n.clone(), v)
            })
            .collect()
    };
    let mut now = read_all();
    for _ in 0..20 {
        if now.iter().all(|(_, v)| *v <= khz) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
        now = read_all();
    }
    for (name, v) in now {
        report.push(Finding::new(
            if v <= khz {
                Status::Ok
            } else {
                Status::Warning
            },
            ITEM,
            if v <= khz {
                format!("{name}: max {} MHz (limit {} MHz).", mhz(v), mhz(khz))
            } else {
                format!(
                    "{name}: still {} MHz after setting {} MHz; another program may be setting it.",
                    mhz(v),
                    mhz(khz)
                )
            },
        ));
    }
    report
}

/// Put back the maximum each policy had before `apply`, unless something else
/// changed it since.
pub fn restore(sys: &System) -> Report {
    let mut report = Report::default();
    let mut states = sys.list_dir(RUN_DIR);
    states.sort();
    for name in states {
        if !name.starts_with("policy") {
            continue;
        }
        let state = format!("{RUN_DIR}/{name}");
        let saved: Vec<u64> = sys
            .read(&state)
            .unwrap_or_default()
            .split_whitespace()
            .filter_map(|v| v.parse().ok())
            .collect();
        sys.discard(&state);
        let [previous, applied] = saved[..] else {
            report.push(Finding::warning(
                ITEM,
                format!("{name}: saved value unreadable, left as it is."),
            ));
            continue;
        };
        let p = match policies(sys)
            .ok()
            .and_then(|all| all.into_iter().find(|p| p.name == name))
        {
            Some(p) => p,
            None => continue,
        };
        if p.max != applied {
            report.push(Finding::warning(
                ITEM,
                format!(
                    "{name}: max is {} MHz, changed by another program since; left as it is.",
                    mhz(p.max)
                ),
            ));
        } else if previous < p.min || previous > p.hardware_max {
            report.push(Finding::warning(
                ITEM,
                format!(
                    "{name}: saved value {} MHz is out of range; left as it is.",
                    mhz(previous)
                ),
            ));
        } else if let Err(e) = sys.write_in_place(
            &format!("{CPUFREQ_DIR}/{name}/scaling_max_freq"),
            &format!("{previous}\n"),
        ) {
            report.push(Finding::error(ITEM, format!("cannot restore {name}: {e}.")));
        } else {
            report.push(Finding::ok(
                ITEM,
                format!("{name}: max back to {} MHz.", mhz(previous)),
            ));
        }
    }
    report
}

// ---- Read-only state ---------------------------------------------------------

/// One policy's line in the details table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PolicyRow {
    pub name: String,
    pub status: Status,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub installed: bool,
    /// Limit in kHz when installed.
    pub limit: Option<u64>,
    pub hardware_max: u64,
    /// Service line: enabled at startup or not.
    pub service: Finding,
    /// Old script install, other CPU tools, broken config.
    pub notes: Vec<Finding>,
    pub policies: Vec<PolicyRow>,
}

impl State {
    pub fn findings(&self) -> Vec<Finding> {
        let mut out = self.notes.clone();
        out.push(self.service.clone());
        out.extend(
            self.policies
                .iter()
                .map(|p| Finding::new(p.status, ITEM, format!("{}: {}", p.name, p.reason))),
        );
        out
    }
}

/// Read-only check of the limit; `None` when the kernel offers no cpufreq policies.
pub fn state(sys: &System) -> Option<State> {
    let policies = policies(sys).ok()?;
    let hardware_max = policies.iter().map(|p| p.hardware_max).max().unwrap_or(0);
    let installed = sys.exists(UNIT_PATH);
    let limit = if installed { configured_khz(sys) } else { None };
    let mut notes = Vec::new();

    if old_install(sys) {
        notes.push(Finding::warning(
            ITEM,
            format!(
                "the older script version is installed ({OLD_UNIT_NAME}). Install replaces it and keeps its limit."
            ),
        ));
    }
    if installed && limit.is_none() {
        notes.push(Finding::error(
            ITEM,
            format!("{CONFIG_PATH} is missing or not a number. Run `sudo ltmb install cpu` again."),
        ));
    }
    for c in CONFLICTS {
        // cpupower only fights the limit when its settings set a maximum.
        if c == "cpupower.service" && !cpupower_sets_max(sys) {
            continue;
        }
        if sys.exists_or_link(&format!("/etc/systemd/system/multi-user.target.wants/{c}")) {
            notes.push(Finding::warning(
                ITEM,
                format!("{c} is enabled and may change the CPU limit. Disable it or check its settings."),
            ));
        }
    }

    let service = if !installed {
        Finding::ok(
            ITEM,
            "not installed. Optional: keeps the fanless CPU cooler by lowering its top speed.",
        )
    } else if sys.exists_or_link(WANTS_PATH) {
        Finding::ok(
            ITEM,
            format!("{UNIT_NAME} is enabled, the limit is set at every startup."),
        )
    } else {
        Finding::warning(
            ITEM,
            format!("{UNIT_NAME} is not enabled, the limit is lost at the next startup. Run `sudo ltmb install cpu` again."),
        )
    };

    let rows = policies
        .iter()
        .map(|p| {
            let (status, reason) = match limit {
                Some(khz) if p.max > khz => (
                    Status::Warning,
                    format!(
                        "max {} MHz, above the {} MHz limit. Another program or a resume from sleep changed it; run `sudo systemctl restart {UNIT_NAME}`.",
                        mhz(p.max),
                        mhz(khz)
                    ),
                ),
                Some(khz) => (
                    Status::Ok,
                    format!("max {} MHz (limit {} MHz, hardware {} MHz).", mhz(p.max), mhz(khz), mhz(p.hardware_max)),
                ),
                None => (
                    Status::Ok,
                    format!("max {} MHz (hardware {} MHz).", mhz(p.max), mhz(p.hardware_max)),
                ),
            };
            PolicyRow { name: p.name.clone(), status, reason }
        })
        .collect();

    Some(State {
        installed,
        limit,
        hardware_max,
        service,
        notes,
        policies: rows,
    })
}

/// Read-only check for `ltmb check`.
pub fn check(sys: &System) -> Vec<Finding> {
    state(sys).map(|s| s.findings()).unwrap_or_default()
}

// ---- Install and uninstall ---------------------------------------------------

/// Run systemctl; report a failure. Always succeeds on a copy (no systemctl).
fn call(
    systemctl: &mut Systemctl,
    args: &[&str],
    report: &mut Report,
    emit: &mut dyn FnMut(&Finding),
) -> bool {
    let Some(f) = systemctl.as_mut() else {
        return true;
    };
    match f(args) {
        Ok(()) => true,
        Err(e) => {
            report.push_emit(
                Finding::error(ITEM, format!("`systemctl {}` failed: {e}.", args.join(" "))),
                emit,
            );
            false
        }
    }
}

/// The unit file, running `ltmb` from `ltmb_path`.
pub fn unit_contents(ltmb_path: &str) -> String {
    format!(
        "{UNIT_MARK} (ltmb install cpu). Do not edit: run `ltmb install cpu --mhz N` to change the limit.\n\
         [Unit]\n\
         Description=LT Macbook 8.1 CPU frequency limit\n\
         After=cpupower.service\n\
         ConditionPathExists={CONFIG_PATH}\n\
         \n\
         [Service]\n\
         Type=oneshot\n\
         RemainAfterExit=yes\n\
         ExecStart={ltmb_path} cpu apply\n\
         ExecStop={ltmb_path} cpu restore\n\
         \n\
         [Install]\n\
         WantedBy=multi-user.target\n"
    )
}

/// The limit an install would use: the one asked for, else the current one,
/// else the old script's, else the default.
pub fn resolve_khz(sys: &System, mhz_wanted: Option<u32>) -> u64 {
    if let Some(m) = mhz_wanted {
        return u64::from(m) * 1000;
    }
    configured_khz(sys)
        .or_else(|| {
            old_install(sys)
                .then(|| sys.read(OLD_CONFIG))
                .flatten()
                .and_then(|t| t.trim().parse().ok())
        })
        .unwrap_or(u64::from(DEFAULT_MHZ) * 1000)
}

/// What install or uninstall would change, for the check-before-acting dialog.
pub fn preview(
    sys: &System,
    install: bool,
    mhz_wanted: Option<u32>,
    ltmb_path: &str,
) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if install {
        let khz = resolve_khz(sys, mhz_wanted);
        let all = policies(sys)?;
        validate(&all, khz)?;
        if old_install(sys) {
            out.push(format!(
                "Stop and remove the older script version ({OLD_UNIT_NAME}, {OLD_HELPER}, {OLD_CONFIG})."
            ));
        } else if sys.exists(OLD_UNIT) {
            return Err(format!(
                "{OLD_UNIT} exists but was not made by these tools. Remove it by hand first"
            ));
        }
        let same = configured_khz(sys) == Some(khz)
            && sys.read(UNIT_PATH).as_deref() == Some(unit_contents(ltmb_path).as_str())
            && sys.exists_or_link(WANTS_PATH);
        if same {
            return Ok(out);
        }
        out.push(format!(
            "Limit the CPU to {} MHz (hardware maximum {} MHz).",
            mhz(khz),
            mhz(all.iter().map(|p| p.hardware_max).max().unwrap_or(0))
        ));
        out.push(format!("Write {CONFIG_PATH} and {UNIT_PATH}."));
        out.push(format!(
            "Enable {UNIT_NAME}, so the limit is set at every startup, and apply it now."
        ));
        if !Manifest::load(sys)?.components.contains_key(ID) {
            out.push(format!("Record the install in {MANIFEST_PATH}."));
        }
        return Ok(out);
    }
    if !sys.exists(UNIT_PATH) && !Manifest::load(sys)?.components.contains_key(ID) {
        return Ok(out);
    }
    out.push(format!(
        "Stop and disable {UNIT_NAME}; the CPU gets its previous top speed back."
    ));
    out.push(format!("Remove {UNIT_PATH} and {CONFIG_PATH}."));
    Ok(out)
}

/// Install or change the limit. Safe to run again.
pub fn install(
    sys: &System,
    mhz_wanted: Option<u32>,
    ltmb_path: &str,
    now: u64,
    mut systemctl: Systemctl,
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
    let khz = resolve_khz(sys, mhz_wanted);
    if let Err(e) = policies(sys).and_then(|p| validate(&p, khz)) {
        report.refuse(ITEM, e, emit);
        return (report, false);
    }
    if sys.exists(OLD_UNIT) && !old_install(sys) {
        report.refuse(
            ITEM,
            format!("{OLD_UNIT} exists but was not made by these tools. Remove it by hand first"),
            emit,
        );
        return (report, false);
    }

    let mut changed = false;
    // Take over the bash version: stopping it restores the old maximum.
    if old_install(sys) {
        if !call(
            &mut systemctl,
            &["disable", "--now", OLD_UNIT_NAME],
            &mut report,
            emit,
        ) {
            return (report, false);
        }
        let mut old_files = vec![OLD_UNIT, OLD_CONFIG, OLD_MARKER];
        if sys
            .read(OLD_HELPER)
            .is_some_and(|h| h.lines().any(|l| l.starts_with(OLD_HELPER_MARK)))
        {
            old_files.push(OLD_HELPER);
        }
        // The old service is already stopped, so a file left behind is only
        // clutter: say which, and carry on.
        let left: Vec<&str> = old_files
            .into_iter()
            .filter(|f| sys.remove_file(f).is_err())
            .collect();
        changed = true;
        let finding = if left.is_empty() {
            Finding::ok(
                ITEM,
                format!("removed the older script version ({OLD_UNIT_NAME})."),
            )
        } else {
            Finding::warning(
                ITEM,
                format!(
                    "stopped the older script version ({OLD_UNIT_NAME}) but could not remove {}. Delete by hand.",
                    left.join(", ")
                ),
            )
        };
        report.push_emit(finding, emit);
    }

    let unit = unit_contents(ltmb_path);
    let same_config = configured_khz(sys) == Some(khz);
    let same_unit = sys.read(UNIT_PATH).as_deref() == Some(unit.as_str());
    if same_config && same_unit && sys.exists_or_link(WANTS_PATH) && !changed {
        // Files are right, but the service may have failed or been stopped:
        // start it again so the limit is really in place.
        let inactive = systemctl
            .as_mut()
            .is_some_and(|f| f(&["is-active", "--quiet", UNIT_NAME]).is_err());
        if inactive {
            if !call(&mut systemctl, &["restart", UNIT_NAME], &mut report, emit) {
                return (report, false);
            }
            changed = true;
            report.push_emit(
                Finding::ok(
                    ITEM,
                    format!("{UNIT_NAME} was not running; started it again."),
                ),
                emit,
            );
        } else {
            report.push_emit(
                Finding::ok(
                    ITEM,
                    format!("already limited to {} MHz, nothing to change.", mhz(khz)),
                ),
                emit,
            );
        }
    } else {
        if let Err(e) = sys.write_file(CONFIG_PATH, &format!("{khz}\n"), 0o644) {
            report.push_emit(
                Finding::error(ITEM, format!("cannot write {CONFIG_PATH}: {e}.")),
                emit,
            );
            return (report, changed);
        }
        if let Err(e) = sys.write_file(UNIT_PATH, &unit, 0o644) {
            report.push_emit(
                Finding::error(ITEM, format!("cannot write {UNIT_PATH}: {e}.")),
                emit,
            );
            return (report, true);
        }
        changed = true;
        report.push_emit(
            Finding::ok(
                ITEM,
                format!("limit set to {} MHz in {CONFIG_PATH}.", mhz(khz)),
            ),
            emit,
        );
        if systemctl.is_some() {
            // restart = restore the old maximum, then apply the new limit.
            let ok = call(&mut systemctl, &["daemon-reload"], &mut report, emit)
                && call(&mut systemctl, &["enable", UNIT_NAME], &mut report, emit)
                && call(&mut systemctl, &["restart", UNIT_NAME], &mut report, emit);
            if !ok {
                return (report, true);
            }
            report.push_emit(
                Finding::ok(ITEM, format!("{UNIT_NAME} enabled and started.")),
                emit,
            );
        } else {
            report.push_emit(
                Finding::warning(
                    ITEM,
                    "service not enabled, because this is a copy of the system files. Applied directly.",
                ),
                emit,
            );
            for f in apply(sys).findings {
                report.push_emit(f, emit);
            }
        }
    }

    let record = manifest
        .components
        .entry(ID.to_string())
        .or_insert_with(|| ComponentRecord {
            installed_at: now,
            ..Default::default()
        });
    let before = record.clone();
    for f in [UNIT_PATH, CONFIG_PATH] {
        if !record.files.iter().any(|x| x == f) {
            record.files.push(f.to_string());
        }
    }
    if *record != before || !sys.exists(MANIFEST_PATH) {
        if let Err(e) = manifest.save(sys) {
            report.push_emit(
                Finding::error(ITEM, format!("{e}. Uninstall may miss changes.")),
                emit,
            );
            return (report, true);
        }
        changed = true;
        report.push_emit(
            Finding::ok(ITEM, format!("recorded the install in {MANIFEST_PATH}.")),
            emit,
        );
    }
    (report, changed)
}

/// Stop the service (restoring the previous maximum) and remove its files.
pub fn uninstall(
    sys: &System,
    mut systemctl: Systemctl,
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
    if !sys.exists(UNIT_PATH) && !manifest.components.contains_key(ID) {
        report.push_emit(Finding::ok(ITEM, "not installed, nothing to do."), emit);
        return (report, false);
    }
    match systemctl.as_mut() {
        Some(f) => {
            if let Err(e) = f(&["disable", "--now", UNIT_NAME]) {
                report.push_emit(
                    Finding::error(ITEM, format!("`systemctl disable --now {UNIT_NAME}` failed: {e}. Nothing was removed.")),
                    emit,
                );
                return (report, false);
            }
            report.push_emit(
                Finding::ok(
                    ITEM,
                    format!("{UNIT_NAME} stopped and disabled; previous top speed restored."),
                ),
                emit,
            );
        }
        None => {
            for f in restore(sys).findings {
                report.push_emit(f, emit);
            }
        }
    }
    let files = manifest
        .components
        .get(ID)
        .map(|r| r.files.clone())
        .unwrap_or_else(|| vec![UNIT_PATH.to_string(), CONFIG_PATH.to_string()]);
    for f in files {
        if sys.exists(&f) {
            match sys.remove_file(&f) {
                Ok(()) => report.push_emit(Finding::ok(ITEM, format!("removed {f}.")), emit),
                Err(e) => report.push_emit(
                    Finding::error(ITEM, format!("cannot remove {f}: {e}.")),
                    emit,
                ),
            }
        }
    }
    if let Some(f) = systemctl.as_mut() {
        // The files are gone already; a failed reload only means systemd
        // still lists the old unit until the next reload or restart.
        if let Err(e) = f(&["daemon-reload"]) {
            report.push_emit(
                Finding::warning(
                    ITEM,
                    format!(
                        "systemd could not reload ({e}); the removed unit is listed until restart."
                    ),
                ),
                emit,
            );
        }
    }
    super::forget(sys, &mut manifest, ID, ITEM, &mut report, emit);
    (report, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    /// Two policies at 2600 MHz hardware max, min 500 MHz.
    fn machine() -> TempDir {
        let d = TempDir::new("cpu");
        for p in ["policy0", "policy1"] {
            d.write(&format!("{CPUFREQ_DIR}/{p}/scaling_min_freq"), "500000\n");
            d.write(&format!("{CPUFREQ_DIR}/{p}/scaling_max_freq"), "2600000\n");
            d.write(&format!("{CPUFREQ_DIR}/{p}/cpuinfo_max_freq"), "2600000\n");
        }
        d
    }

    fn max(sys: &System, p: &str) -> String {
        sys.read(&format!("{CPUFREQ_DIR}/{p}/scaling_max_freq"))
            .unwrap()
            .trim()
            .to_string()
    }

    fn noop(_: &Finding) {}

    #[test]
    fn apply_then_restore() {
        let d = machine();
        let sys = System::at(d.path());
        d.write(CONFIG_PATH, "1600000\n");
        let r = apply(&sys);
        assert_eq!(r.exit_code(), 0, "{:?}", r.findings);
        assert_eq!(max(&sys, "policy0"), "1600000");
        assert_eq!(max(&sys, "policy1"), "1600000");
        // A second apply keeps the first saved value.
        apply(&sys);
        assert_eq!(
            sys.read(&format!("{RUN_DIR}/policy0")).unwrap(),
            "2600000 1600000\n"
        );
        // Something else changed policy1: restore leaves it alone.
        d.write(
            &format!("{CPUFREQ_DIR}/policy1/scaling_max_freq"),
            "1800000\n",
        );
        let r = restore(&sys);
        assert_eq!(max(&sys, "policy0"), "2600000");
        assert_eq!(max(&sys, "policy1"), "1800000");
        assert_eq!(r.count(Status::Warning), 1);
        assert!(sys.list_dir(RUN_DIR).is_empty());
    }

    #[test]
    fn apply_checks_every_policy_first() {
        let d = machine();
        d.write(
            &format!("{CPUFREQ_DIR}/policy1/cpuinfo_max_freq"),
            "1200000\n",
        );
        d.write(CONFIG_PATH, "1600000\n");
        let sys = System::at(d.path());
        let r = apply(&sys);
        assert_eq!(r.exit_code(), 2);
        assert_eq!(max(&sys, "policy0"), "2600000", "nothing changed");
    }

    #[test]
    fn install_takes_over_old_script_and_keeps_its_limit() {
        let d = machine();
        d.write(
            OLD_UNIT,
            &format!("{OLD_UNIT_MARK}. Do not edit.\n[Unit]\n"),
        );
        d.write(
            OLD_HELPER,
            &format!("#!/usr/bin/env bash\n{OLD_HELPER_MARK}\n"),
        );
        d.write(OLD_CONFIG, "1300000\n");
        d.write(OLD_MARKER, "x");
        let sys = System::at(d.path());
        assert!(state(&sys).unwrap().notes[0]
            .message
            .contains("older script"));

        let mut calls: Vec<String> = Vec::new();
        let mut sc = |a: &[&str]| {
            calls.push(a.join(" "));
            Ok(())
        };
        let (r, changed) = install(&sys, None, "/usr/bin/ltmb", 5, Some(&mut sc), &mut noop);
        assert!(changed);
        assert_eq!(r.exit_code(), 0, "{:?}", r.findings);
        assert_eq!(
            calls,
            [
                "disable --now macbook81-cpu-cap.service",
                "daemon-reload",
                "enable lt-macbook81-cpu-cap.service",
                "restart lt-macbook81-cpu-cap.service"
            ]
        );
        for f in [OLD_UNIT, OLD_HELPER, OLD_CONFIG, OLD_MARKER] {
            assert!(!sys.exists(f), "{f}");
        }
        assert_eq!(configured_khz(&sys), Some(1_300_000));
        assert!(sys
            .read(UNIT_PATH)
            .unwrap()
            .contains("ExecStart=/usr/bin/ltmb cpu apply"));
        let m = Manifest::load(&sys).unwrap();
        assert_eq!(m.components["cpu"].files, [UNIT_PATH, CONFIG_PATH]);
    }

    #[test]
    fn install_refuses_unknown_old_unit_and_bad_values() {
        let d = machine();
        let sys = System::at(d.path());
        let (r, changed) = install(&sys, Some(3000), "/usr/bin/ltmb", 5, None, &mut noop);
        assert!(!changed);
        assert!(
            r.findings[0].message.contains("outside"),
            "{:?}",
            r.findings
        );
        d.write(OLD_UNIT, "[Unit]\n");
        let (r, changed) = install(&sys, Some(1600), "/usr/bin/ltmb", 5, None, &mut noop);
        assert!(!changed);
        assert!(r.findings[0].message.contains("not made by these tools"));
        assert!(!sys.exists(UNIT_PATH));
    }

    #[test]
    fn install_on_copy_applies_and_uninstall_restores() {
        let d = machine();
        let sys = System::at(d.path());
        let (r, _) = install(&sys, Some(2000), "/usr/bin/ltmb", 5, None, &mut noop);
        assert_eq!(r.exit_code(), 1, "copy warning only: {:?}", r.findings);
        assert_eq!(max(&sys, "policy0"), "2000000");
        let s = state(&sys).unwrap();
        assert!(s.installed);
        assert_eq!(s.service.status, Status::Warning, "not enabled on a copy");
        assert!(s.policies.iter().all(|p| p.status == Status::Ok));

        // Change the limit: preview says so, then install changes it.
        let p = preview(&sys, true, Some(1300), "/usr/bin/ltmb").unwrap();
        assert!(p[0].contains("1300 MHz"), "{p:?}");

        let (r, changed) = uninstall(&sys, None, &mut noop);
        assert!(changed, "{:?}", r.findings);
        assert_eq!(max(&sys, "policy0"), "2600000");
        assert!(!sys.exists(UNIT_PATH) && !sys.exists(CONFIG_PATH));
        assert!(!state(&sys).unwrap().installed);
        assert!(preview(&sys, false, None, "/usr/bin/ltmb")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn failed_reload_after_uninstall_is_a_warning() {
        let d = machine();
        let sys = System::at(d.path());
        install(&sys, Some(1600), "/usr/bin/ltmb", 5, None, &mut noop);
        let mut calls = Vec::new();
        let mut sc = |args: &[&str]| -> Result<(), String> {
            calls.push(args.join(" "));
            if args == ["daemon-reload"] {
                Err("bus timeout".into())
            } else {
                Ok(())
            }
        };
        let (r, changed) = uninstall(&sys, Some(&mut sc), &mut noop);
        assert!(changed);
        assert!(!sys.exists(UNIT_PATH));
        assert!(
            r.findings
                .iter()
                .any(|f| f.status == Status::Warning && f.message.contains("bus timeout")),
            "{:?}",
            r.findings
        );
        assert_eq!(calls.last().unwrap(), "daemon-reload");
    }

    #[test]
    fn check_warns_when_limit_was_raised_and_about_other_tools() {
        let d = machine();
        let sys = System::at(d.path());
        install(&sys, Some(1600), "/usr/bin/ltmb", 5, None, &mut noop);
        d.write(WANTS_PATH, "");
        d.write(
            "/etc/systemd/system/multi-user.target.wants/tuned.service",
            "",
        );
        d.write(
            &format!("{CPUFREQ_DIR}/policy1/scaling_max_freq"),
            "2600000\n",
        );
        // cpupower enabled without a maximum in its settings is fine (the laptop's case).
        d.write(
            "/etc/systemd/system/multi-user.target.wants/cpupower.service",
            "",
        );
        d.write(
            "/etc/default/cpupower",
            "#max_freq=\"3GHz\"\ngovernor='schedutil'\n",
        );
        let s = state(&sys).unwrap();
        assert_eq!(s.service.status, Status::Ok);
        assert!(s.notes.iter().any(|n| n.message.contains("tuned.service")));
        assert!(!s.notes.iter().any(|n| n.message.contains("cpupower")));
        d.write("/etc/default/cpupower", "max_freq=\"2.6GHz\"\n");
        assert!(state(&sys)
            .unwrap()
            .notes
            .iter()
            .any(|n| n.message.contains("cpupower")));
        assert_eq!(s.policies[1].status, Status::Warning);
        assert_eq!(s.policies[0].status, Status::Ok);
    }

    #[test]
    fn install_restarts_a_failed_service() {
        let d = machine();
        let sys = System::at(d.path());
        let mut ok = |_: &[&str]| Ok(());
        install(
            &sys,
            Some(1600),
            "/usr/bin/ltmb",
            5,
            Some(&mut ok),
            &mut noop,
        );
        d.write(WANTS_PATH, "");
        let mut calls: Vec<String> = Vec::new();
        let mut failed = |a: &[&str]| {
            calls.push(a.join(" "));
            if a[0] == "is-active" {
                Err("inactive".to_string())
            } else {
                Ok(())
            }
        };
        let (r, changed) = install(
            &sys,
            Some(1600),
            "/usr/bin/ltmb",
            5,
            Some(&mut failed),
            &mut noop,
        );
        assert!(changed);
        assert!(r
            .findings
            .iter()
            .any(|f| f.message.contains("started it again")));
        assert_eq!(
            calls,
            [
                "is-active --quiet lt-macbook81-cpu-cap.service",
                "restart lt-macbook81-cpu-cap.service"
            ]
        );
    }
}
