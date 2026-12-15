use std::env;
use std::error::Error;
use std::io;
use std::path::{self, Path, PathBuf};
use std::sync::Arc;

use engine_runtime::EngineRuntime;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

type HostError = Box<dyn Error + Send + Sync>;

fn main() -> Result<(), HostError> {
    let application_root = resolve_application_root()?;
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut host = EngineHost {
        application_root,
        application: None,
        error: None,
    };
    event_loop.run_app(&mut host)?;

    if let Some(error) = host.error {
        return Err(error);
    }

    Ok(())
}

fn resolve_application_root() -> io::Result<PathBuf> {
    let Some(value) = env::var_os("PULSAR_APP_ROOT") else {
        return env::current_exe()?
            .parent()
            .map(Path::to_path_buf)
            .ok_or_else(|| io::Error::other("Could not determine the executable directory"));
    };

    if value.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "PULSAR_APP_ROOT must not be empty",
        ));
    }

    let application_root = path::absolute(&value)?;
    let metadata = application_root.metadata().map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("Could not access PULSAR_APP_ROOT at {application_root:?}: {error}"),
        )
    })?;
    if !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::NotADirectory,
            format!("PULSAR_APP_ROOT at {application_root:?} must be a directory"),
        ));
    }

    Ok(application_root)
}

struct EngineHost {
    application_root: PathBuf,
    application: Option<RunningApplication>,
    error: Option<HostError>,
}

struct RunningApplication {
    runtime: EngineRuntime,
    window: Arc<Window>,
    occluded: bool,
}

impl RunningApplication {
    fn start(event_loop: &ActiveEventLoop, application_root: &Path) -> Result<Self, HostError> {
        let attributes = Window::default_attributes()
            .with_title("Pulsar Engine")
            .with_inner_size(LogicalSize::new(1280, 720))
            .with_resizable(true);

        let window = Arc::new(event_loop.create_window(attributes)?);
        let mut runtime = EngineRuntime::new(
            Arc::clone(&window),
            event_loop.owned_display_handle(),
            application_root,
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

        match RunningApplication::start(event_loop, &self.application_root) {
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
