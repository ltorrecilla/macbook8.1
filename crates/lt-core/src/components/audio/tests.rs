use super::*;
use crate::testutil::TempDir;

const RUNNING: &str = "7.3.8-1-cachyos";
const LTS: &str = "6.18.67-1-cachyos-lts";

/// A MacBook with the codec, two kernels with headers, DKMS registered.
fn machine() -> TempDir {
    let d = TempDir::new("audio");
    d.write("sys/class/sound/hwC1D0/vendor_id", "0x10134208\n");
    d.write("proc/sys/kernel/osrelease", &format!("{RUNNING}\n"));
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
    for t in ["dkms", "clang", "ld.lld", "gcc"] {
        d.write(&format!("usr/bin/{t}"), "");
    }
    d.write(
        &format!("var/lib/dkms/{PACKAGE}/{VERSION}/source/dkms.conf"),
        "",
    );
    d
}

fn build(d: &TempDir, v: &str) {
    for m in MODULES {
        d.write(&format!("usr/lib/modules/{v}/updates/dkms/{m}.ko.zst"), "");
    }
}

fn working(d: &TempDir, home: &str) {
    build(d, RUNNING);
    build(d, LTS);
    d.write(
        "etc/modprobe.d/mb81-singlecmd.conf",
        "# comment\nsoftdep snd_hda_intel pre: snd_hda_codec_cs420x\noptions snd_hda_intel single_cmd=1 power_save=0\n",
    );
    for m in MODULES {
        d.write(&format!("sys/module/{}/taint", m.replace('-', "_")), "OE\n");
    }
    d.write(
        "proc/asound/card1/pcm2p/info",
        "card: 1\nid: CS4208 Speaker\n",
    );
    d.write(
        &format!("{home}/.config/wireplumber/wireplumber.conf.d/51-raw.conf"),
        "node.name = \"MacBook_Speaker_Raw\"\n",
    );
    d.write(
        &format!("{home}/.config/pipewire/pipewire.conf.d/51-eq.conf"),
        "node.name = \"MacBook_Speaker\"\nnode.target = \"MacBook_Speaker_Raw\"\n",
    );
}

fn worst(s: &State) -> Status {
    s.findings().iter().map(|f| f.status).max().unwrap()
}

#[test]
fn working_setup_is_all_ok() {
    let d = machine();
    working(&d, "/home/user1");
    let sys = System::at(d.path());
    let s = state(&sys, Some("/home/user1")).unwrap();
    assert!(s.installed);
    assert_eq!(worst(&s), Status::Ok, "{:#?}", s.findings());
    assert_eq!(s.kernels.len(), 2);
    assert!(s.kernels[1].label.ends_with("(running)"));
}

#[test]
fn after_kernel_update_reports_missing_build_and_stock_driver() {
    let d = machine();
    working(&d, "/home/user1");
    // New kernels: nothing built, stock modules loaded.
    for v in [RUNNING, LTS] {
        for m in MODULES {
            std::fs::remove_file(
                d.path()
                    .join(format!("usr/lib/modules/{v}/updates/dkms/{m}.ko.zst")),
            )
            .unwrap();
        }
    }
    for m in MODULES {
        d.write(&format!("sys/module/{}/taint", m.replace('-', "_")), "\n");
    }
    std::fs::remove_file(d.path().join("proc/asound/card1/pcm2p/info")).unwrap();
    let sys = System::at(d.path());
    let s = state(&sys, Some("/home/user1")).unwrap();
    assert_eq!(s.running.status, Status::Error);
    assert!(s.running.message.contains("ltmb hook audio"));
    assert!(s.kernels.iter().all(|r| r.status == Status::Error));
}

#[test]
fn missing_options_sinks_and_default() {
    let d = machine();
    build(&d, RUNNING);
    build(&d, LTS);
    d.write(
        "etc/modprobe.d/x.conf",
        "options snd-hda-intel power_save=0\n",
    );
    d.write(
        "home/u/.local/state/wireplumber/default-nodes",
        "[default-nodes]\ndefault.configured.audio.sink=MacBook_Speaker_Raw\n",
    );
    d.write(
        "home/u/.config/pipewire/pipewire.conf.d/51-eq.conf",
        "node.name = \"MacBook_Speaker\"\n",
    );
    let sys = System::at(d.path());
    assert_eq!(
        missing_options(&sys),
        [
            "softdep snd_hda_intel pre: snd_hda_codec_cs420x",
            "options snd_hda_intel single_cmd=1"
        ]
    );
    let text: Vec<String> = state(&sys, Some("/home/u"))
        .unwrap()
        .findings()
        .iter()
        .map(|f| format!("{} {}", f.status.word(), f.message))
        .collect();
    assert!(
        text.iter()
            .any(|t| t.starts_with("Warning no MacBook_Speaker_Raw")),
        "{text:#?}"
    );
    assert!(
        text.iter()
            .any(|t| t.starts_with("Warning default output is MacBook_Speaker_Raw")),
        "{text:#?}"
    );
}

#[test]
fn not_installed_and_no_codec() {
    let d = TempDir::new("audio-none");
    assert!(state(&System::at(d.path()), None).is_none());
    d.write("sys/class/sound/hwC1D0/vendor_id", "0x10134208\n");
    let s = state(&System::at(d.path()), None).unwrap();
    assert!(!s.installed);
    assert_eq!(s.running.status, Status::Error);
}

#[test]
fn source_names() {
    assert_eq!(
        source_name("7.3.8-1-cachyos"),
        Some(("v7.x".into(), "linux-7.3.8.tar.xz".into()))
    );
    assert_eq!(
        source_name("6.18.67-1-cachyos-lts"),
        Some(("v6.x".into(), "linux-6.18.67.tar.xz".into()))
    );
    assert_eq!(
        source_name("7.4.0-1-cachyos"),
        Some(("v7.x".into(), "linux-7.4.tar.xz".into()))
    );
    assert_eq!(
        source_name("7.4-rc1"),
        Some(("v7.x".into(), "linux-7.4.tar.xz".into()))
    );
    assert_eq!(source_name("garbage"), None);
    let sums = "-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n\n\
        aa00000000000000000000000000000000000000000000000000000000000000  linux-7.3.7.tar.xz\n\
        BB00000000000000000000000000000000000000000000000000000000000000  linux-7.3.8.tar.xz\n";
    assert_eq!(
        listed_hash(sums, "linux-7.3.8.tar.xz").unwrap(),
        format!("bb{}", "0".repeat(62))
    );
    assert_eq!(listed_hash(sums, "linux-7.3.9.tar.xz"), None);
}

#[test]
fn hook_builds_missing_kernels_with_the_right_compiler_and_caches_source() {
    let d = machine();
    build(&d, LTS);
    let sys = System::at(d.path());
    let root = d.path().to_path_buf();
    let tarball = b"fake kernel source";
    let hash: String = Sha256::digest(tarball)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut calls: Vec<String> = Vec::new();
    let mut exec = |prog: &str, args: &[&str], env: &[(&str, &str)]| -> Result<(), String> {
        calls.push(format!(
            "{prog} {} | {}",
            args.join(" "),
            env.iter()
                .filter(|(k, _)| *k != "PATH")
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(" ")
        ));
        match prog {
            "curl" => {
                let out = args[args.iter().position(|a| *a == "-o").unwrap() + 1];
                let body: Vec<u8> = if args.last().unwrap().ends_with("sha256sums.asc") {
                    format!("{hash}  linux-7.3.8.tar.xz\n").into_bytes()
                } else {
                    tarball.to_vec()
                };
                std::fs::write(out, body).map_err(|e| e.to_string())
            }
            "dkms" => {
                let path = env.iter().find(|(k, _)| *k == "PATH").unwrap().1;
                assert!(path.starts_with(
                    &root
                        .join("run/lt-macbook81/audio-build")
                        .to_string_lossy()
                        .into_owned()
                ));
                for m in MODULES {
                    let p = root.join(format!("usr/lib/modules/{RUNNING}/updates/dkms/{m}.ko.zst"));
                    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                    std::fs::write(p, "").unwrap();
                }
                Ok(())
            }
            _ => Err("unexpected".into()),
        }
    };
    let mut regen_calls = 0;
    let mut regen = || {
        regen_calls += 1;
        Ok(())
    };
    let mut steps = Vec::new();
    let (report, changed) = hook(&sys, false, Some(&mut exec), Some(&mut regen), &mut |f| {
        steps.push(f.message.clone())
    });
    assert!(changed, "{steps:#?}");
    assert_eq!(report.worst(), Status::Ok, "{steps:#?}");
    assert_eq!(regen_calls, 1);
    assert_eq!(calls.len(), 3, "{calls:#?}");
    assert!(
        calls[2].starts_with(&format!(
            "dkms install -m {PACKAGE} -v {VERSION} -k {RUNNING} | LLVM=1 CC=clang LD=ld.lld"
        )),
        "{calls:#?}"
    );
    assert!(cached(&sys, "linux-7.3.8.tar.xz"));
    assert!(!sys.exists(SHIM_DIR), "shim is removed after the build");
    assert!(steps
        .iter()
        .any(|s| s == "reboot to use the rebuilt driver."));

    // Second run: everything built, nothing to do, no downloads.
    let mut none = |_: &str, _: &[&str], _: &[(&str, &str)]| -> Result<(), String> {
        panic!("no calls expected")
    };
    let (_, changed) = hook(&sys, false, Some(&mut none), None, &mut |_| {});
    assert!(!changed);
}

#[test]
fn hook_offline_reports_error_with_fix_and_changes_nothing() {
    let d = machine();
    let sys = System::at(d.path());
    let mut offline = |prog: &str, _: &[&str], _: &[(&str, &str)]| -> Result<(), String> {
        assert_eq!(prog, "curl");
        Err("exit status: 6".into())
    };
    let mut regen = || -> Result<(), String> { panic!("no rebuild without a build") };
    let (report, changed) = hook(
        &sys,
        false,
        Some(&mut offline),
        Some(&mut regen),
        &mut |_| {},
    );
    assert!(!changed);
    assert_eq!(report.count(Status::Error), 2);
    assert!(report.findings.iter().all(|f| f.status != Status::Error
        || f.message
            .contains("Connect to the internet and run `sudo ltmb hook audio`")));
}

#[test]
fn hook_uses_cache_offline_and_reports_missing_tools() {
    let d = machine();
    let sys = System::at(d.path());
    let body = b"cached source";
    let hash: String = Sha256::digest(body)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    d.write(
        "var/cache/lt-macbook81/kernel-src/linux-6.18.67.tar.xz",
        "cached source",
    );
    d.write(
        "var/cache/lt-macbook81/kernel-src/linux-6.18.67.tar.xz.sha256",
        &format!("{hash}\n"),
    );
    d.write(
        "var/cache/lt-macbook81/kernel-src/linux-6.18.55.tar.xz",
        "old",
    );
    std::fs::remove_file(d.path().join("usr/bin/clang")).unwrap();
    let root = d.path().to_path_buf();
    let mut exec = |prog: &str, args: &[&str], env: &[(&str, &str)]| -> Result<(), String> {
        assert_eq!(prog, "dkms", "cached source needs no download");
        assert!(args.contains(&LTS));
        assert!(env.contains(&("CC", "gcc")));
        for m in MODULES {
            let p = root.join(format!("usr/lib/modules/{LTS}/updates/dkms/{m}.ko.zst"));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "").unwrap();
        }
        Ok(())
    };
    let mut msgs = Vec::new();
    let (report, changed) = hook(&sys, false, Some(&mut exec), None, &mut |f| {
        msgs.push(format!("{} {}", f.status.word(), f.message))
    });
    assert!(changed);
    assert_eq!(report.count(Status::Error), 1, "{msgs:#?}");
    assert!(
        msgs.iter()
            .any(|m| m.contains("sudo pacman -S --needed clang lld")),
        "{msgs:#?}"
    );
    assert!(
        !sys.exists("/var/cache/lt-macbook81/kernel-src/linux-6.18.55.tar.xz"),
        "old source pruned"
    );
    assert!(sys.exists("/var/cache/lt-macbook81/kernel-src/linux-6.18.67.tar.xz"));
}

#[test]
fn hook_dry_run_and_not_registered() {
    let d = machine();
    let sys = System::at(d.path());
    let mut msgs = Vec::new();
    let (_, changed) = hook(&sys, true, None, None, &mut |f| {
        msgs.push(f.message.clone())
    });
    assert!(!changed);
    assert!(
        msgs.iter()
            .any(|m| m
                .contains("would build with Clang, kernel source linux-7.3.8.tar.xz downloaded")),
        "{msgs:#?}"
    );
    assert!(
        msgs.iter().any(|m| m.contains("would build with GCC")),
        "{msgs:#?}"
    );
    std::fs::remove_dir_all(d.path().join("var/lib/dkms")).unwrap();
    let (report, changed) = hook(&sys, false, None, None, &mut |_| {});
    assert!(!changed);
    assert_eq!(report.worst(), Status::Ok);
}

#[test]
fn shim_serves_cache_and_fails_otherwise() {
    let d = TempDir::new("audio-shim");
    d.write("cache/linux-7.4.tar.xz", "src");
    let cache = d.path().join("cache").to_string_lossy().into_owned();
    let shim = d.path().join("wget");
    std::fs::write(&shim, shim_contents(&cache)).unwrap();
    let out = d.path().join("build").to_string_lossy().into_owned();
    let run = |url: &str| {
        std::process::Command::new("sh")
            .arg(&shim)
            .args(["-c", url, "-P", &out])
            .status()
            .unwrap()
            .code()
    };
    assert_eq!(
        run("https://cdn.kernel.org/pub/linux/kernel/v7.x/linux-7.4.0.tar.xz"),
        Some(8)
    );
    assert_eq!(
        run("https://cdn.kernel.org/pub/linux/kernel/v7.x/linux-7.4.tar.xz"),
        Some(0)
    );
    assert_eq!(
        std::fs::read_to_string(d.path().join("build/linux-7.4.tar.xz")).unwrap(),
        "src"
    );
}

fn tools(d: &TempDir) {
    for t in ["make", "python3", "curl", "amixer", "alsactl"] {
        d.write(&format!("usr/bin/{t}"), "");
    }
}

fn user_files(d: &TempDir) {
    d.write(
        "home/u/.config/wireplumber/wireplumber.conf.d/51-mb81-rawpcm-speaker.conf",
        "node.name = \"MacBook_Speaker_Raw\"\n",
    );
    d.write(
        "home/u/.config/pipewire/pipewire.conf.d/51-macbook81-speaker.conf",
        "node.name = \"MacBook_Speaker\"\n",
    );
    d.write(
        "home/u/.config/pipewire/pipewire.conf.d/other.conf",
        "something else\n",
    );
}

#[test]
fn install_on_a_fresh_macbook_then_uninstall() {
    let d = machine();
    std::fs::remove_dir_all(d.path().join("var/lib/dkms")).unwrap();
    tools(&d);
    user_files(&d);
    d.write(
        &format!("{SHARE_DIR}/dkms.conf"),
        "PACKAGE_NAME=\"macbook12-audio\"\n",
    );
    d.write(&format!("{SHARE_DIR}/patch_cirrus/cs420x.c"), "// code\n");
    let sys = System::at(d.path());
    assert!(preview(&sys, Some("/home/u"), true)
        .unwrap()
        .iter()
        .any(|l| l.contains("register it with DKMS")));

    let root = d.path().to_path_buf();
    let tarball = b"src";
    let hash: String = Sha256::digest(tarball)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut calls: Vec<String> = Vec::new();
    let mut exec = |prog: &str, args: &[&str], _env: &[(&str, &str)]| -> Result<(), String> {
        calls.push(format!("{prog} {}", args.join(" ")));
        match (prog, args.first().copied()) {
            ("dkms", Some("add")) => {
                std::fs::create_dir_all(
                    root.join(format!("var/lib/dkms/{PACKAGE}/{VERSION}/source")),
                )
                .unwrap();
                Ok(())
            }
            ("dkms", Some("install")) => {
                let v = args.last().unwrap();
                for m in MODULES {
                    let p = root.join(format!("usr/lib/modules/{v}/updates/dkms/{m}.ko.zst"));
                    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                    std::fs::write(p, "").unwrap();
                }
                Ok(())
            }
            ("dkms", Some("remove")) => Ok(()),
            ("curl", _) => {
                let out = args[args.iter().position(|a| *a == "-o").unwrap() + 1];
                let url = args.last().unwrap();
                let file = url.rsplit('/').next().unwrap();
                let body = if file == "sha256sums.asc" {
                    format!("{hash}  linux-7.3.8.tar.xz\n{hash}  linux-6.18.67.tar.xz\n")
                        .into_bytes()
                } else {
                    tarball.to_vec()
                };
                std::fs::write(out, body).map_err(|e| e.to_string())
            }
            ("amixer" | "alsactl", _) => Ok(()),
            _ => Err(format!("unexpected {prog}")),
        }
    };
    let mut regen = 0;
    let mut rebuild = || {
        regen += 1;
        Ok(())
    };
    let mut msgs = Vec::new();
    let (report, changed) = install(
        &sys,
        Some("/home/u"),
        7,
        Some(&mut exec),
        Some(&mut rebuild),
        &mut |f| msgs.push(format!("{} {}", f.status.word(), f.message)),
    );
    assert!(changed, "{msgs:#?}");
    assert_eq!(report.worst(), Status::Ok, "{msgs:#?}");
    assert_eq!(regen, 1);
    assert!(sys.is_file(&format!("{SRC_DIR}/patch_cirrus/cs420x.c")));
    assert_eq!(sys.read(MODPROBE_PATH).unwrap(), MODPROBE_CONF);
    assert_eq!(sys.read(SPEAKER_PATH).unwrap(), SPEAKER_CONF);
    assert!(
        user_speaker_files(&sys, "/home/u").is_empty(),
        "user copies moved"
    );
    assert!(sys.is_file(
        "/home/u/.config/lt-macbook81-backup/7/pipewire/pipewire.conf.d/51-macbook81-speaker.conf"
    ));
    assert!(
        sys.is_file("/home/u/.config/pipewire/pipewire.conf.d/other.conf"),
        "unrelated file stays"
    );
    assert!(calls
        .iter()
        .any(|c| c == "amixer -q -c PCH sset Master 100% unmute"));
    let rec = Manifest::load(&sys).unwrap().components[ID].clone();
    assert_eq!(rec.dkms, [format!("{PACKAGE}/{VERSION}")]);
    assert_eq!(rec.files, [MODPROBE_PATH, SPEAKER_PATH]);
    assert_eq!(rec.backups.len(), 2);

    // The check now sees one output with the EQ inside, and no duplicates.
    let s = state(&sys, Some("/home/u")).unwrap();
    let text: Vec<String> = s
        .findings()
        .iter()
        .map(|f| format!("{} {}", f.status.word(), f.message))
        .collect();
    assert!(
        text.iter()
            .any(|t| t.starts_with("OK speaker EQ built into the speaker output")),
        "{text:#?}"
    );
    assert!(!text.iter().any(|t| t.contains("twice")), "{text:#?}");

    // Second run: nothing to change.
    let mut quiet = |prog: &str, _: &[&str], _: &[(&str, &str)]| -> Result<(), String> {
        assert!(prog == "amixer" || prog == "alsactl", "unexpected {prog}");
        Ok(())
    };
    let (_, changed) = install(
        &sys,
        Some("/home/u"),
        8,
        Some(&mut quiet),
        None,
        &mut |_| {},
    );
    assert!(!changed);

    let mut removed = Vec::new();
    let mut rm = |prog: &str, args: &[&str], _: &[(&str, &str)]| -> Result<(), String> {
        removed.push(format!("{prog} {}", args.join(" ")));
        Ok(())
    };
    let (report, changed) = uninstall(&sys, Some(&mut rm), &mut |_| {});
    assert!(changed);
    assert_eq!(report.worst(), Status::Ok);
    assert_eq!(
        removed,
        [format!("dkms remove -m {PACKAGE} -v {VERSION} --all")]
    );
    assert!(!sys.exists(SRC_DIR) && !sys.exists(MODPROBE_PATH) && !sys.exists(SPEAKER_PATH));
    assert!(!Manifest::load(&sys).unwrap().components.contains_key(ID));
}

#[test]
fn install_over_an_existing_driver_keeps_it() {
    let d = machine();
    working(&d, "/home/u");
    tools(&d);
    let sys = System::at(d.path());
    let mut exec = |prog: &str, _: &[&str], _: &[(&str, &str)]| -> Result<(), String> {
        assert!(
            prog == "amixer" || prog == "alsactl",
            "no DKMS work expected, got {prog}"
        );
        Ok(())
    };
    let mut msgs = Vec::new();
    let (report, changed) = install(&sys, Some("/home/u"), 9, Some(&mut exec), None, &mut |f| {
        msgs.push(f.message.clone())
    });
    assert!(changed);
    assert_eq!(report.worst(), Status::Ok, "{msgs:#?}");
    assert!(msgs
        .iter()
        .any(|m| m.contains("already registered with DKMS; it is kept")));
    assert!(!sys.exists(MODPROBE_PATH), "options already set elsewhere");
    let rec = Manifest::load(&sys).unwrap().components[ID].clone();
    assert!(rec.dkms.is_empty());
    assert_eq!(rec.files, [SPEAKER_PATH]);
    // Uninstall leaves the driver it did not add.
    let mut none = |p: &str, _: &[&str], _: &[(&str, &str)]| -> Result<(), String> {
        panic!("unexpected {p}")
    };
    let (_, changed) = uninstall(&sys, Some(&mut none), &mut |_| {});
    assert!(changed);
    assert!(registered(&sys));
}

#[test]
fn install_refuses_without_tools_or_headers() {
    let d = machine();
    std::fs::remove_file(
        d.path()
            .join(format!("usr/lib/modules/{LTS}/build/Makefile")),
    )
    .unwrap();
    let sys = System::at(d.path());
    let err = preview(&sys, None, true).unwrap_err();
    assert!(
        err.contains("sudo pacman -S --needed make python curl alsa-utils"),
        "{err}"
    );
    assert!(
        err.contains("Install linux-cachyos-lts-headers first"),
        "{err}"
    );
    let (report, changed) = install(&sys, None, 1, None, None, &mut |_| {});
    assert!(!changed);
    assert!(report
        .findings
        .iter()
        .all(|f| f.message.ends_with("Nothing was changed.")));
}

#[test]
fn speaker_config_fits_pipewire_limits() {
    // An ALSA output takes at most 8 graphs of 511 bytes each.
    let graphs: Vec<&str> = SPEAKER_CONF
        .lines()
        .filter(|l| l.trim_start().starts_with("{ nodes = ["))
        .collect();
    assert!(
        !graphs.is_empty() && graphs.len() <= 8,
        "{} graphs",
        graphs.len()
    );
    for g in graphs {
        assert!(g.trim().len() < 400, "graph too long: {g}");
    }
}
