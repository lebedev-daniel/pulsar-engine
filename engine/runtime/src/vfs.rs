//! Read-only access to game content by logical asset path.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Owns the directory mounts in a single logical asset namespace.
#[derive(Default)]
pub struct Vfs {
    directories: Vec<PathBuf>,
}

impl Vfs {
    /// Creates an empty asset namespace.
    pub fn new() -> Self {
        Self::default()
    }

    /// Mounts an existing directory at the root of the asset namespace.
    ///
    /// The mount uses the resolved absolute directory path. A newly mounted
    /// directory takes precedence over earlier mounts. Use trusted directories.
    pub fn mount_directory(&mut self, directory: impl AsRef<Path>) -> io::Result<()> {
        let directory = directory.as_ref().canonicalize()?;
        if !directory.metadata()?.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::NotADirectory,
                format!(
                    "Expected a directory for asset mount {}",
                    directory.display()
                ),
            ));
        }

        self.directories.push(directory);
        Ok(())
    }

    /// Reads a regular file into an owned byte buffer.
    ///
    /// The logical path uses nonempty components separated by `/`. Dot and
    /// parent components, backslashes, colons, and null characters are invalid.
    /// The resolved file must be inside its mount. Mounts are searched newest
    /// first. Only `NotFound` allows the search to continue to the next mount.
    pub fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        if path.split('/').any(|component| {
            component.is_empty()
                || matches!(component, "." | "..")
                || component.contains(['\\', ':', '\0'])
        }) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Invalid logical asset path {path:?}"),
            ));
        }

        for directory in self.directories.iter().rev() {
            match read_from_directory(directory, path) {
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                result => return result,
            }
        }

        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("Could not find asset {path:?}"),
        ))
    }
}

fn read_from_directory(directory: &Path, path: &str) -> io::Result<Vec<u8>> {
    let resolved = directory.join(path).canonicalize()?;
    if !resolved.starts_with(directory) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "Asset {path:?} resolves outside mount {}",
                directory.display()
            ),
        ));
    }
    if !resolved.metadata()?.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Expected a regular file for asset {path:?} in mount {}",
                directory.display()
            ),
        ));
    }

    fs::read(resolved)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::ErrorKind;

    use super::Vfs;
    use crate::test_support::TestDirectory;

    #[test]
    fn rejects_invalid_logical_paths() {
        let vfs = Vfs::new();

        for path in [
            "",
            "/asset",
            "asset/",
            "maps//asset",
            "./asset",
            "maps/../asset",
            "maps\\asset",
            "C:asset",
            "asset\0",
        ] {
            assert_eq!(
                vfs.read(path).unwrap_err().kind(),
                ErrorKind::InvalidInput,
                "logical path {path:?}"
            );
        }
    }

    #[test]
    fn prefers_newest_mount_and_falls_back_when_asset_is_missing() {
        let base = TestDirectory::new();
        let overlay = TestDirectory::new();
        let mut vfs = Vfs::new();

        fs::write(base.path().join("shared.txt"), b"base").unwrap();
        fs::write(base.path().join("base-only.txt"), b"base only").unwrap();
        fs::write(overlay.path().join("shared.txt"), b"overlay").unwrap();
        vfs.mount_directory(base.path()).unwrap();
        vfs.mount_directory(overlay.path()).unwrap();

        assert_eq!(vfs.read("shared.txt").unwrap(), b"overlay");
        assert_eq!(vfs.read("base-only.txt").unwrap(), b"base only");
    }

    #[test]
    fn stops_lookup_when_newest_mount_has_a_directory_at_the_asset_path() {
        let base = TestDirectory::new();
        let overlay = TestDirectory::new();
        let mut vfs = Vfs::new();

        fs::write(base.path().join("asset.txt"), b"base").unwrap();
        fs::create_dir(overlay.path().join("asset.txt")).unwrap();
        vfs.mount_directory(base.path()).unwrap();
        vfs.mount_directory(overlay.path()).unwrap();

        assert_eq!(
            vfs.read("asset.txt").unwrap_err().kind(),
            ErrorKind::InvalidData
        );
    }
}
