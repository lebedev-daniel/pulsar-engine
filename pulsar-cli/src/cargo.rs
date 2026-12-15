use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use cargo_config2::{Config, cfg};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::cli::BuildOptions;
use crate::project::{Application, Metadata, SelectedTarget, Target};
use crate::{Error, Result};

pub(crate) struct Cargo {
    executable: OsString,
}

pub(crate) struct CompilationTarget {
    pub(crate) triple: String,
    pub(crate) platform: Platform,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Platform {
    Linux,
    Windows,
}

pub(crate) struct Artifacts {
    pub(crate) launcher: PathBuf,
    pub(crate) game_module: PathBuf,
}

#[derive(Deserialize)]
struct LocatedProject {
    root: PathBuf,
}

#[derive(Deserialize)]
struct CompilerArtifact {
    package_id: String,
    target: Target,
    profile: ArtifactProfile,
    filenames: Vec<PathBuf>,
    executable: Option<PathBuf>,
}

#[derive(Deserialize)]
struct ArtifactProfile {
    test: bool,
}

impl Cargo {
    pub(crate) fn new() -> Self {
        Self {
            executable: std::env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo")),
        }
    }

    pub(crate) fn locate_manifest(&self) -> Result<PathBuf> {
        let project: LocatedProject = capture_json(
            Command::new(&self.executable).args(["locate-project", "--message-format", "json"]),
            "locating a Cargo project",
        )?;
        Ok(project.root)
    }

    pub(crate) fn metadata(&self, manifest: &Path, options: &BuildOptions) -> Result<Metadata> {
        let mut command = Command::new(&self.executable);
        command
            .args([
                "metadata",
                "--format-version",
                "1",
                "--no-deps",
                "--manifest-path",
            ])
            .arg(manifest);
        add_manifest_options(&mut command, options);
        capture_json(&mut command, "reading Cargo workspace metadata")
    }

    pub(crate) fn build(
        &self,
        application: &Application,
        options: &BuildOptions,
        target: &CompilationTarget,
        target_directory: &Path,
    ) -> Result<Artifacts> {
        let mut command = Command::new(&self.executable);
        command
            .args([
                "build",
                "--message-format=json-render-diagnostics",
                "--manifest-path",
            ])
            .arg(&application.manifest)
            .arg("--package")
            .arg(&application.launcher.package_name);
        if application.game_module.package_id != application.launcher.package_id {
            command
                .arg("--package")
                .arg(&application.game_module.package_name);
        }
        command
            .args(["--lib", "--bin"])
            .arg(&application.launcher.target.name)
            .arg("--target")
            .arg(&target.triple)
            .arg("--target-dir")
            .arg(target_directory);
        add_manifest_options(&mut command, options);
        add_build_options(&mut command, options);

        let operation = "building the Launcher and Game Module";
        let mut child = command.stdout(Stdio::piped()).spawn().map_err(|error| {
            io::Error::other(format!("Could not start Cargo while {operation}: {error}"))
        })?;
        let stdout = child.stdout.take().expect("Cargo stdout was piped");
        let messages = read_build_output(BufReader::new(stdout));
        check_status(child.wait()?, operation)?;
        Artifacts::collect(&messages?, application, target.platform).map_err(Error::from)
    }
}

impl CompilationTarget {
    pub(crate) fn resolve(options: &BuildOptions, run: bool) -> io::Result<Self> {
        let config = Config::load().map_err(|error| {
            io::Error::other(format!(
                "Could not read Cargo target configuration: {error}"
            ))
        })?;
        let target_error = |error| {
            io::Error::other(format!(
                "Could not determine the Rust compilation target: {error}"
            ))
        };
        let host = config.host_triple().map_err(target_error)?;
        let targets = config
            .build_target_for_cli(options.target.as_deref())
            .map_err(target_error)?;
        let triple = match targets.as_slice() {
            [] => host,
            [target] if target == "host-tuple" => host,
            [target] => target,
            _ => {
                return Err(io::Error::other(format!(
                    "Expected one Rust target, found {}. Select one with --target",
                    targets.join(", ")
                )));
            }
        };
        if triple.ends_with(".json") || triple.contains(['/', '\\']) {
            return Err(io::Error::other(format!(
                "Custom target specification {triple:?} is unsupported. +                 Choose a built-in Windows or Linux target"
            )));
        }
        if run && triple != host {
            return Err(io::Error::other(format!(
                "Cannot run target {triple} on host {host}. +                 Use --target host-tuple to run locally or use cargo pulsar build"
            )));
        }

        if triple != host {
            require_builtin_target(&config, triple)?;
        }
        let target_os = config
            .cfg::<cfg::TargetOs, _>(triple)
            .map_err(target_error)?;
        let platform = if target_os == "linux" {
            Platform::Linux
        } else if target_os == "windows" {
            Platform::Windows
        } else {
            return Err(io::Error::other(format!(
                "Target {triple} is unsupported. Choose a Windows or Linux target"
            )));
        };
        if cfg!(windows) && platform == Platform::Linux {
            return Err(io::Error::other(
                "Stage Linux applications on a Linux host to preserve Launcher executable permissions",
            ));
        }
        Ok(Self {
            triple: triple.to_owned(),
            platform,
        })
    }
}

impl Platform {
    pub(crate) fn launcher_filename(self) -> &'static str {
        match self {
            Self::Linux => "launcher",
            Self::Windows => "launcher.exe",
        }
    }

    pub(crate) fn game_module_filename(self) -> &'static str {
        match self {
            Self::Linux => "game.so",
            Self::Windows => "game.dll",
        }
    }

    fn game_module_extension(self) -> &'static str {
        match self {
            Self::Linux => "so",
            Self::Windows => "dll",
        }
    }
}

impl Artifacts {
    fn collect(
        messages: &[CompilerArtifact],
        application: &Application,
        platform: Platform,
    ) -> io::Result<Self> {
        let launcher = select_artifact(messages, &application.launcher, |message| {
            message.executable.iter()
        })?;
        let game_module = select_artifact(messages, &application.game_module, |message| {
            message.filenames.iter().filter(|path| {
                path.extension()
                    .is_some_and(|ext| ext == platform.game_module_extension())
            })
        })?;
        Ok(Self {
            launcher,
            game_module,
        })
    }
}

impl CompilerArtifact {
    fn matches(&self, selected: &SelectedTarget) -> bool {
        self.package_id == selected.package_id
            && self.target == selected.target
            && !self.profile.test
    }

    fn reports(&self, path: &Path) -> bool {
        self.executable.as_deref() == Some(path)
            || self.filenames.iter().any(|filename| filename == path)
    }
}

fn select_artifact<'a, I: Iterator<Item = &'a PathBuf>>(
    messages: &'a [CompilerArtifact],
    selected: &SelectedTarget,
    candidates: impl Fn(&'a CompilerArtifact) -> I,
) -> io::Result<PathBuf> {
    let paths: BTreeSet<_> = messages
        .iter()
        .filter(|message| message.matches(selected))
        .flat_map(candidates)
        .collect();
    let path = match paths.len() {
        0 => {
            return Err(io::Error::other(format!(
                "Cargo reported no build artifact for {}:{}",
                selected.package_name, selected.target.name
            )));
        }
        1 => paths.into_iter().next().expect("one artifact path"),
        _ => {
            let paths: Vec<_> = paths
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            return Err(io::Error::other(format!(
                "Cargo reported multiple artifacts for {}:{}: {}",
                selected.package_name,
                selected.target.name,
                paths.join(", ")
            )));
        }
    };
    if let Some(other) = messages
        .iter()
        .find(|message| !message.matches(selected) && message.reports(path))
    {
        return Err(io::Error::other(format!(
            "Cargo output {} is shared by {}:{} and {}:{}",
            path.display(),
            selected.package_name,
            selected.target.name,
            other.package_id,
            other.target.name
        )));
    }
    let metadata = std::fs::metadata(path).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("Could not read Cargo artifact {}: {error}", path.display()),
        )
    })?;
    if !metadata.is_file() {
        return Err(io::Error::other(format!(
            "Cargo artifact {} is not a regular file",
            path.display()
        )));
    }
    Ok(path.clone())
}

fn require_builtin_target(config: &Config, triple: &str) -> io::Result<()> {
    let compiler = config.rustc();
    let output = Command::new(&compiler.path)
        .args(&compiler.args)
        .args(["--print", "target-list"])
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| {
            io::Error::other(format!("Could not query Rust compiler targets: {error}"))
        })?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "Could not query Rust compiler targets ({})",
            output.status
        )));
    }
    let targets = String::from_utf8_lossy(&output.stdout);
    if targets.lines().any(|target| target == triple) {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "Target {triple:?} is not a built-in Rust target. Choose a built-in Windows or Linux target"
        )))
    }
}

fn add_build_options(command: &mut Command, options: &BuildOptions) {
    if options.release {
        command.arg("--release");
    }
    if let Some(profile) = &options.profile {
        command.arg("--profile").arg(profile);
    }
    for features in &options.features {
        command.arg("--features").arg(features);
    }
    if options.all_features {
        command.arg("--all-features");
    }
    if options.no_default_features {
        command.arg("--no-default-features");
    }
}

fn add_manifest_options(command: &mut Command, options: &BuildOptions) {
    if options.locked {
        command.arg("--locked");
    }
    if options.offline {
        command.arg("--offline");
    }
    if options.frozen {
        command.arg("--frozen");
    }
}

fn capture_json<T: DeserializeOwned>(command: &mut Command, operation: &'static str) -> Result<T> {
    let output = command.stderr(Stdio::inherit()).output().map_err(|error| {
        io::Error::other(format!("Could not start Cargo while {operation}: {error}"))
    })?;
    check_status(output.status, operation)?;
    serde_json::from_slice(&output.stdout).map_err(|error| {
        io::Error::other(format!("Invalid Cargo JSON while {operation}: {error}")).into()
    })
}

fn check_status(status: ExitStatus, operation: &'static str) -> Result<()> {
    if status.success() {
        Ok(())
    } else {
        Err(Error::Cargo { operation, status })
    }
}

fn read_build_output(mut output: impl BufRead) -> io::Result<Vec<CompilerArtifact>> {
    let mut artifacts = Vec::new();
    let mut line = Vec::new();
    // Keep draining Cargo's pipe if an artifact is malformed, so Cargo can exit
    // normally and its exit status and remaining diagnostics can be reported.
    let mut artifact_error = None;
    while output.read_until(b'\n', &mut line)? != 0 {
        let message = if line.starts_with(b"{") {
            serde_json::from_slice::<Value>(&line).ok()
        } else {
            None
        };
        if let Some(message) = message {
            match message["reason"].as_str() {
                Some("compiler-artifact") => match CompilerArtifact::deserialize(message) {
                    Ok(artifact) => artifacts.push(artifact),
                    Err(error) => {
                        artifact_error.get_or_insert(error);
                    }
                },
                Some("compiler-message") => {
                    if let Some(rendered) = message["message"]["rendered"].as_str() {
                        let _ = io::stderr().write_all(rendered.as_bytes());
                    }
                }
                _ => (),
            }
        } else {
            let _ = io::stderr().write_all(&line);
        }
        line.clear();
    }
    if let Some(error) = artifact_error {
        return Err(io::Error::other(format!(
            "Invalid Cargo artifact message: {error}"
        )));
    }
    Ok(artifacts)
}
