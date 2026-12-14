//! Keyboard and trackpad.
//!
//! On the MacBook8,1 the built-in `dw_dmac_pci` driver breaks `applespi` (SPI
//! timeouts, no keyboard or trackpad). It is disabled with
//! `initcall_blacklist=<name>` on the kernel command line, where `<name>` is
//! the symbol of the function the kernel calls for this initcall:
//!
//! - Kernels built with Clang CFI/LTO (CachyOS 7.x) call a generated stub,
//!   `__initstub__kmod_dw_dmac_pci__<n>_<n>_dw_pci_driver_init<n>`. That name
//!   changes with every build, so after each kernel update the new name must be
//!   added to `/etc/default/limine` and the boot entries rebuilt.
//! - Other kernels (CachyOS 6.18 LTS) call `dw_pci_driver_init` directly; the
//!   `__initcall__kmod_...` symbol there is only a data entry and does not match.
//!   The plain name is stable across builds.
//!
//! Old names stay on the line: the kernel ignores names it does not have.
//!
//! Names come from `/proc/kallsyms` for the running kernel and from
//! `System.map` (shipped in the headers package) for every other kernel.

use std::collections::BTreeSet;

use crate::kernels::{self, Kernel};
use crate::manifest::{ComponentRecord, Manifest, MANIFEST_PATH};
use crate::preflight::LIMINE_CONFIG;
use serde::Serialize;

use crate::status::{Finding, Report, Status};
use crate::system::System;

const ITEM: &str = "Keyboard";
const KEY: &str = "initcall_blacklist=";
const NAME_PREFIX: &str = "__initstub__kmod_dw_dmac_pci__";
const NAME_MIDDLE: &str = "_dw_pci_driver_init";
/// The init function itself, called directly when there is no stub.
const PLAIN_NAME: &str = "dw_pci_driver_init";

/// The name(s) to blacklist for one kernel, from its System.map or kallsyms text.
/// Prefers the generated stubs; falls back to the plain function name when the
/// kernel has no stub but does have the function.
pub fn find_initcall_names(text: &str) -> BTreeSet<String> {
    let stubs = find_stub_names(text);
    if !stubs.is_empty() {
        return stubs;
    }
    // Symbol file lines: "<address> <type> <symbol> [module]".
    let has_plain = text.lines().any(|l| {
        let mut cols = l.split_whitespace();
        matches!(cols.nth(1), Some("t" | "T")) && cols.next() == Some(PLAIN_NAME)
    });
    let mut names = BTreeSet::new();
    if has_plain {
        names.insert(PLAIN_NAME.to_string());
    }
    names
}

/// Every `__initstub__kmod_dw_dmac_pci__<n>_<n>_dw_pci_driver_init<n>` in `text`.
fn find_stub_names(text: &str) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let mut rest = text;
    while let Some(start) = rest.find(NAME_PREFIX) {
        let candidate = &rest[start..];
        if let Some(len) = match_name(candidate) {
            names.insert(candidate[..len].to_string());
        }
        rest = &rest[start + NAME_PREFIX.len()..];
    }
    names
}

/// Length of a full initcall name at the start of `s`, if one is there.
fn match_name(s: &str) -> Option<usize> {
    let b = s.as_bytes();
    let mut i = NAME_PREFIX.len();
    let digits = |i: &mut usize| {
        let start = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        *i > start
    };
    if !digits(&mut i) || b.get(i) != Some(&b'_') {
        return None;
    }
    i += 1;
    if !digits(&mut i) || !s[i..].starts_with(NAME_MIDDLE) {
        return None;
    }
    i += NAME_MIDDLE.len();
    if !digits(&mut i) {
        return None;
    }
    // Reject a longer identifier that merely starts with a valid name.
    match b.get(i) {
        Some(c) if c.is_ascii_alphanumeric() || *c == b'_' => None,
        _ => Some(i),
    }
}

/// Indexes of the active lines of the Limine settings that contain `initcall_blacklist=`.
fn blacklist_lines(config: &str) -> Vec<usize> {
    config
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim_start().starts_with('#') && l.contains(KEY))
        .map(|(i, _)| i)
        .collect()
}

/// Byte range of the comma-separated value after `initcall_blacklist=` in `line`.
fn value_range(line: &str) -> (usize, usize) {
    let start = line.find(KEY).map(|i| i + KEY.len()).unwrap_or(line.len());
    let end = line[start..]
        .find(|c: char| c.is_whitespace() || c == '"' || c == '\'')
        .map(|i| start + i)
        .unwrap_or(line.len());
    (start, end)
}

/// Names already listed on the active `initcall_blacklist=` lines.
fn configured_names(config: &str) -> BTreeSet<String> {
    let lines: Vec<&str> = config.lines().collect();
    blacklist_lines(config)
        .into_iter()
        .flat_map(|i| {
            let (s, e) = value_range(lines[i]);
            lines[i][s..e]
                .split(',')
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .filter(|n| !n.is_empty())
        .collect()
}

/// Where a kernel's initcall names were found, if anywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelNames {
    pub kernel: Kernel,
    pub running: bool,
    pub names: BTreeSet<String>,
    /// A symbol file that exists but this user cannot read (System.map can be root-only).
    pub unreadable: Option<String>,
}

/// Look up the initcall names of every installed CachyOS kernel.
pub fn kernel_names(sys: &System) -> Vec<KernelNames> {
    let running = kernels::running(sys);
    kernels::installed(sys)
        .into_iter()
        .map(|kernel| {
            let is_running = running.as_deref() == Some(kernel.version.as_str());
            let mut sources = Vec::new();
            if is_running {
                sources.push("/proc/kallsyms".to_string());
            }
            sources.push(format!(
                "/usr/lib/modules/{}/build/System.map",
                kernel.version
            ));
            sources.push(format!("/boot/System.map-{}", kernel.version));
            // First source that yields a name wins.
            let names = sources
                .iter()
                .filter_map(|p| sys.read(p))
                .map(|text| find_initcall_names(&text))
                .find(|n| !n.is_empty())
                .unwrap_or_default();
            let unreadable = sources
                .iter()
                .find(|p| sys.exists(p) && sys.read(p).is_none())
                .cloned();
            KernelNames {
                kernel,
                running: is_running,
                names,
                unreadable,
            }
        })
        .collect()
}

pub(crate) fn headers_package(k: &Kernel) -> String {
    format!("{}-headers", k.pkgbase)
}

/// One kernel's line in the details table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct KernelRow {
    pub version: String,
    pub running: bool,
    pub status: Status,
    /// The reason without the version prefix, for a table column.
    pub reason: String,
}

/// Everything the read-only check found, grouped for the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// Problems with the settings file itself, or no kernels found.
    pub notes: Vec<Finding>,
    pub hook_installed: bool,
    pub hook: Finding,
    pub kernels: Vec<KernelRow>,
}

impl State {
    /// The flat list printed by `ltmb check`: notes, hook, then one line per kernel.
    pub fn findings(&self) -> Vec<Finding> {
        let mut out = self.notes.clone();
        out.push(self.hook.clone());
        out.extend(
            self.kernels
                .iter()
                .map(|k| Finding::new(k.status, ITEM, format!("{}: {}", k.version, k.reason))),
        );
        out
    }
}

/// Read-only check: is the right initcall name on the boot line for every kernel?
pub fn check(sys: &System) -> Vec<Finding> {
    state(sys).map(|s| s.findings()).unwrap_or_default()
}

/// Read-only state of the module; `None` when the Limine settings are missing
/// (preflight reports that).
pub fn state(sys: &System) -> Option<State> {
    let config = sys.read(LIMINE_CONFIG)?;
    let configured = configured_names(&config);
    let cmdline = sys.read("/proc/cmdline").unwrap_or_default();
    let mut notes = Vec::new();

    let line_count = blacklist_lines(&config).len();
    if line_count > 1 {
        notes.push(Finding::warning(
            ITEM,
            format!(
                "{LIMINE_CONFIG} has {line_count} {KEY} lines, automatic updates need exactly one. Merge them by hand."
            ),
        ));
    }

    let hook_installed = sys.exists(HOOK_PATH);
    let hook = if hook_installed {
        Finding::ok(
            ITEM,
            "pacman hook installed, kernel updates keep the keyboard working.",
        )
    } else {
        Finding::warning(
            ITEM,
            "pacman hook not installed, the next kernel update can break the keyboard. Run `sudo ltmb install keyboard`.",
        )
    };

    let all = kernel_names(sys);
    if all.is_empty() {
        notes.push(Finding::error(
            ITEM,
            "no installed CachyOS kernel found in /usr/lib/modules.",
        ));
    }
    let kernels = all
        .into_iter()
        .map(|k| {
            let (status, reason) = if k.names.is_empty() {
                let reason = match &k.unreadable {
                    Some(path) => format!(
                        "cannot check, {path} is readable only by root. Run `sudo ltmb check`."
                    ),
                    None => format!(
                        "cannot check, System.map missing. Install {}.",
                        headers_package(&k.kernel)
                    ),
                };
                (Status::Warning, reason)
            } else if !k.names.iter().any(|n| configured.contains(n)) {
                let list: Vec<_> = k.names.iter().cloned().collect();
                (
                    Status::Error,
                    format!(
                        "initcall name {} is not on the boot line. Run `sudo ltmb install keyboard` to add it.",
                        list.join(", ")
                    ),
                )
            } else if k.running && !k.names.iter().any(|n| cmdline.contains(n.as_str())) {
                (
                    Status::Warning,
                    format!(
                        "name is in {LIMINE_CONFIG} but not in the running boot line. Run `sudo limine-mkinitcpio`, then reboot."
                    ),
                )
            } else {
                (Status::Ok, "initcall name is on the boot line.".to_string())
            };
            KernelRow { version: k.kernel.version, running: k.running, status, reason }
        })
        .collect();

    Some(State {
        notes,
        hook_installed,
        hook,
        kernels,
    })
}

/// What the fix would change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixPlan {
    /// Names to add, sorted.
    pub missing: Vec<String>,
    /// Kernels whose name could not be found; they stay unprotected.
    pub unknown: Vec<Kernel>,
    /// New contents of the Limine settings, when something is missing.
    pub new_config: Option<String>,
}

/// Work out the change without writing anything.
/// Refuses (returns an Error finding) when the Limine settings cannot be edited safely.
pub fn plan_fix(sys: &System) -> Result<FixPlan, Finding> {
    let config = sys.read(LIMINE_CONFIG).ok_or_else(|| {
        Finding::error(
            ITEM,
            format!("{LIMINE_CONFIG} not found. Nothing was changed."),
        )
    })?;
    let configured = configured_names(&config);

    let mut missing = BTreeSet::new();
    let mut unknown = Vec::new();
    for k in kernel_names(sys) {
        if k.names.is_empty() {
            unknown.push(k.kernel);
        } else {
            missing.extend(k.names.into_iter().filter(|n| !configured.contains(n)));
        }
    }
    let missing: Vec<String> = missing.into_iter().collect();
    if missing.is_empty() {
        return Ok(FixPlan {
            missing,
            unknown,
            new_config: None,
        });
    }

    let lines = blacklist_lines(&config);
    if lines.len() != 1 {
        return Err(Finding::error(
            ITEM,
            format!(
                "{LIMINE_CONFIG} has {} {KEY} lines, expected exactly one. Add {} by hand. Nothing was changed.",
                lines.len(),
                missing.join(", ")
            ),
        ));
    }

    let new_config = edit_blacklist(&config, &missing, &[]);
    Ok(FixPlan {
        missing,
        unknown,
        new_config: Some(new_config),
    })
}

/// Return `config` with `add` appended to and `remove` taken out of its single
/// active `initcall_blacklist=` line. The caller has checked there is exactly one.
fn edit_blacklist(config: &str, add: &[String], remove: &[String]) -> String {
    let index = blacklist_lines(config)[0];
    let mut lines: Vec<String> = config.lines().map(str::to_string).collect();
    let line = &lines[index];
    let (start, end) = value_range(line);
    let mut names: Vec<&str> = line[start..end]
        .split(',')
        .filter(|n| !n.is_empty() && !remove.iter().any(|r| r == n))
        .collect();
    names.extend(add.iter().map(String::as_str));
    lines[index] = format!("{}{}{}", &line[..start], names.join(","), &line[end..]);
    let mut out = lines.join("\n");
    if config.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// Options for [`apply_fix`].
pub struct FixOptions<'a> {
    /// Report what would change without writing.
    pub dry_run: bool,
    /// Suffix for the backup file name, for example a Unix timestamp.
    pub backup_suffix: &'a str,
}

/// Result of [`fix`].
#[derive(Debug, Default)]
pub struct FixOutcome {
    pub report: Report,
    /// Names written to the boot line in this run.
    pub added: Vec<String>,
    /// Backup of the Limine settings made in this run.
    pub backup: Option<String>,
    /// True when the settings could not be edited safely (nothing was written).
    pub blocked: bool,
}

/// Rebuilds the boot entries; `None` when working on a copy of the system files.
pub type Regenerate<'a> = Option<&'a mut dyn FnMut() -> Result<(), String>>;

/// Add missing names to the Limine settings and rebuild the boot entries.
/// Same as [`fix`], returning only the report and whether anything was written.
pub fn apply_fix(sys: &System, opts: &FixOptions, regenerate: Regenerate) -> (Report, bool) {
    let out = fix(sys, opts, regenerate, &mut |_| {});
    let changed = !out.added.is_empty();
    (out.report, changed)
}

/// Add missing names to the Limine settings and rebuild the boot entries.
///
/// Side effects (only when not a dry run and something is missing): writes a
/// backup `/etc/default/limine.ltmb-<suffix>.bak`, replaces the settings file,
/// then calls `regenerate` (the CLI passes `limine-mkinitcpio`).
/// Every finding is passed to `emit` as soon as it happens.
pub fn fix(
    sys: &System,
    opts: &FixOptions,
    regenerate: Regenerate,
    emit: &mut dyn FnMut(&Finding),
) -> FixOutcome {
    let mut out = FixOutcome::default();
    let plan = match plan_fix(sys) {
        Ok(p) => p,
        Err(f) => {
            out.report.push_emit(f, emit);
            out.blocked = true;
            return out;
        }
    };

    for k in &plan.unknown {
        out.report.push_emit(
            Finding::error(
                ITEM,
                format!(
                    "{}: initcall name not found, so this kernel is not protected. Install {}, then run `sudo ltmb hook keyboard`. Until then boot another kernel.",
                    k.version,
                    headers_package(k)
                ),
            ),
            emit,
        );
    }

    let Some(new_config) = plan.new_config else {
        if plan.unknown.is_empty() {
            out.report.push_emit(
                Finding::ok(ITEM, "the boot line already has the name for every kernel."),
                emit,
            );
        }
        return out;
    };

    let names = plan.missing.join(", ");
    if opts.dry_run {
        out.report.push_emit(
            Finding::warning(
                ITEM,
                format!("would add {names} to {LIMINE_CONFIG} (dry run)."),
            ),
            emit,
        );
        return out;
    }

    match write_limine(
        sys,
        &new_config,
        opts.backup_suffix,
        regenerate,
        &mut out.report,
        emit,
    ) {
        Some(backup) => {
            out.added = plan.missing;
            out.backup = Some(backup);
        }
        None => out.blocked = true,
    }
    out
}

/// Back up and replace the Limine settings, then rebuild the boot entries.
/// Returns the backup path, or `None` when nothing was written.
fn write_limine(
    sys: &System,
    new_config: &str,
    backup_suffix: &str,
    regenerate: Regenerate,
    report: &mut Report,
    emit: &mut dyn FnMut(&Finding),
) -> Option<String> {
    // Two runs in the same second share a suffix; never overwrite an earlier backup.
    let backup = (1..)
        .map(|n| match n {
            1 => format!("{LIMINE_CONFIG}.ltmb-{backup_suffix}.bak"),
            n => format!("{LIMINE_CONFIG}.ltmb-{backup_suffix}-{n}.bak"),
        })
        .find(|p| !sys.exists(p))
        .expect("a free backup name");
    if let Err(e) = sys.backup(LIMINE_CONFIG, &backup) {
        report.push_emit(
            Finding::error(
                ITEM,
                format!("cannot back up {LIMINE_CONFIG}: {e}. Nothing was changed."),
            ),
            emit,
        );
        return None;
    }
    if let Err(e) = sys.replace_file(LIMINE_CONFIG, new_config) {
        report.push_emit(
            Finding::error(
                ITEM,
                format!("cannot write {LIMINE_CONFIG}: {e}. Backup is {backup}."),
            ),
            emit,
        );
        return None;
    }
    report.push_emit(
        Finding::ok(
            ITEM,
            format!("updated {LIMINE_CONFIG}. Backup is {backup}."),
        ),
        emit,
    );
    let rebuilt = match regenerate.map(|f| f()) {
        Some(Ok(())) => Finding::ok(
            ITEM,
            "boot entries rebuilt. The change takes effect at the next reboot.",
        ),
        Some(Err(e)) => Finding::error(
            ITEM,
            format!(
                "boot entries were not rebuilt: {e}. Run `sudo limine-mkinitcpio` before rebooting."
            ),
        ),
        None => Finding::warning(
            ITEM,
            "boot entries not rebuilt, because this is a copy of the system files.",
        ),
    };
    report.push_emit(rebuilt, emit);
    Some(backup)
}

// ---- Module install and uninstall -------------------------------------------

/// Where the pacman hook goes. Same path as the hand-installed Phase A hook,
/// so installing replaces it.
pub const HOOK_PATH: &str = "/etc/pacman.d/hooks/99-lt-macbook81-keyboard.hook";
const HOOK_TEMPLATE: &str = include_str!("../../../../assets/pacman/99-lt-macbook81-keyboard.hook");
const HOOK_EXEC_DEFAULT: &str = "/usr/local/bin/ltmb";
const ID: &str = "keyboard";

/// The hook file, running `ltmb` from `ltmb_path`.
pub fn hook_contents(ltmb_path: &str) -> String {
    HOOK_TEMPLATE.replace(
        &format!("Exec = {HOOK_EXEC_DEFAULT} "),
        &format!("Exec = {ltmb_path} "),
    )
}

/// Options for [`install`] and [`uninstall`].
pub struct ModuleOptions<'a> {
    pub backup_suffix: &'a str,
    /// Absolute path of the `ltmb` binary the hook should run.
    pub ltmb_path: &'a str,
    /// Uninstall only: also take the names this tool added off the boot line.
    pub remove_names: bool,
    /// Unix time, recorded as the install time.
    pub now: u64,
}

/// Install the keyboard module: add missing names (with backup and rebuild),
/// install the pacman hook, and record both in the manifest. Safe to run again.
/// Returns the report and whether anything was written.
pub fn install(
    sys: &System,
    opts: &ModuleOptions,
    regenerate: Regenerate,
    emit: &mut dyn FnMut(&Finding),
) -> (Report, bool) {
    let mut manifest = match Manifest::load(sys) {
        Ok(m) => m,
        Err(e) => {
            let mut r = Report::default();
            r.push_emit(
                Finding::error(ITEM, format!("{e}. Nothing was changed.")),
                emit,
            );
            return (r, false);
        }
    };

    let fix_opts = FixOptions {
        dry_run: false,
        backup_suffix: opts.backup_suffix,
    };
    let FixOutcome {
        mut report,
        added,
        backup,
        blocked,
    } = fix(sys, &fix_opts, regenerate, emit);
    if blocked {
        return (report, false);
    }
    // Kernels without a known name are reported as errors but do not stop the
    // install: the hook is what fixes them once their headers arrive.
    let mut changed = !added.is_empty();

    let wanted = hook_contents(opts.ltmb_path);
    let current = sys.read(HOOK_PATH);
    if current.as_deref() == Some(wanted.as_str()) {
        report.push_emit(
            Finding::ok(ITEM, format!("pacman hook already installed: {HOOK_PATH}.")),
            emit,
        );
    } else {
        let verb = if current.is_some() {
            "updated"
        } else {
            "installed"
        };
        if let Err(e) = sys.write_file(HOOK_PATH, &wanted, 0o644) {
            report.push_emit(
                Finding::error(ITEM, format!("cannot write {HOOK_PATH}: {e}.")),
                emit,
            );
            return (report, changed);
        }
        changed = true;
        report.push_emit(
            Finding::ok(
                ITEM,
                format!("pacman hook {verb}: {HOOK_PATH}. Kernel updates now keep the keyboard working."),
            ),
            emit,
        );
    }
    if opts.ltmb_path != HOOK_EXEC_DEFAULT && sys.exists(HOOK_EXEC_DEFAULT) {
        report.push_emit(
            Finding::warning(
                ITEM,
                format!("an older hand-installed copy is still at {HOOK_EXEC_DEFAULT}. Remove it with `sudo rm {HOOK_EXEC_DEFAULT}`."),
            ),
            emit,
        );
    }

    let record = manifest
        .components
        .entry(ID.to_string())
        .or_insert_with(|| ComponentRecord {
            installed_at: opts.now,
            ..Default::default()
        });
    let before = record.clone();
    if !record.files.iter().any(|f| f == HOOK_PATH) {
        record.files.push(HOOK_PATH.to_string());
    }
    for n in added {
        if !record.added_names.contains(&n) {
            record.added_names.push(n);
        }
    }
    record.backups.extend(backup);
    let record_changed = *record != before || !sys.exists(MANIFEST_PATH);
    if record_changed {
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

/// Uninstall the keyboard module: remove the pacman hook and, when asked,
/// the names this tool added. Names that were already there before stay.
pub fn uninstall(
    sys: &System,
    opts: &ModuleOptions,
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
    let record = manifest.components.get(ID).cloned();
    if record.is_none() && !sys.exists(HOOK_PATH) {
        report.push_emit(Finding::ok(ITEM, "not installed, nothing to do."), emit);
        return (report, false);
    }
    let mut changed = false;

    if opts.remove_names {
        let names = record
            .as_ref()
            .map(|r| r.added_names.clone())
            .unwrap_or_default();
        let config = sys.read(LIMINE_CONFIG).unwrap_or_default();
        let present: Vec<String> = names
            .into_iter()
            .filter(|n| configured_names(&config).contains(n))
            .collect();
        if present.is_empty() {
            report.push_emit(
                Finding::ok(ITEM, "no names added by this tool are on the boot line."),
                emit,
            );
        } else if blacklist_lines(&config).len() != 1 {
            report.push_emit(
                Finding::error(
                    ITEM,
                    format!(
                        "{LIMINE_CONFIG} no longer has exactly one {KEY} line. Remove {} by hand.",
                        present.join(", ")
                    ),
                ),
                emit,
            );
        } else {
            let new_config = edit_blacklist(&config, &[], &present);
            if write_limine(
                sys,
                &new_config,
                opts.backup_suffix,
                regenerate,
                &mut report,
                emit,
            )
            .is_some()
            {
                changed = true;
                report.push_emit(
                    Finding::ok(
                        ITEM,
                        format!("removed {} from the boot line.", present.join(", ")),
                    ),
                    emit,
                );
            }
        }
    }

    let files = record
        .as_ref()
        .map(|r| r.files.clone())
        .unwrap_or_else(|| vec![HOOK_PATH.to_string()]);
    for f in files {
        if !sys.exists(&f) {
            continue;
        }
        match sys.remove_file(&f) {
            Ok(()) => {
                changed = true;
                report.push_emit(
                    Finding::ok(
                        ITEM,
                        format!("removed {f}. Kernel updates no longer add new names."),
                    ),
                    emit,
                );
            }
            Err(e) => {
                report.push_emit(
                    Finding::error(ITEM, format!("cannot remove {f}: {e}.")),
                    emit,
                );
                return (report, changed);
            }
        }
    }

    super::forget(sys, &mut manifest, ID, ITEM, &mut report, emit);
    if !opts.remove_names {
        report.push_emit(
            Finding::ok(
                ITEM,
                "names on the boot line were kept; the kernel ignores names it does not have.",
            ),
            emit,
        );
    }
    (report, changed)
}

/// What [`install`] or [`uninstall`] would change, as plain sentences for the
/// window's "check before acting" dialog. Writes nothing. An empty list means
/// there is nothing to do; `Err` means the change would be refused.
pub fn preview(
    sys: &System,
    install: bool,
    remove_names: bool,
    ltmb_path: &str,
) -> Result<Vec<String>, String> {
    let manifest = Manifest::load(sys)?;
    let record = manifest.components.get(ID);
    let mut changes = Vec::new();
    let boot_edit = |changes: &mut Vec<String>, what: String| {
        changes.push(what);
        changes.push(format!(
            "A backup of {LIMINE_CONFIG} is saved next to it first."
        ));
        changes.push("The boot entries are rebuilt with `limine-mkinitcpio`.".to_string());
    };

    if install {
        let plan = plan_fix(sys).map_err(|f| f.message)?;
        if !plan.missing.is_empty() {
            boot_edit(
                &mut changes,
                format!(
                    "Add {} to the boot line in {LIMINE_CONFIG}.",
                    plan.missing.join(", ")
                ),
            );
        }
        match sys.read(HOOK_PATH) {
            Some(c) if c == hook_contents(ltmb_path) => {}
            Some(_) => changes.push(format!("Update the pacman hook {HOOK_PATH}.")),
            None => changes.push(format!(
                "Install the pacman hook {HOOK_PATH}, so kernel updates keep the keyboard working."
            )),
        }
        if !changes.is_empty() || record.is_none() {
            changes.push(format!("Record the install in {MANIFEST_PATH}."));
        }
        return Ok(changes);
    }

    if record.is_none() && !sys.exists(HOOK_PATH) {
        return Ok(changes);
    }
    if remove_names {
        let config = sys.read(LIMINE_CONFIG).unwrap_or_default();
        let configured = configured_names(&config);
        let present: Vec<String> = record
            .map(|r| r.added_names.clone())
            .unwrap_or_default()
            .into_iter()
            .filter(|n| configured.contains(n))
            .collect();
        if !present.is_empty() {
            if blacklist_lines(&config).len() != 1 {
                return Err(format!(
                    "{LIMINE_CONFIG} no longer has exactly one {KEY} line. Remove {} by hand.",
                    present.join(", ")
                ));
            }
            boot_edit(
                &mut changes,
                format!(
                    "Remove {} from the boot line in {LIMINE_CONFIG}.",
                    present.join(", ")
                ),
            );
        }
    }
    let files = record
        .map(|r| r.files.clone())
        .unwrap_or_else(|| vec![HOOK_PATH.to_string()]);
    for f in files.iter().filter(|f| sys.exists(f)) {
        changes.push(format!(
            "Remove {f}. Kernel updates no longer add new names."
        ));
    }
    if record.is_some() {
        changes.push(format!("Remove the record from {MANIFEST_PATH}."));
    }
    if !remove_names {
        changes.push(
            "Names on the boot line stay; the kernel ignores names it does not have.".to_string(),
        );
    }
    Ok(changes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Status;
    use crate::testutil::TempDir;

    const N437: &str = "__initstub__kmod_dw_dmac_pci__437_139_dw_pci_driver_init6";
    const N442: &str = "__initstub__kmod_dw_dmac_pci__442_139_dw_pci_driver_init6";
    const N451: &str = "__initstub__kmod_dw_dmac_pci__451_139_dw_pci_driver_init6";

    fn limine(names: &str) -> String {
        format!(
            "TARGET_OS_NAME=\"CachyOS\"\nKERNEL_CMDLINE[default]+=\"quiet splash initcall_blacklist={names} mem_sleep_default=s2idle\"\n"
        )
    }

    fn map(name: &str) -> String {
        format!("ffffffff81000000 T _stext\nffffffff83a1b2c0 t {name}\nffffffff83a1b2d0 t other\n")
    }

    /// A fake root: running kernel 7.3.8-1 (name N451), LTS kernel with N442.
    fn machine(config: &str, with_lts_map: bool) -> TempDir {
        let d = TempDir::new("kbd");
        d.write("etc/default/limine", config);
        d.write("proc/sys/kernel/osrelease", "7.3.8-1-cachyos\n");
        d.write("proc/kallsyms", &map(N451));
        d.write("proc/cmdline", "quiet splash initcall_blacklist=x");
        for (v, pkg) in [
            ("7.3.8-1-cachyos", "linux-cachyos"),
            ("6.18.55-2-cachyos-lts", "linux-cachyos-lts"),
        ] {
            d.write(&format!("usr/lib/modules/{v}/vmlinuz"), "");
            d.write(&format!("usr/lib/modules/{v}/pkgbase"), pkg);
        }
        if with_lts_map {
            d.write(
                "usr/lib/modules/6.18.55-2-cachyos-lts/build/System.map",
                &map(N442),
            );
        }
        d
    }

    /// Statuses of the per-kernel and boot-line findings (the hook line is tested separately).
    fn statuses(f: &[Finding]) -> Vec<Status> {
        f.iter()
            .filter(|f| !f.message.contains("pacman hook"))
            .map(|f| f.status)
            .collect()
    }

    fn opts() -> FixOptions<'static> {
        FixOptions {
            dry_run: false,
            backup_suffix: "1",
        }
    }

    #[test]
    fn finds_names() {
        let text = format!(
            "{N437} {N442}x\n{N442} __initstub__kmod_dw_dmac_pci__1_2_dw_pci_driver_init junk"
        );
        let names: Vec<_> = find_initcall_names(&text).into_iter().collect();
        // "...442_139..._init6x" is rejected (longer identifier); the clean 442 occurrence counts.
        assert_eq!(names, [N437, N442]);
        assert!(find_initcall_names("nothing here").is_empty());
    }

    #[test]
    fn uses_plain_name_when_kernel_has_no_stub() {
        // Excerpt of the 6.18.67-1-cachyos-lts System.map on the MacBook.
        let lts = "ffffffff8449c1f4 d __initcall__kmod_dw_dmac_pci__608_139_dw_pci_driver_init6\n\
                   ffffffff84280030 t __pfx_dw_pci_driver_init\n\
                   ffffffff84280040 t dw_pci_driver_init\n";
        let names: Vec<_> = find_initcall_names(lts).into_iter().collect();
        assert_eq!(names, ["dw_pci_driver_init"]);
        // With a stub present, only the stub counts.
        let both = format!("{lts}ffffffff83a1b2c0 t {N451}\n");
        let names: Vec<_> = find_initcall_names(&both).into_iter().collect();
        assert_eq!(names, [N451]);
    }

    #[test]
    fn fix_adds_plain_name_for_lts() {
        let d = machine(&limine(N451), false);
        d.write(
            "usr/lib/modules/6.18.55-2-cachyos-lts/build/System.map",
            "ffffffff84280040 t dw_pci_driver_init\n",
        );
        let sys = System::at(d.path());
        let (r, changed) = apply_fix(&sys, &opts(), Some(&mut || Ok(())));
        assert!(changed);
        assert_eq!(r.exit_code(), 0);
        assert_eq!(
            sys.read("/etc/default/limine").unwrap(),
            limine(&format!("{N451},dw_pci_driver_init"))
        );
    }

    #[test]
    fn reads_configured_names() {
        let c = limine(&format!("{N437},{N442}"));
        let names: Vec<_> = configured_names(&c).into_iter().collect();
        assert_eq!(names, [N437, N442]);
        assert!(configured_names("# KERNEL_CMDLINE+=\"initcall_blacklist=foo\"\n").is_empty());
    }

    #[test]
    fn check_reports_missing_name_as_error() {
        let d = machine(&limine(&format!("{N437},{N442}")), true);
        let f = check(&System::at(d.path()));
        // LTS first (sorted): name present -> OK. Running 7.3.8-1: missing -> Error.
        assert_eq!(statuses(&f), [Status::Ok, Status::Error]);
        assert!(f[2].message.contains(N451)); // f[0] is the hook line
    }

    #[test]
    fn check_all_ok_and_stale_cmdline() {
        let d = machine(&limine(&format!("{N442},{N451}")), true);
        d.write("proc/cmdline", &format!("initcall_blacklist={N442},{N451}"));
        assert_eq!(
            statuses(&check(&System::at(d.path()))),
            [Status::Ok, Status::Ok]
        );
        d.write("proc/cmdline", &format!("initcall_blacklist={N442}"));
        assert_eq!(
            statuses(&check(&System::at(d.path()))),
            [Status::Ok, Status::Warning]
        );
    }

    #[test]
    fn check_warns_without_system_map() {
        let d = machine(&limine(N451), false);
        d.write("proc/cmdline", &format!("initcall_blacklist={N451}"));
        let f = check(&System::at(d.path()));
        assert_eq!(statuses(&f), [Status::Warning, Status::Ok]);
        assert!(f[1].message.contains("linux-cachyos-lts-headers"));
    }

    #[test]
    fn check_explains_unreadable_system_map() {
        use std::os::unix::fs::PermissionsExt;
        let d = machine(&limine(N451), true);
        d.write("proc/cmdline", &format!("initcall_blacklist={N451}"));
        let map = d
            .path()
            .join("usr/lib/modules/6.18.55-2-cachyos-lts/build/System.map");
        std::fs::set_permissions(&map, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable_anyway = std::fs::read(&map).is_ok(); // true when tests run as root
        let f = check(&System::at(d.path()));
        if !readable_anyway {
            assert_eq!(f[1].status, Status::Warning);
            assert!(
                f[1].message.contains("readable only by root"),
                "{}",
                f[1].message
            );
        }
    }

    #[test]
    fn check_warns_on_two_lines() {
        let c = format!(
            "{}KERNEL_CMDLINE[lts]+=\"initcall_blacklist={N442}\"\n",
            limine(N451)
        );
        let d = machine(&c, true);
        assert_eq!(statuses(&check(&System::at(d.path())))[0], Status::Warning);
    }

    #[test]
    fn fix_adds_one_name_keeps_the_rest() {
        let d = machine(&limine(&format!("{N437},{N442}")), true);
        let sys = System::at(d.path());
        let mut ran = false;
        let mut rebuild = || {
            ran = true;
            Ok(())
        };
        let (r, changed) = apply_fix(&sys, &opts(), Some(&mut rebuild));
        assert!(changed && ran);
        assert_eq!(r.exit_code(), 0);
        assert_eq!(
            sys.read("/etc/default/limine").unwrap(),
            limine(&format!("{N437},{N442},{N451}"))
        );
        assert_eq!(
            sys.read("/etc/default/limine.ltmb-1.bak").unwrap(),
            limine(&format!("{N437},{N442}"))
        );
        assert_eq!(statuses(&check(&sys)), [Status::Ok, Status::Warning]); // reboot pending
    }

    #[test]
    fn fix_adds_two_names_to_empty_value() {
        let d = machine(&limine(""), true);
        let sys = System::at(d.path());
        let (_, changed) = apply_fix(&sys, &opts(), Some(&mut || Ok(())));
        assert!(changed);
        assert_eq!(
            sys.read("/etc/default/limine").unwrap(),
            limine(&format!("{N442},{N451}"))
        );
    }

    #[test]
    fn fix_does_nothing_when_up_to_date() {
        let d = machine(&limine(&format!("{N442},{N451}")), true);
        let sys = System::at(d.path());
        let (r, changed) = apply_fix(&sys, &opts(), Some(&mut || panic!("must not rebuild")));
        assert!(!changed);
        assert_eq!(statuses(&r.findings), [Status::Ok]);
        assert!(!sys.is_file("/etc/default/limine.ltmb-1.bak"));
    }

    #[test]
    fn fix_errors_when_a_kernel_has_no_name() {
        let d = machine(&limine(N451), false);
        let sys = System::at(d.path());
        let (r, changed) = apply_fix(&sys, &opts(), Some(&mut || panic!("must not rebuild")));
        assert!(!changed);
        assert_eq!(r.exit_code(), 2);
        assert!(r.findings[0].message.contains("linux-cachyos-lts-headers"));
    }

    #[test]
    fn fix_refuses_two_lines() {
        let c = format!(
            "{}KERNEL_CMDLINE[lts]+=\"initcall_blacklist={N437}\"\n",
            limine(N437)
        );
        let d = machine(&c, true);
        let sys = System::at(d.path());
        let (r, changed) = apply_fix(&sys, &opts(), Some(&mut || panic!("must not rebuild")));
        assert!(!changed);
        assert_eq!(r.exit_code(), 2);
        assert_eq!(sys.read("/etc/default/limine").unwrap(), c);
    }

    #[test]
    fn fix_refuses_no_line() {
        let c = "TARGET_OS_NAME=\"CachyOS\"\n";
        let d = machine(c, true);
        let sys = System::at(d.path());
        let (r, changed) = apply_fix(&sys, &opts(), Some(&mut || panic!("must not rebuild")));
        assert!(!changed);
        assert_eq!(r.exit_code(), 2);
    }

    #[test]
    fn dry_run_writes_nothing() {
        let c = limine(N437);
        let d = machine(&c, true);
        let sys = System::at(d.path());
        let o = FixOptions {
            dry_run: true,
            backup_suffix: "1",
        };
        let (r, changed) = apply_fix(&sys, &o, Some(&mut || panic!("must not rebuild")));
        assert!(!changed);
        assert_eq!(r.exit_code(), 1);
        assert_eq!(sys.read("/etc/default/limine").unwrap(), c);
    }

    #[test]
    fn rebuild_failure_is_an_error() {
        let d = machine(&limine(N442), true);
        let sys = System::at(d.path());
        let (r, changed) = apply_fix(
            &sys,
            &opts(),
            Some(&mut || Err("limine-mkinitcpio not found".into())),
        );
        assert!(changed);
        assert_eq!(r.exit_code(), 2);
    }

    // ---- install / uninstall ----

    fn module_opts() -> ModuleOptions<'static> {
        ModuleOptions {
            backup_suffix: "1",
            ltmb_path: "/usr/bin/ltmb",
            remove_names: false,
            now: 100,
        }
    }

    fn noop(_: &Finding) {}

    #[test]
    fn check_reports_hook_state() {
        let d = machine(&limine(&format!("{N442},{N451}")), true);
        let sys = System::at(d.path());
        assert_eq!(check(&sys)[0].status, Status::Warning);
        d.write(HOOK_PATH, "x");
        assert_eq!(check(&sys)[0].status, Status::Ok);
    }

    #[test]
    fn install_adds_names_hook_and_manifest_then_is_idempotent() {
        let d = machine(&limine(N437), true);
        let sys = System::at(d.path());
        let mut steps = Vec::new();
        let (r, changed) = install(&sys, &module_opts(), Some(&mut || Ok(())), &mut |f| {
            steps.push(f.message.clone())
        });
        assert!(changed);
        assert_eq!(r.exit_code(), 0, "{:?}", r.findings);
        assert_eq!(steps.len(), r.findings.len(), "every step is emitted");
        assert_eq!(
            sys.read("/etc/default/limine").unwrap(),
            limine(&format!("{N437},{N442},{N451}"))
        );
        let hook = sys.read(HOOK_PATH).unwrap();
        assert!(hook.contains("Exec = /usr/bin/ltmb hook keyboard"));
        let m = Manifest::load(&sys).unwrap();
        let rec = &m.components["keyboard"];
        assert_eq!(rec.added_names, [N442, N451]);
        assert_eq!(rec.files, [HOOK_PATH]);
        assert_eq!(rec.installed_at, 100);

        let o2 = ModuleOptions {
            backup_suffix: "2",
            ..module_opts()
        };
        let (r2, changed2) = install(&sys, &o2, Some(&mut || panic!("no rebuild")), &mut noop);
        assert!(!changed2, "{:?}", r2.findings);
        assert!(!r2.findings.iter().any(|f| f.message.contains("recorded")));
        assert!(steps.iter().any(|m| m.contains("recorded the install")));
        assert!(!sys.exists("/etc/default/limine.ltmb-2.bak"));
    }

    #[test]
    fn install_replaces_phase_a_hook() {
        let d = machine(&limine(&format!("{N442},{N451}")), true);
        d.write(HOOK_PATH, &hook_contents("/usr/local/bin/ltmb"));
        d.write("usr/local/bin/ltmb", "");
        let sys = System::at(d.path());
        let (r, changed) = install(
            &sys,
            &module_opts(),
            Some(&mut || panic!("no rebuild")),
            &mut noop,
        );
        assert!(changed);
        assert!(sys
            .read(HOOK_PATH)
            .unwrap()
            .contains("Exec = /usr/bin/ltmb "));
        assert!(r
            .findings
            .iter()
            .any(|f| f.message.contains("hook updated")));
        assert!(r
            .findings
            .iter()
            .any(|f| f.message.contains("older hand-installed copy")));
    }

    #[test]
    fn install_stops_when_boot_line_cannot_be_edited() {
        let d = machine("TARGET_OS_NAME=x\n", true);
        let sys = System::at(d.path());
        let (r, changed) = install(
            &sys,
            &module_opts(),
            Some(&mut || panic!("no rebuild")),
            &mut noop,
        );
        assert!(!changed);
        assert_eq!(r.exit_code(), 2);
        assert!(!sys.exists(HOOK_PATH));
        assert!(!sys.exists(MANIFEST_PATH));
    }

    #[test]
    fn install_keeps_going_for_kernel_without_headers() {
        let d = machine(&limine(N451), false);
        let sys = System::at(d.path());
        let (r, changed) = install(
            &sys,
            &module_opts(),
            Some(&mut || panic!("no rebuild")),
            &mut noop,
        );
        assert!(changed);
        assert_eq!(r.exit_code(), 2); // LTS is still unprotected
        assert!(sys.exists(HOOK_PATH));
    }

    #[test]
    fn uninstall_keeps_names_by_default() {
        let d = machine(&limine(N437), true);
        let sys = System::at(d.path());
        install(&sys, &module_opts(), Some(&mut || Ok(())), &mut noop);
        let (r, changed) = uninstall(
            &sys,
            &module_opts(),
            Some(&mut || panic!("no rebuild")),
            &mut noop,
        );
        assert!(changed);
        assert_eq!(r.exit_code(), 0);
        assert!(!sys.exists(HOOK_PATH));
        assert!(Manifest::load(&sys).unwrap().components.is_empty());
        assert_eq!(
            sys.read("/etc/default/limine").unwrap(),
            limine(&format!("{N437},{N442},{N451}"))
        );
        let (_, again) = uninstall(&sys, &module_opts(), None, &mut noop);
        assert!(!again);
    }

    #[test]
    fn uninstall_can_remove_only_added_names() {
        let d = machine(&limine(N437), true);
        let sys = System::at(d.path());
        install(&sys, &module_opts(), Some(&mut || Ok(())), &mut noop);
        // Same backup suffix as the install: the second backup must get its own name.
        let o = ModuleOptions {
            remove_names: true,
            ..module_opts()
        };
        let mut rebuilt = false;
        let mut rebuild = || {
            rebuilt = true;
            Ok(())
        };
        let (r, _) = uninstall(&sys, &o, Some(&mut rebuild), &mut noop);
        assert_eq!(r.exit_code(), 0, "{:?}", r.findings);
        assert!(rebuilt);
        assert_eq!(sys.read("/etc/default/limine").unwrap(), limine(N437));
        assert!(sys.exists("/etc/default/limine.ltmb-1.bak"));
        assert!(
            sys.exists("/etc/default/limine.ltmb-1-2.bak"),
            "{:?}",
            sys.list_dir("/etc/default")
        );
    }

    #[test]
    fn preview_matches_what_install_and_uninstall_do() {
        let d = machine(&limine(N437), true);
        let sys = System::at(d.path());
        let before = sys.read("/etc/default/limine");
        let p = preview(&sys, true, false, "/usr/bin/ltmb").unwrap();
        assert_eq!(
            sys.read("/etc/default/limine"),
            before,
            "preview writes nothing"
        );
        assert!(p[0].contains(N442) && p[0].contains(N451), "{p:?}");
        assert!(p.iter().any(|l| l.contains("backup")));
        assert!(p.iter().any(|l| l.contains("Install the pacman hook")));
        assert!(p.iter().any(|l| l.contains("Record the install")));

        install(&sys, &module_opts(), Some(&mut || Ok(())), &mut noop);
        assert!(preview(&sys, true, false, "/usr/bin/ltmb")
            .unwrap()
            .is_empty());

        let keep = preview(&sys, false, false, "/usr/bin/ltmb").unwrap();
        assert!(keep
            .iter()
            .any(|l| l.contains(&format!("Remove {HOOK_PATH}"))));
        assert!(!keep.iter().any(|l| l.contains("from the boot line")));
        let remove = preview(&sys, false, true, "/usr/bin/ltmb").unwrap();
        assert!(
            remove[0].contains("Remove") && remove[0].contains(N442),
            "{remove:?}"
        );
        assert!(
            !remove[0].contains(N437),
            "names that were there before stay"
        );

        uninstall(&sys, &module_opts(), None, &mut noop);
        assert!(preview(&sys, false, false, "/usr/bin/ltmb")
            .unwrap()
            .is_empty());
    }

    #[test]
    fn preview_refuses_when_boot_line_cannot_be_edited() {
        let d = machine("TARGET_OS_NAME=x\n", true);
        let sys = System::at(d.path());
        assert!(preview(&sys, true, false, "/usr/bin/ltmb").is_err());
    }
}
