//! Native application execution and lifecycle for the Runtime and Game Module.

mod game_module;

use std::error::Error;
use std::mem;
use std::path::PathBuf;
use std::sync::Arc;

use pulsar_runtime::EngineRuntime;
use pulsar_runtime::logging::EngineLogger;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

use self::game_module::GameModule;

type HostError = Box<dyn Error + Send + Sync>;

// Preserve the historical log target for existing filters.
const LOG_TARGET: &str = "engine_host";

/// Application settings supplied by the consuming executable.
pub struct StartupConfig {
    /// Application root containing `content/` and the deployed Game Module in `bin/`.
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
/// Runtime initialization or rendering, and the Game Module lifecycle.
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
    let result = event_loop.run_app(&mut host);
    host.stop_application();
    log::info!(target: LOG_TARGET, "Engine Host stopped");

    if let Some(error) = host.error.take() {
        return Err(error);
    }
    result?;
    Ok(())
}

struct EngineHost {
    config: StartupConfig,
    application: Option<RunningApplication>,
    error: Option<HostError>,
}

struct RunningApplication {
    module: GameModule,
    runtime: EngineRuntime,
    window: Arc<Window>,
    occluded: bool,
}

impl RunningApplication {
    fn new(event_loop: &ActiveEventLoop, config: &StartupConfig) -> Result<Self, HostError> {
        let module = GameModule::load(&config.application_root)?;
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

        Ok(Self {
            module,
            runtime,
            window,
            occluded: false,
        })
    }

    fn redraw(&mut self) -> Result<(), HostError> {
        if self.occluded || self.window.is_minimized() == Some(true) {
            return Ok(());
        }
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(());
        }

        self.module.run_frame(&mut self.runtime)?;
        self.runtime.resize(size.width, size.height);
        let before_present = || self.window.pre_present_notify();
        let rendered = match self.module.frame_draws() {
            Some(draws) => self.runtime.render_frame_with_draws(draws, before_present),
            None => self.runtime.render_frame(before_present),
        };
        self.module.finish_frame(&mut self.runtime);
        rendered?;
        self.window.request_redraw();
        Ok(())
    }
}

impl EngineHost {
    fn start_application(&mut self, event_loop: &ActiveEventLoop) -> Result<(), HostError> {
        let application = RunningApplication::new(event_loop, &self.config)?;
        let application = self.application.insert(application);
        application.module.initialize(&mut application.runtime)?;
        application.window.request_redraw();
        Ok(())
    }

    fn stop_application(&mut self) {
        let Some(mut application) = self.application.take() else {
            return;
        };
        let shutdown = application.module.shutdown(&mut application.runtime);
        if application.module.cleanup_unverified() {
            // Keep the library, services backing storage, and anything in the
            // application the module may still need alive until process exit.
            mem::forget(application);
        }
        if let Err(error) = shutdown {
            if self.error.is_some() {
                log::error!(target: LOG_TARGET, "{error}");
            } else {
                self.error = Some(error);
            }
        }
    }
}

impl Drop for EngineHost {
    fn drop(&mut self) {
        self.stop_application();
    }
}

impl ApplicationHandler for EngineHost {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.application.is_some() || event_loop.exiting() {
            return;
        }

        if let Err(error) = self.start_application(event_loop) {
            self.error = Some(error);
            event_loop.exit();
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.stop_application();
        if self.error.is_some() {
            event_loop.exit();
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.stop_application();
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
            WindowEvent::RedrawRequested => {
                if let Err(error) = application.redraw() {
                    self.error = Some(error);
                    event_loop.exit();
                }
            }
            WindowEvent::CloseRequested | WindowEvent::Destroyed => event_loop.exit(),
            _ => {}
        }
    }
}
