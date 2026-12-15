use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use serde_json::Value;

use crate::Result;
use crate::cargo::Cargo;
use crate::cli::BuildOptions;

#[derive(Deserialize)]
pub(crate) struct Metadata {
    packages: Vec<Package>,
    workspace_root: PathBuf,
    target_directory: PathBuf,
    build_directory: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    manifest_path: PathBuf,
    targets: Vec<Target>,
    dependencies: Vec<Dependency>,
    metadata: Value,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    kind: Option<String>,
}

#[derive(Clone, Deserialize, Eq, PartialEq)]
pub(crate) struct Target {
    pub(crate) name: String,
    pub(crate) src_path: PathBuf,
    kind: Vec<String>,
    crate_types: Vec<String>,
}

pub(crate) struct SelectedTarget {
    pub(crate) package_id: String,
    pub(crate) package_name: String,
    pub(crate) target: Target,
}

pub(crate) struct Application {
    /// Manifest selected at invocation, including a virtual workspace manifest.
    pub(crate) manifest: PathBuf,
    pub(crate) launcher: SelectedTarget,
    pub(crate) game_module: SelectedTarget,
    pub(crate) content: PathBuf,
    pub(crate) target_directory: PathBuf,
    pub(crate) build_directory: Option<PathBuf>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
struct PulsarSettings {
    launcher: Option<String>,
    game_package: Option<String>,
    content: Option<PathBuf>,
}

impl Target {
    fn is_kind(&self, kind: &str) -> bool {
        self.kind.iter().any(|entry| entry == kind)
    }

    fn is_game_library(&self) -> bool {
        self.is_kind("cdylib") && self.crate_types.iter().any(|entry| entry == "cdylib")
    }
}

impl SelectedTarget {
    fn new(package: &Package, target: &Target) -> Self {
        Self {
            package_id: package.id.clone(),
            package_name: package.name.clone(),
            target: target.clone(),
        }
    }
}

impl Package {
    fn depends_on(&self, name: &str) -> bool {
        self.dependencies
            .iter()
            .any(|dependency| dependency.kind.is_none() && dependency.name == name)
    }

    fn binary(&self, name: &str) -> Option<&Target> {
        self.targets
            .iter()
            .find(|target| target.is_kind("bin") && target.name == name)
    }

    fn pulsar_settings(&self) -> Option<&Value> {
        self.metadata.get("pulsar")
    }

    fn looks_like_application(&self) -> bool {
        self.pulsar_settings().is_some()
            || (self.depends_on("pulsar-host") && self.binary("launcher").is_some())
    }
}

impl Application {
    pub(crate) fn discover(cargo: &Cargo, options: &BuildOptions) -> Result<Self> {
        let manifest = match &options.manifest_path {
            Some(path) => path.clone(),
            None => cargo.locate_manifest()?,
        };
        let metadata = cargo.metadata(&manifest, options)?;
        let launcher_package = metadata.select_launcher_package(&manifest, options)?;
        let (launcher, game_module, content) = metadata.select_targets(launcher_package)?;
        let content = fs::canonicalize(&content).map_err(|error| {
            io::Error::new(
                error.kind(),
                format!(
                    "Could not resolve content directory {}: {error}",
                    content.display()
                ),
            )
        })?;
        if !fs::metadata(&content)?.is_dir() {
            return Err(io::Error::other(format!(
                "Expected a content directory at {}",
                content.display()
            ))
            .into());
        }

        Ok(Self {
            manifest,
            launcher,
            game_module,
            content,
            target_directory: metadata.target_directory,
            build_directory: metadata.build_directory,
        })
    }
}

impl Metadata {
    fn select_launcher_package(
        &self,
        manifest: &Path,
        options: &BuildOptions,
    ) -> io::Result<&Package> {
        if let Some(name) = options.package.as_deref() {
            return self.package(name);
        }

        let manifest = fs::canonicalize(manifest)?;
        for package in &self.packages {
            if fs::canonicalize(&package.manifest_path)? == manifest {
                return Ok(package);
            }
        }

        if fs::canonicalize(self.workspace_root.join("Cargo.toml"))? != manifest {
            return Err(io::Error::other(format!(
                "No workspace package owns {}",
                manifest.display()
            )));
        }

        let mut candidates = Vec::new();
        for package in &self.packages {
            if package.looks_like_application() {
                self.select_targets(package)?;
                candidates.push(package);
            }
        }

        match candidates.as_slice() {
            [package] => Ok(package),
            [] => Err(io::Error::other(format!(
                "No Pulsar application found in workspace {}. +                 Declare a launcher binary and a Game Module, or select a package with --package",
                self.workspace_root.display()
            ))),
            _ => {
                let mut names: Vec<_> = candidates
                    .iter()
                    .map(|package| package.name.as_str())
                    .collect();
                names.sort_unstable();
                Err(io::Error::other(format!(
                    "Multiple Pulsar applications found. Select one with --package: {}",
                    names.join(", ")
                )))
            }
        }
    }

    fn select_targets(
        &self,
        launcher_package: &Package,
    ) -> io::Result<(SelectedTarget, SelectedTarget, PathBuf)> {
        let config = launcher_package
            .pulsar_settings()
            .map(PulsarSettings::deserialize)
            .transpose()
            .map_err(|error| {
                io::Error::other(format!(
                    "Invalid [package.metadata.pulsar] in {}: {error}",
                    launcher_package.manifest_path.display()
                ))
            })?;
        let uses_conventions = config.is_none();
        let config = config.unwrap_or_default();
        let launcher_name = config.launcher.as_deref().unwrap_or("launcher");
        let launcher = launcher_package.binary(launcher_name).ok_or_else(|| {
            io::Error::other(format!(
                "Package {} has no binary named {launcher_name:?}. +                 Declare the Launcher as a binary and set package.metadata.pulsar.launcher +                 for a nonstandard name",
                launcher_package.name
            ))
        })?;
        let game_package = match config.game_package.as_deref() {
            Some(name) => self.package(name)?,
            None => launcher_package,
        };
        if game_package.id != launcher_package.id && game_package.binary(launcher_name).is_some() {
            return Err(io::Error::other(format!(
                "Both {} and {} declare a binary named {launcher_name:?}. +                 Use a unique name for the Launcher",
                launcher_package.name, game_package.name
            )));
        }
        let game_module = game_package
            .targets
            .iter()
            .find(|target| target.is_game_library() && (!uses_conventions || target.name == "game"))
            .ok_or_else(|| {
                let detail = if uses_conventions {
                    "a library named \"game\" with crate-type = [\"cdylib\"]"
                } else {
                    "a library with crate-type = [\"cdylib\"]"
                };
                io::Error::other(format!(
                    "Game Module package {} must declare {detail}",
                    game_package.name
                ))
            })?;
        require_dependency(launcher_package, "pulsar-host")?;
        require_dependency(game_package, "pulsar-sdk")?;

        let content = config.content.unwrap_or_else(|| PathBuf::from("content"));
        if content.as_os_str().is_empty()
            || content.has_root()
            || matches!(content.components().next(), Some(Component::Prefix(_)))
        {
            return Err(io::Error::other(format!(
                "Content path in {} must be relative to the Launcher manifest",
                launcher_package.manifest_path.display()
            )));
        }
        let package_root = launcher_package.manifest_path.parent().ok_or_else(|| {
            io::Error::other(format!(
                "Manifest {} has no parent directory",
                launcher_package.manifest_path.display()
            ))
        })?;

        Ok((
            SelectedTarget::new(launcher_package, launcher),
            SelectedTarget::new(game_package, game_module),
            package_root.join(content),
        ))
    }

    fn package(&self, name: &str) -> io::Result<&Package> {
        self.packages
            .iter()
            .find(|package| package.name == name)
            .ok_or_else(|| {
                io::Error::other(format!(
                    "Workspace {} has no package named {name:?}",
                    self.workspace_root.display()
                ))
            })
    }
}

fn require_dependency(package: &Package, name: &str) -> io::Result<()> {
    if package.depends_on(name) {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Package {} must declare {name} as a normal Cargo dependency",
            package.name
        )))
    }
}
