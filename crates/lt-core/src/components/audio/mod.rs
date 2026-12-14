//! Speakers (Cirrus Logic CS4208 codec, HDA vendor id `0x10134208`).
//!
//! The speakers need three patched kernel modules (`snd-hda-codec-cs420x`,
//! `snd-hda-codec-generic`, `snd-hda-intel`) from the DKMS package
//! `macbook12-audio/0.1`. With the stock modules the speaker amplifier is never
//! switched on and the MacBook is silent.
//!
//! The DKMS build fails on its own after a kernel update for two reasons: the
//! 7.x CachyOS kernels are built with Clang and need `LLVM=1 CC=clang
//! LD=ld.lld`, and the build script downloads the matching kernel source from
//! kernel.org every time. `ltmb hook audio` (run by pacman after kernel
//! updates) fixes both: it picks the compiler from the kernel's own config,
//! downloads the kernel source once, checks it against kernel.org's sha256
//! list and keeps it in [`CACHE_DIR`], then lets DKMS build with a `wget`
//! stand-in that serves the cached file, so later rebuilds work offline.

use std::io::Read;

use sha2::{Digest, Sha256};

use crate::components::camera::Row;
use crate::components::keyboard::{headers_package, Regenerate};
use crate::kernels;
use crate::manifest::{ComponentRecord, Manifest, MANIFEST_PATH};
use crate::status::{Finding, Report, Status};
use crate::system::System;

mod rebuild;
mod setup;
#[cfg(test)]
mod tests;

pub use rebuild::*;
pub use setup::*;

const ITEM: &str = "Audio";
pub const PACKAGE: &str = "macbook12-audio";
pub const VERSION: &str = "0.1";
const MODULES: [&str; 3] = [
    "snd-hda-codec-cs420x",
    "snd-hda-codec-generic",
    "snd-hda-intel",
];
const CODEC_ID: &str = "0x10134208";
/// Verified kernel source tarballs, one per kernel version in use.
pub const CACHE_DIR: &str = "/var/cache/lt-macbook81/kernel-src";
/// Holds the `wget` stand-in during a build.
const SHIM_DIR: &str = "/run/lt-macbook81/audio-build";
const KERNEL_ORG: &str = "https://cdn.kernel.org/pub/linux/kernel";
/// Node names of the two speaker sinks.
const RAW_SINK: &str = "MacBook_Speaker_Raw";
const EQ_SINK: &str = "MacBook_Speaker";

/// True when the CS4208 codec is present.
pub fn present(sys: &System) -> bool {
    sys.list_dir("/sys/class/sound")
        .iter()
        .filter(|d| d.starts_with("hwC"))
        .any(|d| {
            sys.read(&format!("/sys/class/sound/{d}/vendor_id"))
                .is_some_and(|v| v.trim() == CODEC_ID)
        })
}

/// True when DKMS knows the patched driver (`dkms add` was run).
pub fn registered(sys: &System) -> bool {
    sys.exists_or_link(&format!("/var/lib/dkms/{PACKAGE}/{VERSION}/source"))
}

/// DKMS puts modules in `updates/dkms` (Arch) or the folder named in dkms.conf.
pub(crate) fn module_built(sys: &System, version: &str, module: &str) -> bool {
    ["updates/dkms", "kernel/extra", "extra"].iter().any(|sub| {
        sys.list_dir(&format!("/usr/lib/modules/{version}/{sub}"))
            .iter()
            .any(|f| f == &format!("{module}.ko") || f.starts_with(&format!("{module}.ko.")))
    })
}

fn modules_built(sys: &System, version: &str) -> usize {
    MODULES
        .iter()
        .filter(|m| module_built(sys, version, m))
        .count()
}

pub(crate) fn has_headers(sys: &System, version: &str) -> bool {
    sys.exists(&format!("/usr/lib/modules/{version}/build/Makefile"))
}

/// Lines of every `/etc/modprobe.d/*.conf`, comments dropped, spaces collapsed.
fn modprobe_lines(sys: &System) -> Vec<String> {
    sys.list_dir("/etc/modprobe.d")
        .iter()
        .filter(|f| f.ends_with(".conf"))
        .filter_map(|f| sys.read(&format!("/etc/modprobe.d/{f}")))
        .flat_map(|text| {
            text.lines()
                .map(|l| l.split('#').next().unwrap_or("").replace('-', "_"))
                .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Missing driver options, as the lines to add.
fn missing_options(sys: &System) -> Vec<&'static str> {
    let lines = modprobe_lines(sys);
    let softdep = lines.iter().any(|l| {
        l.starts_with("softdep snd_hda_intel ")
            && l.contains("pre:")
            && l.contains("snd_hda_codec_cs420x")
    });
    let option = |o: &str| {
        lines
            .iter()
            .any(|l| l.starts_with("options snd_hda_intel ") && l.split(' ').any(|w| w == o))
    };
    let mut out = Vec::new();
    if !softdep {
        out.push("softdep snd_hda_intel pre: snd_hda_codec_cs420x");
    }
    if !option("single_cmd=1") {
        out.push("options snd_hda_intel single_cmd=1");
    }
    if !option("power_save=0") {
        out.push("options snd_hda_intel power_save=0");
    }
    out
}

/// True when all three modules are loaded and out of tree (taint flag `O`).
fn patched_loaded(sys: &System) -> bool {
    MODULES.iter().all(|m| {
        sys.read(&format!("/sys/module/{}/taint", m.replace('-', "_")))
            .is_some_and(|t| t.contains('O'))
    })
}

/// True when a sound card offers the `CS4208 Speaker` playback device.
fn speaker_pcm(sys: &System) -> bool {
    sys.list_dir("/proc/asound")
        .iter()
        .filter(|c| c.starts_with("card"))
        .any(|c| {
            sys.list_dir(&format!("/proc/asound/{c}"))
                .iter()
                .filter(|p| p.starts_with("pcm") && p.ends_with('p'))
                .any(|p| {
                    sys.read(&format!("/proc/asound/{c}/{p}/info"))
                        .is_some_and(|i| i.lines().any(|l| l.trim() == "id: CS4208 Speaker"))
                })
        })
}

/// The first `.conf` file in `dirs` that names a node `name`.
fn find_node(sys: &System, dirs: &[String], name: &str) -> Option<String> {
    let quoted = format!("\"{name}\"");
    dirs.iter().find_map(|dir| {
        sys.list_dir(dir)
            .iter()
            .filter(|f| f.ends_with(".conf"))
            .map(|f| format!("{dir}/{f}"))
            .find(|path| {
                sys.read(path).is_some_and(|t| {
                    t.lines().any(|l| {
                        let l = l.split('#').next().unwrap_or("");
                        l.contains("node.name") && l.contains(&quoted)
                    })
                })
            })
    })
}

fn config_dirs(home: Option<&str>, app: &str) -> Vec<String> {
    let mut dirs = vec![
        format!("/etc/{app}/{app}.conf.d"),
        format!("/usr/share/{app}/{app}.conf.d"),
    ];
    if let Some(h) = home {
        dirs.push(format!("{h}/.config/{app}/{app}.conf.d"));
    }
    dirs
}

/// The desktop user's home folder, also under sudo or pkexec.
pub fn user_home(sys: &System) -> Option<String> {
    let from_uid = |uid: &str| {
        sys.read("/etc/passwd")?.lines().find_map(|l| {
            let f: Vec<&str> = l.split(':').collect();
            (f.len() > 5 && f[2] == uid).then(|| f[5].to_string())
        })
    };
    if let Ok(uid) = std::env::var("PKEXEC_UID") {
        return from_uid(&uid);
    }
    if let Ok(uid) = std::env::var("SUDO_UID") {
        return from_uid(&uid);
    }
    std::env::var("HOME").ok().filter(|h| h != "/root")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// Driver registered with DKMS or built for some kernel.
    pub installed: bool,
    /// Now: which driver is loaded and whether the speaker output exists.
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

/// Read-only check; `None` when there is no CS4208 codec. `home` is the
/// desktop user's home folder, for the PipeWire and WirePlumber settings.
pub fn state(sys: &System, home: Option<&str>) -> Option<State> {
    if !present(sys) {
        return None;
    }
    let all = kernels::installed(sys);
    let running_version = kernels::running(sys);
    let installed = registered(sys) || all.iter().any(|k| modules_built(sys, &k.version) > 0);
    if !installed {
        return Some(State {
            installed,
            running: Finding::error(
                ITEM,
                "patched speaker driver not installed, so the speakers stay silent. A later version of this app installs it.",
            ),
            notes: Vec::new(),
            kernels: Vec::new(),
        });
    }

    let kernel_rows: Vec<Row> = all
        .iter()
        .map(|k| {
            let running = running_version.as_deref() == Some(k.version.as_str());
            let label = if running { format!("{} (running)", k.version) } else { k.version.clone() };
            let built = modules_built(sys, &k.version);
            let (status, reason) = if built == MODULES.len() {
                (Status::Ok, "patched driver built (3 modules).".to_string())
            } else if !has_headers(sys, &k.version) {
                (
                    Status::Error,
                    format!(
                        "patched driver not built, headers missing. Install {}, then run `sudo ltmb hook audio`.",
                        headers_package(k)
                    ),
                )
            } else if built > 0 {
                (
                    Status::Error,
                    format!("only {built} of 3 patched modules built. Run `sudo ltmb hook audio`."),
                )
            } else {
                (
                    Status::Error,
                    "patched driver not built, the speakers will be silent on this kernel. Run `sudo ltmb hook audio`."
                        .to_string(),
                )
            };
            Row { label, status, reason }
        })
        .collect();

    let mut notes = Vec::new();
    if !sys.has_tool("dkms") {
        notes.push(Finding::error(
            ITEM,
            "dkms is not installed, so the driver cannot be rebuilt. Install dkms.",
        ));
    }
    let missing = missing_options(sys);
    if missing.is_empty() {
        notes.push(Finding::ok(
            ITEM,
            "driver options in /etc/modprobe.d are in place.",
        ));
    } else {
        notes.push(Finding::error(
            ITEM,
            format!(
                "driver options missing in /etc/modprobe.d, without them the speakers can stay silent. Add: {}.",
                missing.join("; ")
            ),
        ));
    }
    let pw = config_dirs(home, "pipewire");
    let wp = config_dirs(home, "wireplumber");
    let both: Vec<String> = wp.iter().chain(&pw).cloned().collect();
    match find_node(sys, &both, RAW_SINK) {
        Some(p) => notes.push(Finding::ok(ITEM, format!("speaker output {RAW_SINK} set up in {p}."))),
        None => notes.push(Finding::warning(
            ITEM,
            format!("no {RAW_SINK} speaker output found in the PipeWire or WirePlumber settings. Sound uses the generic output, which may stay silent."),
        )),
    }
    // The EQ runs inside the raw output (filter graph, one output) or, in older
    // setups, as a separate "MacBook_Speaker" output that feeds the raw one.
    let inline_eq = wp.iter().find_map(|dir| {
        sys.list_dir(dir)
            .iter()
            .filter(|f| f.ends_with(".conf"))
            .map(|f| format!("{dir}/{f}"))
            .find(|path| {
                sys.read(path)
                    .is_some_and(|t| t.contains("node.filter-graph.rules") && t.contains(RAW_SINK))
            })
    });
    let separate_eq = find_node(sys, &pw, EQ_SINK);
    let user_copies =
        sys.exists(SPEAKER_PATH) && home.is_some_and(|h| !user_speaker_files(sys, h).is_empty());
    match (&inline_eq, &separate_eq) {
        (Some(p), None) => notes.push(Finding::ok(ITEM, format!("speaker EQ built into the speaker output ({p})."))),
        (None, Some(p)) => notes.push(Finding::ok(ITEM, format!("speaker EQ set up as a separate output in {p}."))),
        (Some(_), Some(p)) => notes.push(Finding::warning(
            ITEM,
            format!("the EQ is set up twice: inside the speaker output and as a separate output ({p}). Move {p} away, then restart the sound."),
        )),
        (None, None) => notes.push(Finding::warning(
            ITEM,
            "no speaker EQ found in the PipeWire or WirePlumber settings. Sound plays without it, but thinner. Run `sudo ltmb install audio`.",
        )),
    }
    if user_copies {
        notes.push(Finding::warning(
            ITEM,
            format!("speaker settings exist both in {SPEAKER_PATH} and in your own ~/.config folders, so the EQ may run twice. Run `sudo ltmb install audio` to move your copies aside."),
        ));
    }
    let wanted = if separate_eq.is_some() && inline_eq.is_none() {
        EQ_SINK
    } else {
        RAW_SINK
    };
    let saved = home.and_then(|h| sys.read(&format!("{h}/.local/state/wireplumber/default-nodes")));
    let chosen = saved.as_deref().and_then(|t| {
        t.lines()
            .find_map(|l| l.strip_prefix("default.configured.audio.sink="))
            .map(|v| v.trim().to_string())
    });
    match chosen {
        Some(v) if v == wanted || v.ends_with(&format!(".{wanted}")) => {
            notes.push(Finding::ok(ITEM, "the speakers are the default output."))
        }
        Some(v) => notes.push(Finding::warning(
            ITEM,
            format!("default output is {v}, not the speakers. Pick \"MacBook Speaker\" in the volume menu."),
        )),
        None => {}
    }

    let running_built = running_version
        .as_deref()
        .is_some_and(|v| modules_built(sys, v) == MODULES.len());
    let running = match (patched_loaded(sys), speaker_pcm(sys)) {
        (true, true) => Finding::ok(
            ITEM,
            "patched driver loaded, speaker output (CS4208 Speaker) available.",
        ),
        (true, false) => Finding::warning(
            ITEM,
            "patched driver loaded but no CS4208 Speaker output. Reboot; if it stays, check `journalctl -k -g snd_hda`.",
        ),
        (false, _) if running_built => Finding::warning(
            ITEM,
            "stock driver loaded although the patched one is built. Reboot to use it.",
        ),
        (false, _) => Finding::error(
            ITEM,
            "stock driver loaded, the speakers are silent. Run `sudo ltmb hook audio`, then reboot.",
        ),
    };

    Some(State {
        installed,
        running,
        notes,
        kernels: kernel_rows,
    })
}

pub fn check(sys: &System) -> Vec<Finding> {
    state(sys, user_home(sys).as_deref())
        .map(|s| s.findings())
        .unwrap_or_default()
}
