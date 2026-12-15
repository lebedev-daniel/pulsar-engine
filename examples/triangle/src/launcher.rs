use std::error::Error;
use std::io;
use std::path::Path;

use pulsar_host::{StartupConfig, run};

fn main() -> Result<(), Box<dyn Error + Send + Sync>> {
    let application_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .ok_or_else(|| io::Error::other("Could not locate the workspace root for the triangle"))?;

    run(StartupConfig {
        application_root: application_root.to_path_buf(),
        window_title: String::from("Pulsar Engine"),
        window_size: (1280, 720),
    })
}
