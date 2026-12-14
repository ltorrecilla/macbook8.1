//! `ltmb`: LT Macbook 8.1 command-line tool. Also the root side of the app:
//! the window runs `pkexec /usr/bin/ltmb install keyboard --json`.
//!
//! `--root <dir>` runs against a copy of the system files instead of `/`
//! (for testing); external commands are then skipped and root is not required.

use std::process::{Command, ExitCode, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use lt_core::components::keyboard::{self, FixOptions, ModuleOptions, Regenerate};
use lt_core::components::{audio, bluetooth, camera, cpu, printers, sleep};
use lt_core::preflight;
use lt_core::status::{json_done, json_step, Finding, Report};
use lt_core::system::System;

const USAGE: &str = "\
LT Macbook 8.1: fixes for CachyOS on the MacBook8,1

Usage:
  ltmb check [--json]                       Report what is in place. Changes nothing.
  sudo ltmb install keyboard [--json]       Keep keyboard and trackpad working across
                                            kernel updates: add the missing names to the
                                            boot line and install the pacman hook.
  sudo ltmb uninstall keyboard [--remove-names] [--json]
                                            Remove the pacman hook. With --remove-names,
                                            also take the names this tool added off the
                                            boot line.
  sudo ltmb hook keyboard [--dry-run]       Add missing names now. Run by pacman after
                                            kernel updates.
  sudo ltmb install cpu [--mhz N] [--json]  Limit the CPU to N MHz at every startup
                                            (1300 cool, 1600 balanced, 2000 performance;
                                            default: the current limit, else 1600).
                                            Run again to change the limit.
  sudo ltmb uninstall cpu [--json]          Remove the limit.
  sudo ltmb cpu apply | restore             Set or undo the limit now. Run by the service.
  sudo ltmb install camera [--json]         Download, check and install the FaceTime HD
                                            firmware and driver (DKMS), build it for every
                                            kernel with headers. Needs internet. Keeps an
                                            existing install made another way.
  sudo ltmb uninstall camera [--json]       Remove only what install camera added.
  sudo ltmb install audio [--json]          Install the patched speaker driver (DKMS, built for
                                            every kernel), its options and one speaker output
                                            with the EQ built in; Master volume to 100%.
                                            Moves older speaker settings in ~/.config aside.
  sudo ltmb uninstall audio [--json]        Remove what install audio added.
  sudo ltmb install bluetooth [--json]      Build a patched ACPI table from this MacBook's own
                                            (without Apple's SSDC device, which blocks the
                                            Bluetooth driver), add it to every boot image.
                                            Keeps an existing fix. Needs acpica. Reboot after.
  sudo ltmb uninstall bluetooth [--json]    Remove what install bluetooth added.
  sudo ltmb install sleep [--json]          Use deep sleep, so a closed lid stops draining the
                                            battery: build the module that brings keyboard,
                                            trackpad and Bluetooth back on wake (DKMS, every
                                            kernel), load it, set MemorySleepMode=deep.
  sudo ltmb uninstall sleep [--json]        Remove what install sleep added (back to s2idle).
  sudo ltmb install printers [--json]       Make printing easy: install what CachyOS leaves out
                                            (KDE Printers page, USB printers, network discovery),
                                            let printer announcements through UFW, make the only
                                            printer the default. Needs internet.
  sudo ltmb uninstall printers [--json]     Undo the settings install printers changed
                                            (packages and printers stay).
  ltmb sleep-log                            List the last sleeps: length, battery used, power.
  ltmb sleep-log pre|post <kind>            Log the battery now. Run by systemd before and
                                            after every sleep (needs root).
  sudo ltmb hook audio [--dry-run]          Build the patched speaker driver for every
                                            kernel that lacks it (right compiler, kernel
                                            source checked and cached), then rebuild the
                                            boot images. Run by pacman after kernel updates.

Options:
  --mhz <N>      CPU limit in MHz, for install cpu.
  --json         Machine-readable output. install/uninstall print one JSON line per step.
  --root <dir>   Use a copy of the system files under <dir> instead of /.
  -h, --help     Show this help.
";

#[derive(Default)]
struct Args {
    command: Vec<String>,
    json: bool,
    dry_run: bool,
    remove_names: bool,
    mhz: Option<u32>,
    root: Option<String>,
}

fn parse(mut raw: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut a = Args::default();
    while let Some(arg) = raw.next() {
        match arg.as_str() {
            "--json" => a.json = true,
            "--dry-run" => a.dry_run = true,
            "--remove-names" => a.remove_names = true,
            "--root" => a.root = Some(raw.next().ok_or("--root needs a folder")?),
            "--mhz" => {
                let v = raw.next().ok_or("--mhz needs a number")?;
                a.mhz = Some(
                    v.parse()
                        .map_err(|_| format!("--mhz {v} is not a whole number"))?,
                );
            }
            "-h" | "--help" => a.command = vec!["help".into()],
            s if s.starts_with('-') => return Err(format!("unknown option {s}")),
            _ => a.command.push(arg),
        }
    }
    Ok(a)
}

/// Effective user id from /proc/self/status, to refuse writes without root.
fn is_root() -> bool {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find_map(|l| l.strip_prefix("Uid:"))
                .and_then(|v| v.split_whitespace().nth(1).map(|e| e == "0"))
        })
        .unwrap_or(false)
}

/// Run `limine-mkinitcpio`. Its own output goes to stderr so `--json` stdout stays clean.
fn rebuild_boot_entries() -> Result<(), String> {
    match Command::new("limine-mkinitcpio")
        .stdout(Stdio::from(std::io::stderr()))
        .status()
    {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("limine-mkinitcpio failed ({s})")),
        Err(e) => Err(format!("cannot run limine-mkinitcpio: {e}")),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Absolute path of this binary, for the hook's `Exec` line.
fn own_path() -> String {
    std::env::current_exe()
        .and_then(|p| p.canonicalize())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "/usr/bin/ltmb".to_string())
}

/// Run `systemctl`. Its output goes to stderr so `--json` stdout stays clean.
fn systemctl(args: &[&str]) -> Result<(), String> {
    match Command::new("systemctl")
        .args(args)
        .stdout(Stdio::from(std::io::stderr()))
        .status()
    {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("exit {s}")),
        Err(e) => Err(format!("cannot run systemctl: {e}")),
    }
}

/// Run an external program for the camera install. Its output goes to stderr
/// so `--json` stdout stays clean.
fn run_program(program: &str, args: &[&str], cwd: Option<&str>) -> Result<(), String> {
    let mut c = Command::new(program);
    c.args(args).stdout(Stdio::from(std::io::stderr()));
    if let Some(d) = cwd {
        c.current_dir(d);
    }
    match c.status() {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{program} {s}")),
        Err(e) => Err(format!("cannot run {program}: {e}")),
    }
}

/// Run a program with extra environment variables, for the audio driver build.
/// Its output goes to stderr so `--json` stdout stays clean.
fn run_with_env(program: &str, args: &[&str], env: &[(&str, &str)]) -> Result<(), String> {
    match Command::new(program)
        .args(args)
        .envs(env.iter().copied())
        .stdout(Stdio::from(std::io::stderr()))
        .status()
    {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(format!("{program} {s}")),
        Err(e) => Err(format!("cannot run {program}: {e}")),
    }
}

/// Install or uninstall the speakers, emitting each step as it happens.
fn module_audio(sys: &System, install: bool, emit: &mut dyn FnMut(&Finding)) -> (Report, bool) {
    if let Some(f) = refuse(sys, true, "Audio") {
        let mut r = Report::default();
        r.push_emit(f, emit);
        return (r, false);
    }
    let mut run = run_with_env;
    let mut rebuild = rebuild_boot_entries;
    let (exec, regenerate): (Option<&mut audio::Exec>, Regenerate) = if sys.is_real() {
        (Some(&mut run), Some(&mut rebuild))
    } else {
        (None, None)
    };
    if install {
        let home = audio::user_home(sys);
        audio::install(sys, home.as_deref(), now(), exec, regenerate, emit)
    } else {
        audio::uninstall(sys, exec, emit)
    }
}

/// Install or uninstall the Bluetooth fix, emitting each step as it happens.
fn module_bluetooth(sys: &System, install: bool, emit: &mut dyn FnMut(&Finding)) -> (Report, bool) {
    if let Some(f) = refuse(sys, true, "Bluetooth") {
        let mut r = Report::default();
        r.push_emit(f, emit);
        return (r, false);
    }
    let mut run = run_program;
    let mut rebuild = rebuild_boot_entries;
    let (runner, regenerate): (Option<&mut bluetooth::Run>, Regenerate) = if sys.is_real() {
        (Some(&mut run), Some(&mut rebuild))
    } else {
        (None, None)
    };
    if install {
        bluetooth::install(sys, now(), runner, regenerate, emit)
    } else {
        bluetooth::uninstall(sys, regenerate, emit)
    }
}

/// Install or uninstall deep sleep, emitting each step as it happens.
fn module_sleep(sys: &System, install: bool, emit: &mut dyn FnMut(&Finding)) -> (Report, bool) {
    if let Some(f) = refuse(sys, true, "Sleep") {
        let mut r = Report::default();
        r.push_emit(f, emit);
        return (r, false);
    }
    let mut run = run_with_env;
    let exec: Option<&mut audio::Exec> = if sys.is_real() { Some(&mut run) } else { None };
    if install {
        sleep::install(sys, now(), exec, emit)
    } else {
        sleep::uninstall(sys, exec, emit)
    }
}

/// Install or uninstall the printing setup, emitting each step as it happens.
fn module_printers(sys: &System, install: bool, emit: &mut dyn FnMut(&Finding)) -> (Report, bool) {
    if let Some(f) = refuse(sys, true, "Printers") {
        let mut r = Report::default();
        r.push_emit(f, emit);
        return (r, false);
    }
    let mut run = run_with_env;
    let exec: Option<&mut audio::Exec> = if sys.is_real() { Some(&mut run) } else { None };
    if install {
        printers::install(sys, now(), exec, emit)
    } else {
        printers::uninstall(sys, exec, emit)
    }
}

/// Rebuild the patched speaker driver where it is missing. Steps are printed
/// as they happen, because a build takes minutes.
fn hook_audio(sys: &System, dry_run: bool) -> (Report, bool) {
    let mut print = |f: &Finding| println!("{:<8} {}: {}", f.status.word(), f.item, f.message);
    if !preflight::is_supported_model(sys) {
        let mut r = Report::default();
        r.push(Finding::ok("Audio", "not a MacBook8,1, nothing to do."));
        return (r, false);
    }
    if let Some(f) = refuse(sys, !dry_run, "Audio") {
        let mut r = Report::default();
        r.push(f);
        return (r, false);
    }
    let mut run = run_with_env;
    let mut rebuild = rebuild_boot_entries;
    let (exec, regenerate): (Option<&mut audio::Exec>, Regenerate) = if sys.is_real() {
        (Some(&mut run), Some(&mut rebuild))
    } else {
        (None, None)
    };
    let (report, changed) = audio::hook(sys, dry_run, exec, regenerate, &mut print);
    // Steps were printed already; keep only the summary line.
    let summary = report.to_text(changed);
    print!(
        "{}",
        &summary[summary.rfind("\n\n").map(|i| i + 1).unwrap_or(0)..]
    );
    let code = report.exit_code() as u8;
    std::process::exit(code.into());
}

/// Install or uninstall the camera driver and firmware.
fn module_camera(sys: &System, install: bool, emit: &mut dyn FnMut(&Finding)) -> (Report, bool) {
    if let Some(f) = refuse(sys, true, "Camera") {
        let mut r = Report::default();
        r.push_emit(f, emit);
        return (r, false);
    }
    let mut run = run_program;
    let runner: camera::Runner = if sys.is_real() { Some(&mut run) } else { None };
    if install {
        camera::install(sys, now(), runner, emit)
    } else {
        camera::uninstall(sys, runner, emit)
    }
}

/// Install or uninstall the CPU limit, emitting each step as it happens.
fn module_cpu(
    sys: &System,
    install: bool,
    mhz: Option<u32>,
    emit: &mut dyn FnMut(&Finding),
) -> (Report, bool) {
    if let Some(f) = refuse(sys, true, "CPU limit") {
        let mut r = Report::default();
        r.push_emit(f, emit);
        return (r, false);
    }
    let mut run = systemctl;
    let sc: cpu::Systemctl = if sys.is_real() { Some(&mut run) } else { None };
    if install {
        cpu::install(sys, mhz, &own_path(), now(), sc, emit)
    } else {
        cpu::uninstall(sys, sc, emit)
    }
}

/// Refuse a change when it cannot be done safely; `None` means go ahead.
fn refuse(sys: &System, needs_root: bool, item: &str) -> Option<Finding> {
    if !preflight::is_supported_model(sys) {
        return Some(Finding::error(
            item,
            "not a MacBook8,1. Nothing was changed.",
        ));
    }
    if needs_root && sys.is_real() && !is_root() {
        return Some(Finding::error(
            item,
            "this change needs root. Run with sudo.",
        ));
    }
    None
}

fn hook_keyboard(sys: &System, dry_run: bool) -> (Report, bool) {
    if !preflight::is_supported_model(sys) {
        // Installed by mistake on another machine: never block a kernel update.
        let mut r = Report::default();
        r.push(Finding::ok("Keyboard", "not a MacBook8,1, nothing to do."));
        return (r, false);
    }
    if let Some(f) = refuse(sys, !dry_run, "Keyboard") {
        let mut r = Report::default();
        r.push(f);
        return (r, false);
    }
    let suffix = now().to_string();
    let opts = FixOptions {
        dry_run,
        backup_suffix: &suffix,
    };
    let mut rebuild = rebuild_boot_entries;
    let regenerate: Regenerate = if sys.is_real() {
        Some(&mut rebuild)
    } else {
        None
    };
    keyboard::apply_fix(sys, &opts, regenerate)
}

/// Install or uninstall the keyboard module, emitting each step as it happens.
fn module_keyboard(
    sys: &System,
    install: bool,
    remove_names: bool,
    emit: &mut dyn FnMut(&Finding),
) -> (Report, bool) {
    if let Some(f) = refuse(sys, true, "Keyboard") {
        let mut r = Report::default();
        r.push_emit(f, emit);
        return (r, false);
    }
    let suffix = now().to_string();
    let path = own_path();
    let opts = ModuleOptions {
        backup_suffix: &suffix,
        ltmb_path: &path,
        remove_names,
        now: now(),
    };
    let mut rebuild = rebuild_boot_entries;
    let regenerate: Regenerate = if sys.is_real() {
        Some(&mut rebuild)
    } else {
        None
    };
    if install {
        keyboard::install(sys, &opts, regenerate, emit)
    } else {
        keyboard::uninstall(sys, &opts, regenerate, emit)
    }
}

fn main() -> ExitCode {
    let args = match parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("Error: {e}.\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let sys = args
        .root
        .as_deref()
        .map(System::at)
        .unwrap_or_else(System::real);
    let command: Vec<&str> = args.command.iter().map(String::as_str).collect();
    let json = args.json;

    let (report, changed) = match command.as_slice() {
        ["check"] => (lt_core::check_all(&sys), false),
        ["hook", "keyboard"] => hook_keyboard(&sys, args.dry_run),
        ["hook", "audio"] => hook_audio(&sys, args.dry_run),
        ["sleep-log"] => {
            print!("{}", sleep::history_text(&sys, now()));
            return ExitCode::SUCCESS;
        }
        ["sleep-log", phase, kind] => {
            // Run by the systemd-sleep hook as root, before and after every sleep.
            return match sleep::log_event(&sys, phase, kind, now()) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("Error: {e}.");
                    ExitCode::from(1)
                }
            };
        }
        ["cpu", verb @ ("apply" | "restore")] => match refuse(&sys, true, "CPU limit") {
            Some(f) => {
                let mut r = Report::default();
                r.push(f);
                (r, false)
            }
            None => {
                // Run by the service: print the steps, but fail only on errors,
                // so a warning does not mark the service as failed.
                let report = if *verb == "apply" {
                    cpu::apply(&sys)
                } else {
                    cpu::restore(&sys)
                };
                print!("{}", report.to_text(true));
                let errors = report.count(lt_core::status::Status::Error);
                return if errors > 0 {
                    ExitCode::from(1)
                } else {
                    ExitCode::SUCCESS
                };
            }
        },
        [verb @ ("install" | "uninstall"), module @ ("keyboard" | "cpu" | "camera" | "audio" | "bluetooth" | "sleep" | "printers")] =>
        {
            // Steps are printed as they happen: JSON lines for the app, text for people.
            let mut emit = |f: &Finding| {
                if json {
                    println!("{}", json_step(f));
                } else {
                    println!("{:<8} {}: {}", f.status.word(), f.item, f.message);
                }
            };
            let install = *verb == "install";
            let (report, changed) = if *module == "cpu" {
                module_cpu(&sys, install, args.mhz, &mut emit)
            } else if *module == "camera" {
                module_camera(&sys, install, &mut emit)
            } else if *module == "audio" {
                module_audio(&sys, install, &mut emit)
            } else if *module == "bluetooth" {
                module_bluetooth(&sys, install, &mut emit)
            } else if *module == "sleep" {
                module_sleep(&sys, install, &mut emit)
            } else if *module == "printers" {
                module_printers(&sys, install, &mut emit)
            } else {
                module_keyboard(&sys, install, args.remove_names, &mut emit)
            };
            if json {
                println!("{}", json_done(&report, changed));
            } else {
                let summary = report.to_text(changed);
                print!(
                    "{}",
                    &summary[summary.rfind("\n\n").map(|i| i + 1).unwrap_or(0)..]
                );
            }
            return ExitCode::from(report.exit_code() as u8);
        }
        ["help"] | [] => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        other => {
            eprintln!("Error: unknown command \"{}\".\n\n{USAGE}", other.join(" "));
            return ExitCode::from(2);
        }
    };

    if json {
        println!("{}", report.to_json());
    } else {
        print!("{}", report.to_text(changed));
    }
    ExitCode::from(report.exit_code() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<Args, String> {
        parse(args.iter().map(|s| s.to_string()))
    }

    #[test]
    fn parses_commands_and_options() {
        let a = p(&["hook", "keyboard", "--dry-run", "--root", "/tmp/x"]).unwrap();
        assert_eq!(a.command, ["hook", "keyboard"]);
        assert!(a.dry_run && !a.json);
        assert_eq!(a.root.as_deref(), Some("/tmp/x"));
        let b = p(&["uninstall", "keyboard", "--remove-names", "--json"]).unwrap();
        assert!(b.remove_names && b.json);
        let c = p(&["install", "cpu", "--mhz", "1300"]).unwrap();
        assert_eq!(c.mhz, Some(1300));
        assert!(p(&["install", "cpu", "--mhz", "fast"]).is_err());
        assert!(p(&["--root"]).is_err());
        assert!(p(&["--bogus"]).is_err());
    }
}
