//! Install and uninstall: driver source and DKMS, driver options, the
//! system-wide speaker output with its EQ, takeover of per-user files.

use super::*;

pub(super) const ID: &str = "audio";
/// Where the package puts the driver source (assets/audio/driver).
pub const SHARE_DIR: &str = "/usr/share/lt-macbook81/audio-driver";
pub(super) const SRC_DIR: &str = "/usr/src/macbook12-audio-0.1";
pub(super) const MODPROBE_PATH: &str = "/etc/modprobe.d/lt-macbook81-audio.conf";
pub(super) const MODPROBE_CONF: &str = "\
# LT Macbook 8.1: speaker driver options (ltmb install audio).
# Load the patched cs420x codec driver before the controller probes the codec,
# use the immediate command interface from the first command, and never
# power the codec down (the speaker amplifier would stay off).
softdep snd_hda_intel pre: snd_hda_codec_cs420x
options snd_hda_intel single_cmd=1 power_save=0
";
pub const SPEAKER_PATH: &str = "/etc/wireplumber/wireplumber.conf.d/51-lt-macbook81-speaker.conf";
pub(super) const SPEAKER_CONF: &str =
    include_str!("../../../../../assets/audio/51-lt-macbook81-speaker.conf");
/// Programs the install needs, with the Arch package that has them.
pub(super) const TOOLS: [(&str, &str); 6] = [
    ("dkms", "dkms"),
    ("make", "make"),
    ("python3", "python"),
    ("curl", "curl"),
    ("amixer", "alsa-utils"),
    ("alsactl", "alsa-utils"),
];

/// Speaker settings in the user's own folders that the system-wide file
/// replaces: older raw output or EQ setups. Left in place, the EQ would run twice.
pub fn user_speaker_files(sys: &System, home: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (app, needle) in [
        ("wireplumber", "MacBook_Speaker_Raw"),
        ("pipewire", "\"MacBook_Speaker\""),
    ] {
        let dir = format!("{home}/.config/{app}/{app}.conf.d");
        for f in sys.list_dir(&dir) {
            if !f.ends_with(".conf") {
                continue;
            }
            let path = format!("{dir}/{f}");
            if sys.read(&path).is_some_and(|t| {
                t.lines()
                    .map(|l| l.split('#').next().unwrap_or(""))
                    .any(|l| l.contains(needle))
            }) {
                out.push(path);
            }
        }
    }
    out
}

pub(super) struct InstallPlan {
    driver_source: bool,
    build: Vec<kernels::Kernel>,
    options: bool,
    speaker: bool,
    takeover: Vec<String>,
    blockers: Vec<String>,
}

pub(super) fn install_plan(sys: &System, home: Option<&str>) -> Result<InstallPlan, String> {
    if !present(sys) {
        return Err("no Cirrus Logic CS4208 sound chip in this MacBook".to_string());
    }
    let driver_source = !registered(sys);
    let build: Vec<kernels::Kernel> = kernels::installed(sys)
        .into_iter()
        .filter(|k| modules_built(sys, &k.version) < MODULES.len())
        .collect();
    let mut blockers = Vec::new();
    let missing: Vec<&str> = TOOLS
        .iter()
        .filter(|(t, _)| !sys.has_tool(t))
        .map(|(_, p)| *p)
        .collect();
    if !missing.is_empty() {
        let mut pkgs = missing.clone();
        pkgs.dedup();
        blockers.push(format!(
            "missing programs. Install them first: `sudo pacman -S --needed {}`",
            pkgs.join(" ")
        ));
    }
    if driver_source {
        if !sys.is_file(&format!("{SHARE_DIR}/dkms.conf")) {
            blockers.push(format!(
                "the driver source is missing from {SHARE_DIR}. Reinstall the lt-macbook81 package"
            ));
        }
        if sys.exists_or_link(SRC_DIR) {
            blockers.push(format!(
                "{SRC_DIR} exists but DKMS does not know it. Move it away first; it is not overwritten"
            ));
        }
    }
    for k in &build {
        if !has_headers(sys, &k.version) {
            blockers.push(format!(
                "no headers for {}. Install {} first",
                k.version,
                headers_package(k)
            ));
        }
    }
    Ok(InstallPlan {
        driver_source,
        build,
        options: !missing_options(sys).is_empty(),
        speaker: sys.read(SPEAKER_PATH).as_deref() != Some(SPEAKER_CONF),
        takeover: home.map(|h| user_speaker_files(sys, h)).unwrap_or_default(),
        blockers,
    })
}

/// What install or uninstall would change, for the check-before-acting dialog.
pub fn preview(sys: &System, home: Option<&str>, install: bool) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if install {
        let p = install_plan(sys, home)?;
        if !p.blockers.is_empty() {
            return Err(format!("{}.", p.blockers.join(". ")));
        }
        if p.driver_source {
            out.push(format!(
                "Copy the patched speaker driver to {SRC_DIR} and register it with DKMS."
            ));
        }
        for k in &p.build {
            out.push(format!(
                "Download and check the kernel source for {} from kernel.org (about 150 MB, cached), then build the driver (a few minutes).",
                k.version
            ));
        }
        if !p.build.is_empty() {
            out.push("Rebuild the boot images.".to_string());
        }
        if p.options {
            out.push(format!("Write the driver options to {MODPROBE_PATH}."));
        }
        if p.speaker {
            out.push(format!(
                "Write {SPEAKER_PATH}: one output, \"MacBook Speaker\", with the EQ built in."
            ));
        }
        for f in &p.takeover {
            out.push(format!(
                "Move {f} to a backup folder, because the new setup replaces it."
            ));
        }
        out.push(
            "Set the sound card's Master volume to 100% (the output volume stays yours)."
                .to_string(),
        );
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
            "Remove the patched driver from DKMS and delete {SRC_DIR}. The speakers are silent after the next reboot."
        ));
    }
    for f in &r.files {
        out.push(format!("Delete {f}."));
    }
    if !r.backups.is_empty() {
        out.push("Your earlier speaker settings stay in their backup folder.".to_string());
    }
    Ok(out)
}

pub(super) fn run_or_warn(
    run: &mut Exec,
    prog: &str,
    args: &[&str],
    report: &mut Report,
    emit: &mut dyn FnMut(&Finding),
    ok: &str,
) {
    let f = match run(prog, args, &[]) {
        Ok(()) => Finding::ok(ITEM, ok),
        Err(e) => Finding::warning(ITEM, format!("`{prog} {}` failed ({e}).", args.join(" "))),
    };
    report.push_emit(f, emit);
}

/// Move `from` to `to` inside the user's home, creating `to`'s folders (from
/// `backup` down) with the owner of `home`, so the user can delete them later.
pub(super) fn move_keeping_owner(
    sys: &System,
    home: &str,
    backup: &str,
    from: &str,
    to: &str,
) -> std::io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let owner = std::fs::metadata(sys.path(home))?;
    let parent = to.rsplit_once('/').map(|(d, _)| d).unwrap_or(to);
    std::fs::create_dir_all(sys.path(parent))?;
    let mut dir = parent.to_string();
    loop {
        std::os::unix::fs::chown(sys.path(&dir), Some(owner.uid()), Some(owner.gid()))?;
        if dir == backup || !dir.starts_with(backup) {
            break;
        }
        match dir.rsplit_once('/') {
            Some((up, _)) => dir = up.to_string(),
            None => break,
        }
    }
    // The base folder (~/.config/lt-macbook81-backup) too.
    if let Some((base, _)) = backup.rsplit_once('/') {
        std::os::unix::fs::chown(sys.path(base), Some(owner.uid()), Some(owner.gid()))?;
    }
    std::fs::rename(sys.path(from), sys.path(to))
}

/// Install the speakers: driver (DKMS, built for every kernel), driver
/// options, the one-output speaker setup with EQ, Master at 100%. Takes over an
/// existing driver registration and moves older per-user speaker settings to a
/// backup folder. Safe to run again. `exec` is `None` on a copy of the system
/// files: then only files are written.
pub fn install(
    sys: &System,
    home: Option<&str>,
    now: u64,
    mut exec: Option<&mut Exec>,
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
    let p = match install_plan(sys, home) {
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

    // 1. Driver source and DKMS registration.
    if p.driver_source {
        match exec.as_mut() {
            None => report.push_emit(
                Finding::warning(ITEM, "driver not registered, because this is a copy of the system files (DKMS needs the real system)."),
                emit,
            ),
            Some(run) => {
                let step = sys
                    .copy_tree(SHARE_DIR, SRC_DIR, ".git")
                    .map_err(|e| format!("cannot copy the driver to {SRC_DIR}: {e}"))
                    .and_then(|_| {
                        run("dkms", &["add", "-m", PACKAGE, "-v", VERSION], &[])
                            .map_err(|e| format!("`dkms add` failed: {e}"))
                    });
                match step {
                    Ok(()) => {
                        record.dkms.push(format!("{PACKAGE}/{VERSION}"));
                        changed = true;
                        report.push_emit(
                            Finding::ok(ITEM, format!("driver source in {SRC_DIR}, registered with DKMS.")),
                            emit,
                        );
                    }
                    Err(e) => {
                        sys.discard(SRC_DIR);
                        report.refuse(ITEM, e, emit);
                        return (report, false);
                    }
                }
            }
        }
    } else if !record
        .dkms
        .iter()
        .any(|d| d == &format!("{PACKAGE}/{VERSION}"))
    {
        report.push_emit(
            Finding::ok(
                ITEM,
                format!(
                    "{PACKAGE}/{VERSION} is already registered with DKMS; it is kept as it is."
                ),
            ),
            emit,
        );
    }

    // 2. Build for every kernel that lacks it (same steps as the pacman hook).
    if registered(sys) && !p.build.is_empty() {
        let exec_again = exec.as_deref_mut();
        if build_pending(
            sys,
            &p.build,
            false,
            exec_again,
            regenerate,
            &mut report,
            emit,
        ) {
            changed = true;
        }
    }

    // 3. Driver options.
    if p.options {
        match sys.write_file(MODPROBE_PATH, MODPROBE_CONF, 0o644) {
            Ok(()) => {
                if !record.files.iter().any(|f| f == MODPROBE_PATH) {
                    record.files.push(MODPROBE_PATH.to_string());
                }
                changed = true;
                report.push_emit(
                    Finding::ok(ITEM, format!("driver options written to {MODPROBE_PATH}.")),
                    emit,
                );
            }
            Err(e) => report.push_emit(
                Finding::error(ITEM, format!("cannot write {MODPROBE_PATH}: {e}.")),
                emit,
            ),
        }
    }

    // 4. Older per-user speaker settings move aside, then the system-wide file.
    if !p.takeover.is_empty() {
        let home = home.unwrap_or_default();
        let backup = format!("{home}/.config/lt-macbook81-backup/{now}");
        for f in &p.takeover {
            let target = format!(
                "{backup}/{}",
                f.trim_start_matches(&format!("{home}/.config/"))
            );
            let moved = move_keeping_owner(sys, home, &backup, f, &target);
            match moved {
                Ok(()) => {
                    record.backups.push(target.clone());
                    changed = true;
                    report.push_emit(Finding::ok(ITEM, format!("moved {f} to {target}.")), emit);
                }
                Err(e) => report.push_emit(
                    Finding::error(
                        ITEM,
                        format!(
                            "cannot move {f}: {e}. Move it away by hand, or the EQ runs twice."
                        ),
                    ),
                    emit,
                ),
            }
        }
    }
    if p.speaker {
        match sys.write_file(SPEAKER_PATH, SPEAKER_CONF, 0o644) {
            Ok(()) => {
                if !record.files.iter().any(|f| f == SPEAKER_PATH) {
                    record.files.push(SPEAKER_PATH.to_string());
                }
                changed = true;
                report.push_emit(
                    Finding::ok(
                        ITEM,
                        format!("speaker output with EQ written to {SPEAKER_PATH}."),
                    ),
                    emit,
                );
            }
            Err(e) => report.push_emit(
                Finding::error(ITEM, format!("cannot write {SPEAKER_PATH}: {e}.")),
                emit,
            ),
        }
    } else {
        report.push_emit(
            Finding::ok(ITEM, "speaker output with EQ already in place."),
            emit,
        );
    }

    // 5. Card Master at 100%, saved for the next startup.
    if let Some(run) = exec.as_mut() {
        run_or_warn(
            &mut **run,
            "amixer",
            &["-q", "-c", "PCH", "sset", "Master", "100%", "unmute"],
            &mut report,
            emit,
            "sound card Master volume set to 100%.",
        );
        run_or_warn(
            &mut **run,
            "alsactl",
            &["store"],
            &mut report,
            emit,
            "mixer levels saved for the next startup.",
        );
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
        let next = if patched_loaded(sys) {
            "done. Restart the sound as your user: `systemctl --user restart pipewire pipewire-pulse wireplumber`."
        } else {
            "done. Reboot to load the patched driver."
        };
        report.push_emit(Finding::ok(ITEM, next), emit);
    }
    (report, changed)
}

/// Remove what install added: the DKMS driver it registered and the files it
/// wrote. A driver registered another way stays; moved user files stay in
/// their backup folder.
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
            Finding::ok(
                ITEM,
                "not installed by this app, nothing to do. A driver installed another way stays.",
            ),
            emit,
        );
        return (report, false);
    };
    if !record.dkms.is_empty() {
        if let Some(run) = exec.as_mut() {
            if let Err(e) = run(
                "dkms",
                &["remove", "-m", PACKAGE, "-v", VERSION, "--all"],
                &[],
            ) {
                report.push_emit(
                    Finding::error(
                        ITEM,
                        format!("`dkms remove` failed: {e}. Nothing was removed."),
                    ),
                    emit,
                );
                return (report, false);
            }
        }
        match sys.remove_dir_all(SRC_DIR) {
            Ok(()) => report.push_emit(
                Finding::ok(ITEM, format!("driver removed from DKMS and {SRC_DIR}; the stock driver is back after a reboot.")),
                emit,
            ),
            Err(e) => report.push_emit(Finding::error(ITEM, format!("cannot remove {SRC_DIR}: {e}.")), emit),
        }
    }
    crate::components::remove_files(sys, ITEM, &record.files, &mut report, emit);
    if let Some(b) = record.backups.first() {
        let folder = b.rsplit_once('/').map(|(d, _)| d).unwrap_or(b);
        report.push_emit(
            Finding::ok(
                ITEM,
                format!("your earlier speaker settings are kept under {folder}."),
            ),
            emit,
        );
    }
    crate::components::forget(sys, &mut manifest, ID, ITEM, &mut report, emit);
    (report, true)
}
