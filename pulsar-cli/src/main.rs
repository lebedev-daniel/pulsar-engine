//! Cargo-integrated build and launch commands for Pulsar Engine applications.

mod cargo;
mod cli;
mod project;
mod staging;

use std::ffi::OsString;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{self, ExitStatus};

use crate::cargo::{Cargo, CompilationTarget};
use crate::cli::{BuildOptions, Cli, Command};
use crate::project::Application;
use crate::staging::Staging;

type Result<T> = std::result::Result<T, Error>;

enum Error {
    Io(io::Error),
    Cargo {
        operation: &'static str,
        status: ExitStatus,
    },
}

enum StagingMode<'a> {
    Build { out_dir: Option<&'a Path> },
    Run { copy_content: bool },
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn main() {
    let result = match Cli::parse_invocation().command {
        Command::Build { options, out_dir } => build(&options, out_dir.as_deref()),
        Command::Run {
            options,
            copy_content,
            game_args,
        } => run(&options, copy_content, &game_args),
    };
    let code = match result {
        Ok(code) => code,
        Err(Error::Io(error)) => {
            eprintln!("error: {error}");
            1
        }
        Err(Error::Cargo { operation, status }) => {
            eprintln!("error: Cargo failed while {operation} ({status})");
            exit_code(status)
        }
    };
    process::exit(code);
}

fn build(options: &BuildOptions, out_dir: Option<&Path>) -> Result<i32> {
    let (application_root, _) = prepare(options, StagingMode::Build { out_dir })?;
    writeln!(io::stdout().lock(), "{}", application_root.display())?;
    Ok(0)
}

fn run(options: &BuildOptions, copy_content: bool, game_args: &[OsString]) -> Result<i32> {
    let (application_root, target) = prepare(options, StagingMode::Run { copy_content })?;
    let launcher = application_root.join(target.platform.launcher_filename());
    let status = process::Command::new(&launcher)
        .current_dir(&application_root)
        .args(game_args)
        .status()
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("Could not run Launcher {}: {error}", launcher.display()),
            )
        })?;
    Ok(exit_code(status))
}

fn prepare(options: &BuildOptions, mode: StagingMode<'_>) -> Result<(PathBuf, CompilationTarget)> {
    let cargo = Cargo::new();
    let application = Application::discover(&cargo, options)?;
    let target = CompilationTarget::resolve(options, matches!(mode, StagingMode::Run { .. }))?;
    let target_directory = staging::outside_content(
        options
            .target_dir
            .as_deref()
            .unwrap_or(&application.target_directory),
        &application.content,
    )?;
    if let Some(build_directory) = &application.build_directory
        && (options.target_dir.is_none() || build_directory != &application.target_directory)
    {
        staging::outside_content(build_directory, &application.content)?;
    }
    let staging_base =
        staging::outside_content(&target_directory.join("pulsar"), &application.content)?;
    let (output, link_content) = match mode {
        StagingMode::Build { out_dir } => {
            let category = if options.release_profile() {
                "dist"
            } else {
                "dev"
            };
            let output = out_dir.map_or_else(|| staging_base.join(category), Path::to_path_buf);
            (output, false)
        }
        StagingMode::Run { copy_content } => (staging_base.join("dev"), !copy_content),
    };
    let output = staging::outside_content(&output, &application.content)?;

    let staging_error = |error: io::Error| {
        io::Error::new(
            error.kind(),
            format!(
                "Could not stage application under {}: {error}",
                output.display()
            ),
        )
    };
    let staging = {
        let _lock = staging::lock_artifacts(&staging_base)?;
        let artifacts = cargo.build(&application, options, &target, &target_directory)?;
        let staging = Staging::new(&output).map_err(staging_error)?;
        staging
            .copy_artifacts(&artifacts, target.platform)
            .map_err(staging_error)?;
        staging
    };

    let application_root = staging
        .publish(&application.content, link_content)
        .map_err(staging_error)?;
    Ok((application_root, target))
}

fn exit_code(status: ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;

        if let Some(signal) = status.signal() {
            return 128 + signal;
        }
    }
    1
}
