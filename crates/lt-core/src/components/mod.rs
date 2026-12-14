//! One module per fix. Each offers a read-only `check` and, where built, a fix.

pub mod audio;
pub mod bluetooth;
pub mod camera;
pub mod cpu;
pub mod keyboard;
pub mod printers;
pub mod sleep;

use crate::manifest::Manifest;
use crate::status::{Finding, Report};
use crate::system::System;

/// Uninstall step shared by the components: delete the files an install
/// recorded, with one OK or Error line per file. Missing files count as removed.
pub(crate) fn remove_files(
    sys: &System,
    item: &str,
    files: &[String],
    report: &mut Report,
    emit: &mut dyn FnMut(&Finding),
) {
    for f in files {
        match sys.remove_file(f) {
            Ok(()) => report.push_emit(Finding::ok(item, format!("removed {f}.")), emit),
            Err(e) => report.push_emit(
                Finding::error(item, format!("cannot remove {f}: {e}.")),
                emit,
            ),
        }
    }
}

/// Last uninstall step: drop the component from the manifest and save it.
pub(crate) fn forget(
    sys: &System,
    manifest: &mut Manifest,
    id: &str,
    item: &str,
    report: &mut Report,
    emit: &mut dyn FnMut(&Finding),
) {
    manifest.components.remove(id);
    if let Err(e) = manifest.save(sys) {
        report.push_emit(Finding::error(item, e), emit);
    }
}
