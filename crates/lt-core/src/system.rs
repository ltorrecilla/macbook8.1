//! Access to the machine's files, relative to a root folder.
//!
//! Production uses `/`. Tests and dry runs point `root` at a fixture or a copy,
//! so no check or fix ever needs the real system to be tested.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct System {
    root: PathBuf,
}

impl System {
    /// The real machine.
    pub fn real() -> Self {
        System {
            root: PathBuf::from("/"),
        }
    }

    /// A fixture or copy of the machine's files under `root`.
    pub fn at(root: impl Into<PathBuf>) -> Self {
        System { root: root.into() }
    }

    /// True when this is the live system, so external commands may run.
    pub fn is_real(&self) -> bool {
        self.root == Path::new("/")
    }

    /// Map an absolute system path (`/etc/default/limine`) into the root folder.
    pub fn path(&self, abs: &str) -> PathBuf {
        self.root.join(abs.trim_start_matches('/'))
    }

    /// File contents, or `None` when missing or unreadable. Invalid UTF-8 is replaced.
    pub fn read(&self, abs: &str) -> Option<String> {
        fs::read(self.path(abs))
            .ok()
            .map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    /// Raw file contents, for binary files such as firmware.
    pub fn read_bytes(&self, abs: &str) -> Option<Vec<u8>> {
        fs::read(self.path(abs)).ok()
    }

    /// True when the file exists, even if this user cannot read it.
    pub fn exists(&self, abs: &str) -> bool {
        self.path(abs).exists()
    }

    pub fn is_file(&self, abs: &str) -> bool {
        self.path(abs).is_file()
    }

    /// Names of the entries in a folder, sorted; empty when the folder is missing.
    pub fn list_dir(&self, abs: &str) -> Vec<String> {
        let mut names: Vec<String> = match fs::read_dir(self.path(abs)) {
            Ok(entries) => entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect(),
            Err(_) => Vec::new(),
        };
        names.sort();
        names
    }

    /// Copy `abs` to `backup_abs`, keeping permissions. Refuses to overwrite.
    pub fn backup(&self, abs: &str, backup_abs: &str) -> io::Result<()> {
        let target = self.path(backup_abs);
        if target.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("backup {backup_abs} already exists"),
            ));
        }
        fs::copy(self.path(abs), target).map(|_| ())
    }

    /// Create or replace a file atomically with the given Unix mode, creating
    /// parent folders. Used for files this tool owns (hook, manifest).
    pub fn write_file(&self, abs: &str, contents: &str, mode: u32) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let path = self.path(abs);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("ltmb-tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(contents.as_bytes())?;
            f.sync_all()?;
        }
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
        fs::rename(&tmp, &path)
    }

    /// Write to an existing file in place, for kernel settings under `/sys`
    /// (they cannot be replaced by rename).
    pub fn write_in_place(&self, abs: &str, contents: &str) -> io::Result<()> {
        fs::write(self.path(abs), contents)
    }

    /// Create or replace a binary file atomically with the given Unix mode.
    pub fn write_bytes(&self, abs: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        use std::os::unix::fs::PermissionsExt;
        let path = self.path(abs);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("ltmb-tmp");
        fs::write(&tmp, contents)?;
        fs::set_permissions(&tmp, fs::Permissions::from_mode(mode))?;
        fs::rename(&tmp, &path)
    }

    /// Delete a folder and everything in it. Missing is not an error.
    pub fn remove_dir_all(&self, abs: &str) -> io::Result<()> {
        match fs::remove_dir_all(self.path(abs)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Create a new folder only this user can read (mode 0700). Fails if it exists.
    pub fn create_private_dir(&self, abs: &str) -> io::Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        if let Some(parent) = self.path(abs).parent() {
            fs::create_dir_all(parent)?;
        }
        fs::DirBuilder::new().mode(0o700).create(self.path(abs))
    }

    /// Copy a folder tree, leaving out entries named `skip` (for example `.git`).
    pub fn copy_tree(&self, from_abs: &str, to_abs: &str, skip: &str) -> io::Result<()> {
        fn walk(from: &std::path::Path, to: &std::path::Path, skip: &str) -> io::Result<()> {
            fs::create_dir_all(to)?;
            for entry in fs::read_dir(from)? {
                let entry = entry?;
                if entry.file_name() == skip {
                    continue;
                }
                let target = to.join(entry.file_name());
                if entry.file_type()?.is_dir() {
                    walk(&entry.path(), &target, skip)?;
                } else {
                    fs::copy(entry.path(), &target)?;
                }
            }
            Ok(())
        }
        walk(&self.path(from_abs), &self.path(to_abs), skip)
    }

    /// True when `abs` exists as a file, folder or symbolic link (even a dangling one).
    pub fn exists_or_link(&self, abs: &str) -> bool {
        self.path(abs).symlink_metadata().is_ok()
    }

    /// True when the program `name` is installed in one of the usual folders.
    pub fn has_tool(&self, name: &str) -> bool {
        ["/usr/bin", "/usr/local/bin", "/bin"]
            .iter()
            .any(|d| self.exists(&format!("{d}/{name}")))
    }

    /// Best-effort cleanup of a scratch folder or a half-written file after
    /// the real outcome was already reported. A failure only leaves a
    /// harmless leftover, so it is ignored on purpose.
    pub fn discard(&self, abs: &str) {
        let path = self.path(abs);
        if path.is_dir() {
            let _ = fs::remove_dir_all(path);
        } else {
            let _ = fs::remove_file(path);
        }
    }

    /// Delete a file. Missing files are not an error.
    pub fn remove_file(&self, abs: &str) -> io::Result<()> {
        match fs::remove_file(self.path(abs)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Replace an existing file atomically: write a temporary file next to it,
    /// copy the original permissions, then rename over the original.
    pub fn replace_file(&self, abs: &str, contents: &str) -> io::Result<()> {
        let path = self.path(abs);
        let perms = fs::metadata(&path)?.permissions();
        let tmp = path.with_extension("ltmb-tmp");
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(contents.as_bytes())?;
            f.sync_all()?;
        }
        fs::set_permissions(&tmp, perms)?;
        fs::rename(&tmp, &path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_relative_to_root() {
        let sys = System::at("/tmp/fixture");
        assert_eq!(
            sys.path("/etc/default/limine"),
            PathBuf::from("/tmp/fixture/etc/default/limine")
        );
        assert!(!sys.is_real());
        assert!(System::real().is_real());
    }

    #[test]
    fn replace_and_backup() {
        let dir = crate::testutil::TempDir::new("system");
        dir.write("etc/x", "old\n");
        let sys = System::at(dir.path());
        sys.backup("/etc/x", "/etc/x.bak").unwrap();
        assert!(
            sys.backup("/etc/x", "/etc/x.bak").is_err(),
            "must not overwrite a backup"
        );
        sys.replace_file("/etc/x", "new\n").unwrap();
        assert_eq!(sys.read("/etc/x").unwrap(), "new\n");
        assert_eq!(sys.read("/etc/x.bak").unwrap(), "old\n");
        assert!(!sys.is_file("/etc/x.ltmb-tmp"));
    }
}
