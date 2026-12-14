//! LT Macbook 8.1 window.
//!
//! Runs as the desktop user. Read-only checks call `lt-core` in-process.
//! Changes run `pkexec /usr/bin/ltmb ... --json`; this process never runs as root.

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Command, Stdio};

use lt_core::overview::Overview;
use lt_core::status::Report;
use lt_core::system::System;
use serde::{Deserialize, Serialize};
use tauri::Emitter;

const HELP_URL: &str = "https://github.com/ltorrecilla/macbook8.1";
/// The only program the window runs as root; the polkit policy names this path.
const LTMB: &str = "/usr/bin/ltmb";

/// Personal settings, `~/.config/lt-macbook81/settings.json`.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Settings {
    /// "light" or "dark" when the user picked a theme; `None` follows the desktop.
    theme: Option<String>,
}

fn settings_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("lt-macbook81/settings.json"))
}

fn load_settings() -> Settings {
    settings_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// The system to inspect. `LT_MACBOOK81_ROOT` points the window at a copy of
/// the system files, for working on the layout away from the MacBook.
fn system() -> System {
    std::env::var_os("LT_MACBOOK81_ROOT")
        .map(System::at)
        .unwrap_or_else(System::real)
}

/// Read-only report of every component, the same as `ltmb check`.
#[tauri::command]
fn check() -> Report {
    lt_core::check_all(&system())
}

/// Read-only overview for the components table and details panel.
#[tauri::command]
fn overview() -> Overview {
    lt_core::overview::overview(&system())
}

/// Install or uninstall, one component.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Install,
    Uninstall,
}

impl Action {
    fn verb(self) -> &'static str {
        match self {
            Action::Install => "install",
            Action::Uninstall => "uninstall",
        }
    }
}

/// Only components `ltmb` knows; the page cannot pass anything else on.
fn known_component(id: &str) -> Result<&'static str, String> {
    match id {
        "keyboard" => Ok("keyboard"),
        "cpu" => Ok("cpu"),
        "camera" => Ok("camera"),
        "audio" => Ok("audio"),
        "bluetooth" => Ok("bluetooth"),
        "sleep" => Ok("sleep"),
        "printers" => Ok("printers"),
        other => Err(format!("unknown component {other}")),
    }
}

/// What the change would do, for the check-before-acting dialog. Writes nothing.
#[tauri::command]
fn preview(
    component: String,
    action: Action,
    remove_names: bool,
    mhz: Option<u32>,
) -> Result<Vec<String>, String> {
    let install = action == Action::Install;
    match known_component(&component)? {
        "cpu" => lt_core::components::cpu::preview(&system(), install, mhz, LTMB),
        "camera" => lt_core::components::camera::preview(&system(), install),
        "bluetooth" => lt_core::components::bluetooth::preview(&system(), install),
        "sleep" => lt_core::components::sleep::preview(&system(), install),
        "printers" => lt_core::components::printers::preview(&system(), install),
        "audio" => {
            let sys = system();
            let home = lt_core::components::audio::user_home(&sys);
            lt_core::components::audio::preview(&sys, home.as_deref(), install)
        }
        _ => lt_core::components::keyboard::preview(&system(), install, remove_names, LTMB),
    }
}

/// How a run ended. Steps arrive earlier as `ltmb-step` events.
#[derive(Debug, Serialize)]
struct RunResult {
    /// The user closed the password prompt; nothing was changed.
    cancelled: bool,
    exit_code: Option<i32>,
    /// ltmb's last line: `{"type":"done","changed":..,"ok":..,"warnings":..,"errors":..}`.
    done: Option<serde_json::Value>,
    /// Anything ltmb or pkexec wrote to stderr (limine-mkinitcpio output, errors).
    stderr: String,
}

/// The command line for a run. With `LT_MACBOOK81_ROOT` set (layout work away
/// from the MacBook) it runs `ltmb` from next to this program on that fake root,
/// without pkexec; otherwise always `pkexec /usr/bin/ltmb`.
fn run_command(component: &str, action: Action, remove_names: bool, mhz: Option<u32>) -> Command {
    let mut args = vec![action.verb().to_string(), component.to_string()];
    if remove_names && action == Action::Uninstall && component == "keyboard" {
        args.push("--remove-names".into());
    }
    if let (Some(m), Action::Install, "cpu") = (mhz, action, component) {
        args.push("--mhz".into());
        args.push(m.to_string());
    }
    args.push("--json".into());
    match std::env::var_os("LT_MACBOOK81_ROOT") {
        Some(root) => {
            let ltmb = std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("ltmb")))
                .unwrap_or_else(|| PathBuf::from("ltmb"));
            let mut c = Command::new(ltmb);
            c.arg("--root").arg(root).args(args);
            c
        }
        None => {
            let mut c = Command::new("pkexec");
            c.arg(LTMB).args(args);
            c
        }
    }
}

/// Run ltmb, sending each JSON step to the page as it happens.
#[tauri::command]
async fn run(
    window: tauri::Window,
    component: String,
    action: Action,
    remove_names: bool,
    mhz: Option<u32>,
) -> Result<RunResult, String> {
    let component = known_component(&component)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut child = run_command(component, action, remove_names, mhz)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot start pkexec: {e}. Is polkit installed?"))?;

        // Read stderr on its own thread so a chatty limine-mkinitcpio cannot block ltmb.
        let mut err_pipe = child.stderr.take().expect("stderr is piped");
        let err_reader = std::thread::spawn(move || {
            let mut s = String::new();
            // Only used to explain a failure; whatever was read is enough.
            let _ = err_pipe.read_to_string(&mut s);
            s
        });

        let mut done = None;
        let out = BufReader::new(child.stdout.take().expect("stdout is piped"));
        for line in out.lines().map_while(Result::ok) {
            let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
                continue;
            };
            match value.get("type").and_then(|t| t.as_str()) {
                Some("step") => {
                    // A lost progress line is cosmetic: the final report still arrives.
                    let _ = window.emit("ltmb-step", &value);
                }
                Some("done") => done = Some(value),
                _ => {}
            }
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        let stderr = err_reader.join().unwrap_or_default();
        let code = status.code();
        // pkexec: 126 = password prompt dismissed, 127 = not authorised.
        Ok(RunResult {
            cancelled: done.is_none() && code == Some(126),
            exit_code: code,
            done,
            stderr,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn get_theme_choice() -> Option<String> {
    load_settings().theme
}

/// Save the user's theme choice; `None` clears it (follow the desktop again).
#[tauri::command]
fn set_theme_choice(theme: Option<String>) -> Result<(), String> {
    let theme = theme.filter(|t| t == "light" || t == "dark");
    let path = settings_path().ok_or("no home folder")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let text = serde_json::to_string_pretty(&Settings { theme }).map_err(|e| e.to_string())?;
    std::fs::write(&path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Open the project page in the default browser (design guide section 9).
#[tauri::command]
fn open_help() -> Result<(), String> {
    Command::new("xdg-open")
        .arg(HELP_URL)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open the browser: {e}"))
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            check,
            overview,
            preview,
            run,
            get_theme_choice,
            set_theme_choice,
            open_help
        ])
        .run(tauri::generate_context!())
        .expect("the window could not start");
}
