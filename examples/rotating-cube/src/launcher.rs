use std::error::Error;
use std::io;

use pulsar_host::{StartupConfig, run};

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let executable = std::env::current_exe()?;
    let application_root = executable
        .parent()
        .ok_or_else(|| io::Error::other("Could not locate the Rotating Cube Launcher directory"))?;

    run(StartupConfig {
        application_root: application_root.to_path_buf(),
        window_title: String::from("Pulsar Engine — Rotating Cube"),
        window_size: (1280, 720),
    })
}
