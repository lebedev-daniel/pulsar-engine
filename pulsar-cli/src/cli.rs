use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "cargo pulsar",
    bin_name = "cargo pulsar",
    version,
    about = "Build and run Pulsar Engine applications"
)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Subcommand)]
pub(crate) enum Command {
    /// Build and stage the application.
    Build {
        #[command(flatten)]
        options: BuildOptions,
        /// Parent directory for the staged build.
        #[arg(long, value_name = "PATH")]
        out_dir: Option<PathBuf>,
    },
    /// Build, stage, and run the application on this host.
    Run {
        #[command(flatten)]
        options: BuildOptions,
        /// Copy content even when directory symlinks are available.
        #[arg(long)]
        copy_content: bool,
        /// Arguments passed to the Launcher after --.
        #[arg(last = true, value_name = "GAME_ARGS")]
        game_args: Vec<OsString>,
    },
}

#[derive(Args)]
pub(crate) struct BuildOptions {
    /// Cargo manifest for the application package or workspace.
    #[arg(long, value_name = "PATH")]
    pub(crate) manifest_path: Option<PathBuf>,
    /// Exact name of the Launcher package within the workspace.
    #[arg(short, long, value_name = "NAME")]
    pub(crate) package: Option<String>,
    /// Build with Cargo's release profile.
    #[arg(short, long, conflicts_with = "profile")]
    pub(crate) release: bool,
    /// Build with the named Cargo profile.
    #[arg(long, value_name = "NAME")]
    pub(crate) profile: Option<String>,
    /// Compile for a single built-in Rust target.
    #[arg(long, value_name = "TRIPLE")]
    pub(crate) target: Option<String>,
    /// Override Cargo's target directory.
    #[arg(long, value_name = "PATH")]
    pub(crate) target_dir: Option<PathBuf>,
    /// Enable Cargo features. Can be specified more than once.
    #[arg(short = 'F', long, value_name = "FEATURES")]
    pub(crate) features: Vec<String>,
    /// Enable all Cargo features.
    #[arg(long)]
    pub(crate) all_features: bool,
    /// Disable Cargo's default features.
    #[arg(long)]
    pub(crate) no_default_features: bool,
    /// Require the Cargo.lock file to be current.
    #[arg(long)]
    pub(crate) locked: bool,
    /// Prevent Cargo from accessing the network.
    #[arg(long)]
    pub(crate) offline: bool,
    /// Require a current Cargo.lock file and prevent network access.
    #[arg(long)]
    pub(crate) frozen: bool,
}

impl Cli {
    pub(crate) fn parse_invocation() -> Self {
        let mut args = std::env::args_os().peekable();
        let executable = args.next();
        if args.peek().is_some_and(|argument| argument == "pulsar") {
            args.next();
        }
        Self::parse_from(executable.into_iter().chain(args))
    }
}

impl BuildOptions {
    pub(crate) fn release_profile(&self) -> bool {
        self.release || self.profile.as_deref() == Some("release")
    }
}
