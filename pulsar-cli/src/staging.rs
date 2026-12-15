use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cargo::{Artifacts, Platform};

pub(crate) struct Staging {
    directory: PathBuf,
    published: bool,
}

impl Staging {
    pub(crate) fn new(parent: &Path) -> io::Result<Self> {
        fs::create_dir_all(parent)?;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pid = std::process::id();

        for suffix in 0..u32::MAX {
            let directory = parent.join(format!("{timestamp}-{pid}-{suffix}"));
            match fs::create_dir(&directory) {
                Ok(()) => {
                    let staging = Self {
                        directory,
                        published: false,
                    };
                    fs::create_dir(staging.directory.join("pending"))?;
                    return Ok(staging);
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => (),
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::other("Could not allocate a staging directory"))
    }

    pub(crate) fn copy_artifacts(
        &self,
        artifacts: &Artifacts,
        platform: Platform,
    ) -> io::Result<()> {
        let pending = self.directory.join("pending");
        let launcher = pending.join(platform.launcher_filename());
        copy_file(&artifacts.launcher, &launcher)?;
        #[cfg(unix)]
        if platform == Platform::Linux {
            use std::os::unix::fs::PermissionsExt;

            if fs::metadata(&launcher)?.permissions().mode() & 0o111 == 0 {
                return Err(io::Error::other(format!(
                    "Staged Launcher {} has no executable permission bits",
                    launcher.display()
                )));
            }
        }
        let bin = pending.join("bin");
        fs::create_dir(&bin)?;
        copy_file(
            &artifacts.game_module,
            &bin.join(platform.game_module_filename()),
        )
    }

    pub(crate) fn publish(
        mut self,
        source_content: &Path,
        link_content: bool,
    ) -> io::Result<PathBuf> {
        let pending = self.directory.join("pending");
        let content = pending.join("content");
        if !link_content || !try_link_content(source_content, &content)? {
            copy_directory(source_content, &content).map_err(|error| {
                io::Error::new(
                    error.kind(),
                    format!(
                        "Could not copy source content {}: {error}",
                        source_content.display()
                    ),
                )
            })?;
        }

        let application = self.directory.join("application");
        fs::rename(pending, &application)?;
        self.published = true;
        Ok(application)
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.published
            && let Err(error) = fs::remove_dir_all(&self.directory)
            && error.kind() != io::ErrorKind::NotFound
        {
            eprintln!(
                "Could not remove incomplete staging directory {}: {error}",
                self.directory.display()
            );
        }
    }
}

pub(crate) fn lock_artifacts(staging_base: &Path) -> io::Result<File> {
    fs::create_dir_all(staging_base)?;
    let path = staging_base.join("artifacts.lock");
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&path)
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Could not open artifact lock {}: {error}", path.display()),
            )
        })?;
    lock.lock().map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("Could not lock {}: {error}", path.display()),
        )
    })?;
    Ok(lock)
}

/// Resolves existing path components before creating output directories.
pub(crate) fn outside_content(path: &Path, content: &Path) -> io::Result<PathBuf> {
    let mut resolved = PathBuf::new();
    for component in std::path::absolute(path)?.components() {
        match component {
            Component::ParentDir => {
                resolved.pop();
            }
            Component::Normal(name) => {
                resolved.push(name);
                match fs::canonicalize(&resolved) {
                    Ok(path) => resolved = path,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => (),
                    Err(error) => return Err(error),
                }
            }
            _ => resolved.push(component.as_os_str()),
        }
    }
    if resolved.starts_with(content) {
        return Err(io::Error::other(format!(
            "Output directory {} is inside source content {}",
            resolved.display(),
            content.display()
        )));
    }
    Ok(resolved)
}

fn copy_directory(source: &Path, destination: &Path) -> io::Result<()> {
    fs::create_dir(destination)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let path = entry.path();
        let output = destination.join(entry.file_name());
        let metadata = fs::symlink_metadata(&path)?;
        if is_link(&metadata) || !(metadata.is_dir() || metadata.is_file()) {
            return Err(io::Error::other(format!(
                "Cannot copy content entry {}. Use regular files and directories",
                path.display()
            )));
        }
        if metadata.is_dir() {
            copy_directory(&path, &output)?;
        } else {
            copy_file(&path, &output)?;
        }
    }
    Ok(())
}

fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;

        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.is_symlink()
    }
}

fn copy_file(source: &Path, destination: &Path) -> io::Result<()> {
    fs::copy(source, destination).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!(
                "Could not copy {} to {}: {error}",
                source.display(),
                destination.display()
            ),
        )
    })?;
    Ok(())
}

fn try_link_content(source: &Path, destination: &Path) -> io::Result<bool> {
    #[cfg(unix)]
    use std::os::unix::fs::symlink as symlink_dir;
    #[cfg(windows)]
    use std::os::windows::fs::symlink_dir;
    #[cfg(not(any(unix, windows)))]
    fn symlink_dir(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    match symlink_dir(source, destination) {
        Ok(()) => Ok(true),
        Err(error) if symlink_unavailable(&error) => Ok(false),
        Err(error) => Err(io::Error::new(
            error.kind(),
            format!(
                "Could not link {} to {}: {error}",
                destination.display(),
                source.display()
            ),
        )),
    }
}

fn symlink_unavailable(error: &io::Error) -> bool {
    #[cfg(windows)]
    if error.raw_os_error() == Some(1314) {
        // Windows reports ERROR_PRIVILEGE_NOT_HELD when directory links are restricted.
        return true;
    }
    matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::Unsupported
    )
}
