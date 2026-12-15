//! Process-wide logging for Launchers and standalone tools.

use std::io::{self, Write};

use log::{Level, LevelFilter, Log, Metadata, Record, SetLoggerError};

static LOGGER: EngineLogger = EngineLogger;

/// Writes subsystem-prefixed log records to standard error.
pub struct EngineLogger;

impl EngineLogger {
    /// Installs the engine logger with the supplied maximum log level.
    ///
    /// Call this before starting the Engine Host or Runtime.
    ///
    /// # Errors
    ///
    /// Returns an error if the process already has a logger.
    pub fn init(level: LevelFilter) -> Result<(), SetLoggerError> {
        log::set_logger(&LOGGER)?;
        log::set_max_level(level);
        Ok(())
    }
}

impl Log for EngineLogger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            let target = record.target();
            let subsystem = target.split_once("::").map_or(target, |(root, _)| root);
            let severity = match record.level() {
                Level::Error => "ERROR: ",
                Level::Warn => "WARNING: ",
                Level::Info => "",
                Level::Debug => "DEBUG: ",
                Level::Trace => "TRACE: ",
            };
            let _ = writeln!(
                io::stderr().lock(),
                "{subsystem}: {severity}{}",
                record.args()
            );
        }
    }

    fn flush(&self) {
        let _ = io::stderr().lock().flush();
    }
}
