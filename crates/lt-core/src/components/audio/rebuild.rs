//! Rebuild the speaker driver after kernel updates (`ltmb hook audio`): pick
//! the compiler, fetch and cache the kernel source, run DKMS offline.

use super::*;

/// Runs a program: (program, arguments, extra environment). `None` on a copy
/// of the system files.
pub type Exec<'a> = dyn FnMut(&str, &[&str], &[(&str, &str)]) -> Result<(), String> + 'a;

/// kernel.org folder and tarball for a kernel release such as `7.3.8-1-cachyos`.
/// A `.0` release is published without the `.0` (`linux-7.4.tar.xz`).
pub fn source_name(version: &str) -> Option<(String, String)> {
    let base = version.split(['-', '_']).next()?;
    let parts: Vec<&str> = base.split('.').collect();
    if parts.len() < 2 || parts.iter().any(|p| p.parse::<u32>().is_err()) {
        return None;
    }
    let file = if parts.len() >= 3 && parts[2] != "0" {
        format!("linux-{base}.tar.xz")
    } else {
        format!("linux-{}.{}.tar.xz", parts[0], parts[1])
    };
    Some((format!("v{}.x", parts[0]), file))
}

/// Compiler name and the environment variables that select it.
pub(crate) type Toolchain = (&'static str, Vec<(&'static str, &'static str)>);

/// Compiler settings matching the kernel's own build, from its `.config`.
pub(crate) fn compiler(sys: &System, version: &str) -> Result<Toolchain, String> {
    let config = sys
        .read(&format!("/usr/lib/modules/{version}/build/.config"))
        .ok_or_else(|| {
            format!(
                "headers for {version} are incomplete (no .config). Reinstall the headers package"
            )
        })?;
    let has = |line: &str| config.lines().any(|l| l.trim() == line);
    let tool = |t: &str| {
        ["/usr/bin", "/usr/local/bin", "/bin"]
            .iter()
            .any(|d| sys.exists(&format!("{d}/{t}")))
    };
    if has("CONFIG_CC_IS_CLANG=y") {
        if !tool("clang") || !tool("ld.lld") {
            return Err("this kernel is built with Clang, which is missing. Install it: `sudo pacman -S --needed clang lld`".to_string());
        }
        Ok((
            "Clang",
            vec![("LLVM", "1"), ("CC", "clang"), ("LD", "ld.lld")],
        ))
    } else if has("CONFIG_CC_IS_GCC=y") {
        if !tool("gcc") {
            return Err("this kernel is built with GCC, which is missing. Install it: `sudo pacman -S --needed base-devel`".to_string());
        }
        Ok(("GCC", vec![("CC", "gcc"), ("LD", "ld")]))
    } else {
        Err(format!("cannot tell which compiler built {version}"))
    }
}

pub(super) fn sha256_file(sys: &System, abs: &str) -> Option<String> {
    let mut f = std::fs::File::open(sys.path(abs)).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(
        hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
    )
}

/// The hash kernel.org lists for `file` in its `sha256sums.asc`.
pub fn listed_hash(sums: &str, file: &str) -> Option<String> {
    sums.lines().find_map(|l| {
        let mut w = l.split_whitespace();
        let hash = w.next()?;
        (w.next() == Some(file) && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()))
            .then(|| hash.to_lowercase())
    })
}

/// True when `file` is in the cache and still matches the hash saved with it.
pub(super) fn cached(sys: &System, file: &str) -> bool {
    let saved = sys.read(&format!("{CACHE_DIR}/{file}.sha256"));
    saved.is_some_and(|h| {
        sha256_file(sys, &format!("{CACHE_DIR}/{file}")).as_deref() == Some(h.trim())
    })
}

/// Download, check and cache the kernel source for `version`.
pub(super) fn fetch_source(sys: &System, exec: &mut Exec, version: &str) -> Result<String, String> {
    let (dir, file) = source_name(version)
        .ok_or_else(|| format!("cannot read the kernel release from {version}"))?;
    if cached(sys, &file) {
        return Ok(file);
    }
    let offline = "Connect to the internet and run `sudo ltmb hook audio`";
    std::fs::create_dir_all(sys.path(CACHE_DIR))
        .map_err(|e| format!("cannot create {CACHE_DIR}: {e}"))?;
    let sums_abs = format!("{CACHE_DIR}/sha256sums-{dir}.asc");
    let sums_real = sys.path(&sums_abs).to_string_lossy().into_owned();
    exec(
        "curl",
        &[
            "-fsSL",
            "--retry",
            "2",
            "-o",
            &sums_real,
            &format!("{KERNEL_ORG}/{dir}/sha256sums.asc"),
        ],
        &[],
    )
    .map_err(|e| format!("cannot download the kernel.org checksum list ({e}). {offline}"))?;
    let expected = sys
        .read(&sums_abs)
        .and_then(|s| listed_hash(&s, &file))
        .ok_or_else(|| {
            format!("kernel.org does not list {file}; this kernel release has no source there yet")
        })?;
    let part = format!("{CACHE_DIR}/{file}.part");
    let part_real = sys.path(&part).to_string_lossy().into_owned();
    exec(
        "curl",
        &[
            "-fsSL",
            "--retry",
            "2",
            "-o",
            &part_real,
            &format!("{KERNEL_ORG}/{dir}/{file}"),
        ],
        &[],
    )
    .map_err(|e| format!("cannot download {file} ({e}). {offline}"))?;
    if sha256_file(sys, &part).as_deref() != Some(expected.as_str()) {
        sys.discard(&part);
        return Err(format!("downloaded {file} does not match the kernel.org checksum; it was deleted. Try again later"));
    }
    std::fs::rename(sys.path(&part), sys.path(&format!("{CACHE_DIR}/{file}")))
        .map_err(|e| format!("cannot store {file}: {e}"))?;
    sys.write_file(
        &format!("{CACHE_DIR}/{file}.sha256"),
        &format!("{expected}\n"),
        0o644,
    )
    .map_err(|e| format!("cannot store the checksum of {file}: {e}"))?;
    Ok(file)
}

/// `wget` stand-in for the driver's build script: copies a cached kernel
/// source instead of downloading, and fails (so the script tries its next
/// name) when the file is not cached. The build never uses the network.
pub fn shim_contents(cache_real: &str) -> String {
    format!(
        r#"#!/bin/sh
# LT Macbook 8.1: serves kernel sources from {CACHE_DIR} to the audio driver build.
url=""; dir="."; prev=""
for a in "$@"; do
    case "$a" in http*://*) url="$a" ;; esac
    [ "$prev" = "-P" ] && dir="$a"
    prev="$a"
done
f="{cache_real}/${{url##*/}}"
if [ -n "$url" ] && [ -f "$f" ]; then
    mkdir -p "$dir" && cp "$f" "$dir/" && exit 0
fi
echo "lt-macbook81: ${{url##*/}} is not cached" >&2
exit 8
"#
    )
}

/// Delete cached sources no installed kernel needs any more.
pub(super) fn prune_cache(sys: &System) {
    let keep: Vec<String> = kernels::installed(sys)
        .iter()
        .filter_map(|k| source_name(&k.version).map(|(_, f)| f))
        .collect();
    for f in sys.list_dir(CACHE_DIR) {
        let base = f.trim_end_matches(".sha256").trim_end_matches(".part");
        if base.ends_with(".tar.xz") && !keep.iter().any(|k| k == base) {
            sys.discard(&format!("{CACHE_DIR}/{f}"));
        }
    }
}

/// Build the patched driver for every installed kernel that lacks it, then
/// rebuild the boot images. Run by pacman after kernel updates; safe to run
/// any time. `exec` is `None` on a copy of the system files.
pub fn hook(
    sys: &System,
    dry_run: bool,
    exec: Option<&mut Exec>,
    regenerate: Regenerate,
    emit: &mut dyn FnMut(&Finding),
) -> (Report, bool) {
    let mut report = Report::default();
    if !present(sys) {
        report.push_emit(Finding::ok(ITEM, "no CS4208 codec, nothing to do."), emit);
        return (report, false);
    }
    if !registered(sys) {
        report.push_emit(
            Finding::ok(
                ITEM,
                format!("{PACKAGE}/{VERSION} is not registered with DKMS, nothing to do."),
            ),
            emit,
        );
        return (report, false);
    }
    let pending: Vec<kernels::Kernel> = kernels::installed(sys)
        .into_iter()
        .filter(|k| modules_built(sys, &k.version) < MODULES.len())
        .collect();
    if pending.is_empty() {
        report.push_emit(
            Finding::ok(
                ITEM,
                "patched driver built for every kernel, nothing to do.",
            ),
            emit,
        );
        if !dry_run {
            prune_cache(sys);
        }
        return (report, false);
    }

    let built_any = build_pending(sys, &pending, dry_run, exec, regenerate, &mut report, emit);
    (report, built_any)
}

/// Build the driver for `pending` kernels, then rebuild boot images and prune
/// the source cache. Returns whether anything was built.
pub(super) fn build_pending(
    sys: &System,
    pending: &[kernels::Kernel],
    dry_run: bool,
    mut exec: Option<&mut Exec>,
    regenerate: Regenerate,
    report: &mut Report,
    emit: &mut dyn FnMut(&Finding),
) -> bool {
    let mut built_any = false;
    for k in pending {
        let v = k.version.as_str();
        if !has_headers(sys, v) {
            report.push_emit(
                Finding::error(ITEM, format!("{v}: not built, headers missing. Install {}, then run `sudo ltmb hook audio`.", headers_package(k))),
                emit,
            );
            continue;
        }
        let (cc, env) = match compiler(sys, v) {
            Ok(c) => c,
            Err(e) => {
                report.push_emit(Finding::error(ITEM, format!("{v}: not built, {e}.")), emit);
                continue;
            }
        };
        if dry_run {
            let src = source_name(v).map(|(_, f)| f).unwrap_or_default();
            let how = if cached(sys, &src) {
                "cached"
            } else {
                "downloaded from kernel.org"
            };
            report.push_emit(
                Finding::ok(
                    ITEM,
                    format!("{v}: would build with {cc}, kernel source {src} {how}."),
                ),
                emit,
            );
            continue;
        }
        let Some(run) = exec.as_mut() else {
            report.push_emit(
                Finding::warning(ITEM, format!("{v}: not built, because this is a copy of the system files (builds need the real system).")),
                emit,
            );
            continue;
        };
        report.push_emit(
            Finding::ok(ITEM, format!("{v}: getting the kernel source...")),
            emit,
        );
        if let Err(e) = fetch_source(sys, &mut **run, v) {
            report.push_emit(Finding::error(ITEM, format!("{v}: not built, {e}.")), emit);
            continue;
        }
        let shim = format!("{SHIM_DIR}/wget");
        let cache_real = sys.path(CACHE_DIR).to_string_lossy().into_owned();
        if let Err(e) = sys.write_file(&shim, &shim_contents(&cache_real), 0o755) {
            report.push_emit(
                Finding::error(ITEM, format!("{v}: not built, cannot write {shim}: {e}.")),
                emit,
            );
            continue;
        }
        let path = format!(
            "{}:{}",
            sys.path(SHIM_DIR).to_string_lossy(),
            std::env::var("PATH")
                .unwrap_or_else(|_| "/usr/local/sbin:/usr/local/bin:/usr/bin".into())
        );
        let mut full_env = env.clone();
        full_env.push(("PATH", path.as_str()));
        full_env.push(("LC_ALL", "C"));
        report.push_emit(
            Finding::ok(
                ITEM,
                format!("{v}: building the patched driver with {cc}, takes a few minutes..."),
            ),
            emit,
        );
        let result = run(
            "dkms",
            &["install", "-m", PACKAGE, "-v", VERSION, "-k", v],
            &full_env,
        );
        sys.discard(SHIM_DIR);
        match result {
            Err(e) => report.push_emit(
                Finding::error(
                    ITEM,
                    format!("{v}: build failed ({e}). The log is /var/lib/dkms/{PACKAGE}/{VERSION}/build/make.log."),
                ),
                emit,
            ),
            Ok(()) if modules_built(sys, v) < MODULES.len() => report.push_emit(
                Finding::error(ITEM, format!("{v}: DKMS finished but the modules are missing. Run `dkms status` and read its log.")),
                emit,
            ),
            Ok(()) => {
                built_any = true;
                report.push_emit(Finding::ok(ITEM, format!("{v}: patched driver built.")), emit);
            }
        }
    }

    if built_any {
        if let Some(r) = regenerate {
            match r() {
                Ok(()) => report.push_emit(Finding::ok(ITEM, "boot images rebuilt."), emit),
                Err(e) => report.push_emit(
                    Finding::error(ITEM, format!("boot images were not rebuilt: {e}. Run `sudo limine-mkinitcpio` before rebooting.")),
                    emit,
                ),
            }
        }
        prune_cache(sys);
        let running = kernels::running(sys);
        if pending.iter().any(|k| Some(&k.version) == running.as_ref()) {
            report.push_emit(Finding::ok(ITEM, "reboot to use the rebuilt driver."), emit);
        }
    }
    built_any
}
