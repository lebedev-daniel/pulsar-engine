//! Native application execution and window lifecycle for the Engine Runtime.

use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use pulsar_runtime::EngineRuntime;
use pulsar_runtime::logging::EngineLogger;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

type HostError = Box<dyn Error + Send + Sync>;

// Preserve the historical log target for existing filters.
const LOG_TARGET: &str = "engine_host";

/// Application settings supplied by the consuming executable.
pub struct StartupConfig {
    /// Resolved application root. The Runtime mounts its `content` directory.
    pub application_root: PathBuf,
    /// Title of the application window.
    pub window_title: String,
    /// Initial window width and height in logical pixels.
    pub window_size: (u32, u32),
}

/// Runs the application on the calling thread until the event loop exits.
///
/// Call this function on the application's main thread. The Host installs
/// the Runtime's logger at `Info` if the process has no registered logger.
///
/// # Errors
///
/// Returns errors from event loop creation or execution, window creation,
/// Runtime initialization, or rendering.
pub fn run(config: StartupConfig) -> Result<(), Box<dyn Error + Send + Sync>> {
    // Keep the logger and filter if the application has already registered one.
    let _ = EngineLogger::init(log::LevelFilter::Info);
    log::info!(target: LOG_TARGET, "Starting Engine Host");
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut host = EngineHost {
        config,
        application: None,
        error: None,
    };
    event_loop.run_app(&mut host)?;
    log::info!(target: LOG_TARGET, "Engine Host stopped");

    if let Some(error) = host.error {
        return Err(error);
    }

    Ok(())
}

struct EngineHost {
    config: StartupConfig,
    application: Option<RunningApplication>,
    error: Option<HostError>,
}

struct RunningApplication {
    runtime: EngineRuntime,
    window: Arc<Window>,
    occluded: bool,
}

impl RunningApplication {
    fn start(event_loop: &ActiveEventLoop, config: &StartupConfig) -> Result<Self, HostError> {
        let (width, height) = config.window_size;
        let attributes = Window::default_attributes()
            .with_title(config.window_title.as_str())
            .with_inner_size(LogicalSize::new(width, height))
            .with_resizable(true);

        let window = Arc::new(event_loop.create_window(attributes)?);
        let mut runtime = EngineRuntime::new(
            Arc::clone(&window),
            event_loop.owned_display_handle(),
            &config.application_root,
        )?;
        let size = window.inner_size();
        runtime.resize(size.width, size.height);
        window.request_redraw();

        Ok(Self {
            runtime,
            window,
            occluded: false,
        })
    }
}

impl ApplicationHandler for EngineHost {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.application.is_some() || event_loop.exiting() {
            return;
        }

        match RunningApplication::start(event_loop, &self.config) {
            Ok(application) => self.application = Some(application),
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn suspended(&mut self, _event_loop: &ActiveEventLoop) {
        self.application = None;
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.application = None;
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(application) = self.application.as_mut() else {
            return;
        };
        let window = &application.window;
        if window.id() != window_id || event_loop.exiting() {
            return;
        }

        match event {
            WindowEvent::Resized(size) => {
                application.runtime.resize(size.width, size.height);
                if size.width > 0 && size.height > 0 {
                    window.request_redraw();
                }
            }
            WindowEvent::Occluded(occluded) => {
                application.occluded = occluded;
                if !occluded {
                    window.request_redraw();
                }
            }
            WindowEvent::RedrawRequested
                if !application.occluded && window.is_minimized() != Some(true) =>
            {
                let size = window.inner_size();
                application.runtime.resize(size.width, size.height);
                if let Err(error) = application
                    .runtime
                    .render_frame(|| window.pre_present_notify())
                {
                    self.error = Some(error);
                    event_loop.exit();
                }
            }
            WindowEvent::CloseRequested | WindowEvent::Destroyed => event_loop.exit(),
            _ => {}
        }
    }
}
