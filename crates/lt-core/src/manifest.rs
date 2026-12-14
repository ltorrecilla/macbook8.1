//! Record of what this tool installed, so uninstall knows exactly what to undo.
//!
//! Stored as JSON in `/var/lib/lt-macbook81/manifest.json`, owned by root.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::system::System;

pub const MANIFEST_PATH: &str = "/var/lib/lt-macbook81/manifest.json";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    /// Keyed by component id, for example `keyboard`.
    pub components: BTreeMap<String, ComponentRecord>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentRecord {
    /// Unix time of the first install.
    pub installed_at: u64,
    /// Files this component created and removes on uninstall.
    pub files: Vec<String>,
    /// Keyboard: initcall names this tool added to the boot line.
    #[serde(default)]
    pub added_names: Vec<String>,
    /// Backups made before changing files that are not ours.
    #[serde(default)]
    pub backups: Vec<String>,
    /// Camera: DKMS modules this tool registered, as `name/version`.
    #[serde(default)]
    pub dkms: Vec<String>,
}

impl Manifest {
    /// Read the manifest. A missing file means nothing is installed; an
    /// unreadable or corrupt one is an error, so nothing gets overwritten blindly.
    pub fn load(sys: &System) -> Result<Manifest, String> {
        if !sys.exists(MANIFEST_PATH) {
            return Ok(Manifest {
                version: 1,
                ..Default::default()
            });
        }
        let text = sys
            .read(MANIFEST_PATH)
            .ok_or(format!("cannot read {MANIFEST_PATH}"))?;
        serde_json::from_str(&text).map_err(|e| format!("{MANIFEST_PATH} is damaged: {e}"))
    }

    pub fn save(&self, sys: &System) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).expect("manifest serializes") + "\n";
        sys.write_file(MANIFEST_PATH, &text, 0o644)
            .map_err(|e| format!("cannot write {MANIFEST_PATH}: {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn missing_is_empty_and_round_trips() {
        let d = TempDir::new("manifest");
        let sys = System::at(d.path());
        let mut m = Manifest::load(&sys).unwrap();
        assert!(m.components.is_empty());
        m.components.insert(
            "keyboard".into(),
            ComponentRecord {
                installed_at: 5,
                files: vec!["/a".into()],
                ..Default::default()
            },
        );
        m.save(&sys).unwrap();
        assert_eq!(Manifest::load(&sys).unwrap(), m);
    }

    #[test]
    fn damaged_is_an_error() {
        let d = TempDir::new("manifest-bad");
        d.write("var/lib/lt-macbook81/manifest.json", "{not json");
        assert!(Manifest::load(&System::at(d.path())).is_err());
    }
}
