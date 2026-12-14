//! Printers (CUPS).
//!
//! CachyOS ships most of the print system, but leaves out the parts that make
//! it easy: the KDE Printers settings page (`print-manager`), driverless USB
//! printers (`ipp-usb`), and, with the UFW firewall on, the network printer
//! announcements (mDNS, UDP 5353) are dropped, so new printers never show up.
//! Nothing here is specific to one printer: install prepares the system, and
//! each user adds their own printer, which CUPS finds by itself.

use crate::components::audio::Exec;
use crate::manifest::{ComponentRecord, Manifest, MANIFEST_PATH};
use crate::status::{Finding, Report, Status};
use crate::system::System;

const ITEM: &str = "Printers";
const ID: &str = "printers";
/// Packages for printing, network discovery, USB printers and the settings page.
pub const PACKAGES: [&str; 7] = [
    "cups",
    "cups-filters",
    "ghostscript",
    "avahi",
    "nss-mdns",
    "ipp-usb",
    "print-manager",
];
const NSSWITCH: &str = "/etc/nsswitch.conf";
const NSS_TOKEN: &str = "mdns_minimal [NOTFOUND=return]";
const UFW_CONF: &str = "/etc/ufw/ufw.conf";
const UFW_RULE: &str = "5353/udp";
/// Manifest tag for the firewall rule this tool added.
const UFW_TAG: &str = "ufw:5353/udp";
const NSS_TAG: &str = "nsswitch:mdns_minimal";

/// Names of the installed pacman packages.
pub fn installed_packages(sys: &System) -> Vec<String> {
    sys.list_dir("/var/lib/pacman/local")
        .into_iter()
        .filter_map(|d| {
            // `<name>-<pkgver>-<pkgrel>`: drop the last two parts.
            let mut parts: Vec<&str> = d.rsplitn(3, '-').collect();
            (parts.len() == 3).then(|| parts.remove(2).to_string())
        })
        .collect()
}

fn missing_packages(sys: &System) -> Vec<&'static str> {
    let have = installed_packages(sys);
    PACKAGES
        .iter()
        .copied()
        .filter(|p| !have.iter().any(|h| h == p))
        .collect()
}

/// True when systemd starts `unit` (a `*.wants` link under /etc/systemd/system).
fn enabled(sys: &System, unit: &str) -> bool {
    sys.list_dir("/etc/systemd/system")
        .iter()
        .filter(|d| d.ends_with(".wants"))
        .any(|d| sys.exists_or_link(&format!("/etc/systemd/system/{d}/{unit}")))
}

fn hosts_line(sys: &System) -> Option<String> {
    sys.read(NSSWITCH)?
        .lines()
        .find(|l| l.trim_start().starts_with("hosts:"))
        .map(str::to_string)
}

/// `MulticastDNS=` of systemd-resolved, from resolved.conf and its drop-ins.
fn resolved_mdns(sys: &System) -> Option<String> {
    let mut files = vec!["/etc/systemd/resolved.conf".to_string()];
    let mut drop_ins: Vec<String> = [
        "/usr/lib/systemd/resolved.conf.d",
        "/etc/systemd/resolved.conf.d",
    ]
    .iter()
    .flat_map(|d| {
        sys.list_dir(d)
            .into_iter()
            .filter(|f| f.ends_with(".conf"))
            .map(move |f| format!("{d}/{f}"))
    })
    .collect();
    drop_ins.sort_by(|a, b| a.rsplit('/').next().cmp(&b.rsplit('/').next()));
    files.extend(drop_ins);
    let mut value = None;
    for f in files {
        for line in sys.read(&f).unwrap_or_default().lines() {
            if let Some(v) = line.trim().strip_prefix("MulticastDNS=") {
                value = Some(v.trim().to_string());
            }
        }
    }
    value
}

/// True when `*.local` names (network printers) can be looked up: nss-mdns in
/// the `hosts:` line, or systemd-resolved answering them.
fn local_names_resolve(sys: &System) -> bool {
    let Some(line) = hosts_line(sys) else {
        return false;
    };
    if line.split_whitespace().any(|w| w.starts_with("mdns")) {
        return true;
    }
    line.split_whitespace().any(|w| w == "resolve")
        && enabled(sys, "systemd-resolved.service")
        && !resolved_mdns(sys).is_some_and(|v| matches!(v.as_str(), "no" | "false" | "0"))
}

fn ufw_active(sys: &System) -> bool {
    sys.read(UFW_CONF).is_some_and(|t| {
        t.lines()
            .any(|l| l.trim().eq_ignore_ascii_case("ENABLED=yes"))
    })
}

/// True when a UFW rule lets mDNS answers (UDP 5353) in.
fn ufw_allows_mdns(sys: &System) -> bool {
    [
        "/etc/ufw/user.rules",
        "/etc/ufw/user6.rules",
        "/etc/ufw/before.rules",
    ]
    .iter()
    .filter_map(|f| sys.read(f))
    .any(|t| {
        t.lines().any(|l| {
            let l = l.trim();
            (l.starts_with("### tuple ### allow udp 5353 ")
                || l.starts_with("### tuple ### allow any 5353 ")
                || (l.starts_with("-A") && l.contains("--dport 5353") && l.contains("ACCEPT")))
                && !l.contains(" out")
        })
    })
}

/// The print queues and the default one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Queues {
    /// Printers set up for good (`lpstat -v`).
    pub names: Vec<String>,
    pub default: Option<String>,
    /// Network printers CUPS found by itself but that are not set up
    /// (temporary destinations, listed by `lpstat -e` only).
    pub found: Vec<String>,
    /// Why CUPS could not be asked, if it could not (lists above are empty).
    pub unreadable: Option<String>,
}

/// Print queues: asked from CUPS on the real system (`lpstat`), read from
/// `printers.conf` on a copy.
pub fn queues(sys: &System) -> Queues {
    if sys.is_real() {
        // `lpstat -r` answers "scheduler is running" when CUPS is reachable
        // (it starts CUPS through cups.socket). Without it the lists below
        // would be empty and read as "no printers set up".
        let scheduler = std::process::Command::new("lpstat")
            .arg("-r")
            .env("LC_ALL", "C")
            .output();
        let unreadable = match scheduler {
            Err(e) => Some(format!("lpstat could not run ({e})")),
            Ok(o) if !String::from_utf8_lossy(&o.stdout).contains("scheduler is running") => {
                Some("the print service (CUPS) is not running".to_string())
            }
            Ok(_) => None,
        };
        if let Some(why) = unreadable {
            return Queues {
                unreadable: Some(why),
                ..Default::default()
            };
        }
        let run = |args: &[&str]| {
            std::process::Command::new("lpstat")
                .args(args)
                .env("LC_ALL", "C")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default()
        };
        let names: Vec<String> = run(&["-v"])
            .lines()
            .filter_map(|l| l.strip_prefix("device for "))
            .filter_map(|l| l.split_once(':').map(|(n, _)| n.trim().to_string()))
            .collect();
        let found = run(&["-e"])
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty() && !names.contains(l))
            .collect();
        let default = run(&["-d"])
            .lines()
            .find_map(|l| l.strip_prefix("system default destination: "))
            .map(|s| s.trim().to_string());
        return Queues {
            names,
            default,
            found,
            unreadable: None,
        };
    }
    let text = sys.read("/etc/cups/printers.conf").unwrap_or_default();
    let mut q = Queues::default();
    for line in text.lines().map(str::trim) {
        if let Some(n) = line
            .strip_prefix("<DefaultPrinter ")
            .and_then(|s| s.strip_suffix('>'))
        {
            q.names.push(n.to_string());
            q.default = Some(n.to_string());
        } else if let Some(n) = line
            .strip_prefix("<Printer ")
            .and_then(|s| s.strip_suffix('>'))
        {
            q.names.push(n.to_string());
        }
    }
    q
}

/// One line of the details table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckRow {
    pub label: &'static str,
    pub status: Status,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// Now: which printers are set up.
    pub running: Finding,
    pub rows: Vec<CheckRow>,
}

impl State {
    pub fn findings(&self) -> Vec<Finding> {
        let mut out = vec![self.running.clone()];
        out.extend(
            self.rows
                .iter()
                .map(|r| Finding::new(r.status, ITEM, format!("{}: {}", r.label, r.reason))),
        );
        out
    }
}

const FIX: &str = "Run `sudo ltmb install printers`.";

/// Read-only check; `None` on another model.
pub fn state_with(sys: &System, q: &Queues) -> Option<State> {
    if !crate::preflight::is_supported_model(sys) {
        return None;
    }
    let have = installed_packages(sys);
    let has = |p: &str| have.iter().any(|h| h == p);
    let mut rows = Vec::new();
    let row = |label, ok: bool, good: String, bad: String, bad_status| CheckRow {
        label,
        status: if ok { Status::Ok } else { bad_status },
        reason: if ok { good } else { bad },
    };

    let cups = has("cups") && (enabled(sys, "cups.socket") || enabled(sys, "cups.service"));
    rows.push(row(
        "Print service",
        cups,
        "CUPS installed and started at boot.".into(),
        format!("CUPS is missing or not started at boot, so nothing can print. {FIX}"),
        Status::Error,
    ));
    let avahi = has("avahi") && enabled(sys, "avahi-daemon.service");
    rows.push(row(
        "Discovery",
        avahi,
        "avahi finds network printers.".into(),
        format!("avahi is missing or off, so network printers are not found. {FIX}"),
        Status::Warning,
    ));
    rows.push(row(
        "Name lookup",
        local_names_resolve(sys),
        "printer names ending in .local resolve.".into(),
        format!("printer names ending in .local do not resolve, so network printers fail to print. {FIX}"),
        Status::Warning,
    ));
    if ufw_active(sys) {
        rows.push(row(
            "Firewall",
            ufw_allows_mdns(sys),
            "UFW lets printer announcements (mDNS, UDP 5353) in.".into(),
            format!("UFW blocks printer announcements (mDNS, UDP 5353), so new network printers do not show up. {FIX}"),
            Status::Warning,
        ));
    }
    rows.push(row(
        "USB printers",
        has("ipp-usb"),
        "ipp-usb installed for driverless USB printers.".into(),
        format!("ipp-usb is missing, so most modern USB printers are not found. {FIX}"),
        Status::Warning,
    ));
    rows.push(row(
        "Settings page",
        has("print-manager"),
        "System Settings > Printers available.".into(),
        format!("print-manager is missing, so System Settings has no Printers page. {FIX}"),
        Status::Warning,
    ));
    if let Some(why) = &q.unreadable {
        let running = Finding::warning(
            ITEM,
            format!("cannot list the printers: {why}. Start it with `sudo systemctl enable --now cups.socket`, or run `sudo ltmb install printers`."),
        );
        return Some(State { running, rows });
    }
    if !q.names.is_empty() {
        rows.push(row(
            "Default printer",
            q.default.is_some(),
            format!("{} is the default.", q.default.clone().unwrap_or_default()),
            "no default printer, so programs may ask every time. Pick one in System Settings > Printers.".into(),
            Status::Warning,
        ));
    }
    let running = match q.names.len() {
        0 => Finding::ok(
            ITEM,
            "no printer set up yet. Add one in System Settings > Printers; network printers on the same network are listed by themselves.",
        ),
        n => Finding::ok(
            ITEM,
            format!(
                "{n} printer{} set up: {}.",
                if n == 1 { "" } else { "s" },
                q.names.join(", ")
            ),
        ),
    };
    let running = if q.found.is_empty() {
        running
    } else {
        Finding::ok(
            ITEM,
            format!(
                "{} Also found on the network (usable without setup): {}.",
                running.message.trim_end_matches('.').to_string() + ".",
                q.found.join(", ")
            ),
        )
    };
    Some(State { running, rows })
}

pub fn state(sys: &System) -> Option<State> {
    if !crate::preflight::is_supported_model(sys) {
        return None;
    }
    state_with(sys, &queues(sys))
}

pub fn check(sys: &System) -> Vec<Finding> {
    state(sys).map(|s| s.findings()).unwrap_or_default()
}

// ---- Install and uninstall --------------------------------------------------

struct Plan {
    packages: Vec<&'static str>,
    services: Vec<&'static str>,
    nsswitch: bool,
    firewall: bool,
    default: Option<String>,
}

fn plan(sys: &System, q: &Queues) -> Result<Plan, String> {
    if !crate::preflight::is_supported_model(sys) {
        return Err(format!("this is not a {}", crate::preflight::MODEL));
    }
    let services = ["cups.socket", "avahi-daemon.service"]
        .into_iter()
        .filter(|u| !enabled(sys, u))
        .collect();
    let nsswitch = !local_names_resolve(sys);
    if nsswitch && hosts_line(sys).is_none() {
        return Err(format!(
            "{NSSWITCH} has no hosts: line. Fix it by hand first"
        ));
    }
    Ok(Plan {
        packages: missing_packages(sys),
        services,
        nsswitch,
        firewall: ufw_active(sys) && !ufw_allows_mdns(sys),
        default: match (q.names.as_slice(), &q.default) {
            ([only], None) => Some(only.clone()),
            _ => None,
        },
    })
}

/// The `hosts:` line with nss-mdns added before `resolve` (or `dns`).
pub fn with_mdns(line: &str) -> String {
    let words: Vec<&str> = line.split_whitespace().collect();
    let at = words
        .iter()
        .position(|w| *w == "resolve")
        .or_else(|| words.iter().position(|w| *w == "dns"))
        .unwrap_or(words.len());
    let mut out: Vec<&str> = words[..at].to_vec();
    out.push(NSS_TOKEN);
    out.extend(&words[at..]);
    out.join(" ")
}

fn replace_hosts(text: &str, f: impl Fn(&str) -> String) -> String {
    let mut out: String = text
        .lines()
        .map(|l| {
            if l.trim_start().starts_with("hosts:") {
                f(l)
            } else {
                l.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if text.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// What install or uninstall would change, for the check-before-acting dialog.
pub fn preview(sys: &System, install: bool) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if install {
        let p = plan(sys, &queues(sys))?;
        if !p.packages.is_empty() {
            out.push(format!(
                "Install {} with pacman (needs internet).",
                p.packages.join(", ")
            ));
        }
        if !p.services.is_empty() {
            out.push(format!(
                "Start {} now and at every boot.",
                p.services.join(" and ")
            ));
        }
        if p.nsswitch {
            out.push(format!(
                "Add `{NSS_TOKEN}` to the hosts: line of {NSSWITCH}, so .local printer names resolve (a backup is kept)."
            ));
        }
        if p.firewall {
            out.push(format!(
                "Allow printer announcements ({UFW_RULE}) through the UFW firewall."
            ));
        }
        if let Some(d) = &p.default {
            out.push(format!(
                "Make {d} the default printer (it is the only one)."
            ));
        }
        if out.is_empty() {
            out.push("Nothing to change: printing is already set up.".to_string());
        } else if !Manifest::load(sys)?.components.contains_key(ID) {
            out.push(format!("Record what was added in {MANIFEST_PATH}."));
        }
        return Ok(out);
    }
    let Some(r) = Manifest::load(sys)?.components.get(ID).cloned() else {
        return Ok(out);
    };
    if r.added_names.iter().any(|n| n == NSS_TAG) {
        out.push(format!(
            "Take `{NSS_TOKEN}` off the hosts: line of {NSSWITCH}."
        ));
    }
    if r.added_names.iter().any(|n| n == UFW_TAG) {
        out.push(format!("Remove the UFW rule for {UFW_RULE}."));
    }
    out.push("Packages, services and your printers stay.".to_string());
    Ok(out)
}

/// Prepare the system for printing. Safe to run again. `exec` is `None` on a
/// copy of the system files: then only files are written.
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
    let q = queues(sys);
    let p = match plan(sys, &q) {
        Ok(p) => p,
        Err(e) => {
            report.refuse(ITEM, e, emit);
            return (report, false);
        }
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

    // 1. Packages.
    if !p.packages.is_empty() {
        match exec.as_mut() {
            None => report.push_emit(
                Finding::warning(
                    ITEM,
                    format!(
                        "{} not installed, because this is a copy of the system files.",
                        p.packages.join(", ")
                    ),
                ),
                emit,
            ),
            Some(run) => {
                let mut args = vec!["-S", "--needed", "--noconfirm"];
                args.extend(p.packages.iter().copied());
                report.push_emit(
                    Finding::ok(ITEM, format!("installing {}...", p.packages.join(", "))),
                    emit,
                );
                match run("pacman", &args, &[("LC_ALL", "C")]) {
                    Ok(()) => {
                        changed = true;
                        report.push_emit(Finding::ok(ITEM, "packages installed."), emit);
                    }
                    Err(e) => {
                        report.refuse(ITEM, format!("pacman failed ({e}). Check the internet connection, or run `sudo pacman -Syu` first"), emit);
                        return (report, false);
                    }
                }
            }
        }
    }

    // 2. Services.
    if let Some(run) = exec.as_mut() {
        for unit in &p.services {
            match run("systemctl", &["enable", "--now", unit], &[]) {
                Ok(()) => {
                    changed = true;
                    report.push_emit(
                        Finding::ok(ITEM, format!("{unit} started and enabled at boot.")),
                        emit,
                    );
                }
                Err(e) => report.push_emit(
                    Finding::error(ITEM, format!("cannot enable {unit} ({e}).")),
                    emit,
                ),
            }
        }
    }

    // 3. Name lookup for .local printers.
    if p.nsswitch {
        let backup = format!("{NSSWITCH}.lt-macbook81-{now}");
        let text = sys.read(NSSWITCH).unwrap_or_default();
        let step = sys
            .backup(NSSWITCH, &backup)
            .map_err(|e| format!("cannot back up {NSSWITCH}: {e}"))
            .and_then(|_| {
                sys.replace_file(NSSWITCH, &replace_hosts(&text, with_mdns))
                    .map_err(|e| format!("cannot write {NSSWITCH}: {e}"))
            });
        match step {
            Ok(()) => {
                record.backups.push(backup);
                if !record.added_names.iter().any(|n| n == NSS_TAG) {
                    record.added_names.push(NSS_TAG.to_string());
                }
                changed = true;
                report.push_emit(
                    Finding::ok(
                        ITEM,
                        format!("{NSSWITCH}: .local printer names now resolve."),
                    ),
                    emit,
                );
            }
            Err(e) => report.push_emit(Finding::error(ITEM, format!("{e}.")), emit),
        }
    }

    // 4. Firewall.
    if p.firewall {
        if let Some(run) = exec.as_mut() {
            match run(
                "ufw",
                &[
                    "allow",
                    UFW_RULE,
                    "comment",
                    "lt-macbook81 printer discovery",
                ],
                &[],
            ) {
                Ok(()) => {
                    if !record.added_names.iter().any(|n| n == UFW_TAG) {
                        record.added_names.push(UFW_TAG.to_string());
                    }
                    changed = true;
                    report.push_emit(
                        Finding::ok(
                            ITEM,
                            format!("UFW now lets printer announcements ({UFW_RULE}) in."),
                        ),
                        emit,
                    );
                }
                Err(e) => report.push_emit(
                    Finding::error(ITEM, format!("cannot add the UFW rule ({e}).")),
                    emit,
                ),
            }
        }
    }

    // 5. The only printer becomes the default.
    if let (Some(d), Some(run)) = (&p.default, exec.as_mut()) {
        match run("lpadmin", &["-d", d], &[]) {
            Ok(()) => {
                changed = true;
                report.push_emit(
                    Finding::ok(ITEM, format!("{d} is now the default printer.")),
                    emit,
                );
            }
            Err(e) => report.push_emit(
                Finding::warning(
                    ITEM,
                    format!(
                        "cannot make {d} the default ({e}). Pick it in System Settings > Printers."
                    ),
                ),
                emit,
            ),
        }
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
        let msg = if changed {
            "done. Add a printer in System Settings > Printers; network printers on the same network are listed by themselves, USB printers when plugged in."
        } else {
            "printing is already set up, nothing to change."
        };
        report.push_emit(Finding::ok(ITEM, msg), emit);
    }
    (report, changed)
}

/// Undo the settings install changed. Packages and printers stay.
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
    if record.added_names.iter().any(|n| n == NSS_TAG) {
        let text = sys.read(NSSWITCH).unwrap_or_default();
        let without = replace_hosts(&text, |l| l.replace(&format!(" {NSS_TOKEN}"), ""));
        if without == text {
            report.push_emit(
                Finding::ok(
                    ITEM,
                    format!("{NSSWITCH} no longer has the added lookup; left as it is."),
                ),
                emit,
            );
        } else {
            match sys.replace_file(NSSWITCH, &without) {
                Ok(()) => report.push_emit(
                    Finding::ok(ITEM, format!("took the added lookup off {NSSWITCH}.")),
                    emit,
                ),
                Err(e) => report.push_emit(
                    Finding::error(ITEM, format!("cannot write {NSSWITCH}: {e}.")),
                    emit,
                ),
            }
        }
    }
    if record.added_names.iter().any(|n| n == UFW_TAG) {
        if let Some(run) = exec.as_mut() {
            match run("ufw", &["delete", "allow", UFW_RULE], &[]) {
                Ok(()) => report.push_emit(
                    Finding::ok(ITEM, format!("removed the UFW rule for {UFW_RULE}.")),
                    emit,
                ),
                Err(e) => report.push_emit(
                    Finding::error(ITEM, format!("cannot remove the UFW rule ({e}).")),
                    emit,
                ),
            }
        }
    }
    super::forget(sys, &mut manifest, ID, ITEM, &mut report, emit);
    report.push_emit(
        Finding::ok(ITEM, "packages, services and printers stay."),
        emit,
    );
    (report, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    fn machine(packages: &[&str]) -> TempDir {
        let d = TempDir::new("printers");
        d.write("sys/class/dmi/id/product_name", "MacBook8,1\n");
        for p in packages {
            d.write(&format!("var/lib/pacman/local/{p}-1:2.0.1-3.1/desc"), "");
        }
        d.write(
            "etc/nsswitch.conf",
            "passwd: files\nhosts: mymachines resolve [!UNAVAIL=return] files myhostname dns\n",
        );
        d
    }

    fn enable(d: &TempDir, wants: &str, unit: &str) {
        d.write(&format!("etc/systemd/system/{wants}/{unit}"), "");
    }

    #[test]
    fn package_names_drop_version_and_release() {
        let d = machine(&["cups", "cups-filters", "nss-mdns"]);
        let mut names = installed_packages(&System::at(d.path()));
        names.sort();
        assert_eq!(names, ["cups", "cups-filters", "nss-mdns"]);
    }

    #[test]
    fn ufw_laptop_needs_firewall_usb_and_settings_page() {
        let d = machine(&["cups", "cups-filters", "ghostscript", "avahi", "nss-mdns"]);
        enable(&d, "sockets.target.wants", "cups.socket");
        enable(&d, "multi-user.target.wants", "avahi-daemon.service");
        enable(&d, "sysinit.target.wants", "systemd-resolved.service");
        d.write("etc/ufw/ufw.conf", "ENABLED=yes\nLOGLEVEL=low\n");
        d.write(
            "etc/ufw/user.rules",
            "### tuple ### allow tcp 1714:1764 0.0.0.0/0 any 0.0.0.0/0 in\n",
        );
        d.write(
            "etc/cups/printers.conf",
            "<Printer Office_Printer-1>\nDeviceURI ipp://x.local/ipp/print\n</Printer>\n",
        );
        let sys = System::at(d.path());
        let s = state(&sys).unwrap();
        let bad: Vec<&str> = s
            .rows
            .iter()
            .filter(|r| r.status != Status::Ok)
            .map(|r| r.label)
            .collect();
        assert_eq!(
            bad,
            [
                "Firewall",
                "USB printers",
                "Settings page",
                "Default printer"
            ]
        );
        assert!(s.running.message.contains("Office_Printer-1"));

        let lines = preview(&sys, true).unwrap();
        assert!(lines[0].contains("ipp-usb, print-manager"), "{lines:?}");
        assert!(
            !lines.iter().any(|l| l.contains("nsswitch")),
            "name lookup already works"
        );
        assert!(lines.iter().any(|l| l.contains("5353/udp")));
        assert!(lines
            .iter()
            .any(|l| l.contains("Office_Printer-1 the default")));

        let mut calls = Vec::new();
        let mut run = |prog: &str, args: &[&str], _: &[(&str, &str)]| -> Result<(), String> {
            calls.push(format!("{prog} {}", args.join(" ")));
            Ok(())
        };
        let (report, changed) = install(&sys, 9, Some(&mut run), &mut |_| {});
        assert!(changed, "{}", report.to_text(true));
        assert_eq!(
            calls,
            [
                "pacman -S --needed --noconfirm ipp-usb print-manager",
                "ufw allow 5353/udp comment lt-macbook81 printer discovery",
                "lpadmin -d Office_Printer-1",
            ]
        );
        let m = Manifest::load(&sys).unwrap();
        assert_eq!(m.components[ID].added_names, [UFW_TAG]);
        let mut calls2 = Vec::new();
        let mut run2 = |prog: &str, args: &[&str], _: &[(&str, &str)]| -> Result<(), String> {
            calls2.push(format!("{prog} {}", args.join(" ")));
            Ok(())
        };
        let (_, changed) = uninstall(&sys, Some(&mut run2), &mut |_| {});
        assert!(changed);
        assert_eq!(calls2, ["ufw delete allow 5353/udp"]);
    }

    #[test]
    fn nsswitch_gets_mdns_when_nothing_resolves_local_names() {
        let d = machine(&PACKAGES);
        enable(&d, "sockets.target.wants", "cups.socket");
        enable(&d, "multi-user.target.wants", "avahi-daemon.service");
        // resolved is not running, so `resolve` cannot answer .local names.
        let sys = System::at(d.path());
        let s = state(&sys).unwrap();
        assert!(s
            .rows
            .iter()
            .any(|r| r.label == "Name lookup" && r.status == Status::Warning));
        let (_, changed) = install(&sys, 9, None, &mut |_| {});
        assert!(changed);
        assert_eq!(
            hosts_line(&sys).unwrap(),
            "hosts: mymachines mdns_minimal [NOTFOUND=return] resolve [!UNAVAIL=return] files myhostname dns"
        );
        assert!(sys.is_file("/etc/nsswitch.conf.lt-macbook81-9"));
        assert!(local_names_resolve(&sys));
        let (_, again) = install(&sys, 10, None, &mut |_| {});
        assert!(!again, "second run changes nothing");
        uninstall(&sys, None, &mut |_| {});
        assert_eq!(
            sys.read(NSSWITCH).unwrap(),
            "passwd: files\nhosts: mymachines resolve [!UNAVAIL=return] files myhostname dns\n"
        );
    }

    #[test]
    fn resolved_with_mdns_off_does_not_count() {
        let d = machine(&[]);
        enable(&d, "sysinit.target.wants", "systemd-resolved.service");
        let sys = System::at(d.path());
        assert!(local_names_resolve(&sys));
        d.write(
            "etc/systemd/resolved.conf.d/x.conf",
            "[Resolve]\nMulticastDNS=no\n",
        );
        assert!(!local_names_resolve(&sys));
    }

    #[test]
    fn ufw_rule_is_recognised() {
        let d = machine(&[]);
        d.write(
            "etc/ufw/user.rules",
            "### tuple ### allow udp 5353 0.0.0.0/0 any 0.0.0.0/0 in comment=6c74\n",
        );
        assert!(ufw_allows_mdns(&System::at(d.path())));
    }

    #[test]
    fn stopped_print_service_is_a_warning_not_no_printers() {
        let d = machine(&PACKAGES);
        let sys = System::at(d.path());
        let q = Queues {
            unreadable: Some("the print service (CUPS) is not running".into()),
            ..Default::default()
        };
        let s = state_with(&sys, &q).unwrap();
        assert_eq!(s.running.status, Status::Warning);
        assert!(s.running.message.contains("cannot list the printers"));
        assert!(!s.running.message.contains("no printer set up"));
        assert!(!s.rows.iter().any(|r| r.label == "Default printer"));
    }

    #[test]
    fn found_printers_are_listed_but_not_counted() {
        let d = machine(&PACKAGES);
        let sys = System::at(d.path());
        let q = Queues {
            names: vec!["Office_Printer-1".into()],
            default: None,
            found: vec!["Office_Printer_1".into()],
            ..Default::default()
        };
        let s = state_with(&sys, &q).unwrap();
        assert!(
            s.running
                .message
                .starts_with("1 printer set up: Office_Printer-1."),
            "{}",
            s.running.message
        );
        assert!(s
            .running
            .message
            .contains("Also found on the network (usable without setup): Office_Printer_1."));
        assert_eq!(
            plan(&sys, &q).unwrap().default.as_deref(),
            Some("Office_Printer-1")
        );
    }

    #[test]
    fn other_models_are_skipped() {
        let d = machine(&[]);
        d.write("sys/class/dmi/id/product_name", "MacBookAir7,2\n");
        assert!(check(&System::at(d.path())).is_empty());
    }
}
