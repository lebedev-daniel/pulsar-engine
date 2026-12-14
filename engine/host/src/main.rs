use std::error::Error;
use std::sync::Arc;

use engine_runtime::EngineRuntime;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

type HostError = Box<dyn Error + Send + Sync>;

fn main() -> Result<(), HostError> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut host = EngineHost::default();
    event_loop.run_app(&mut host)?;

    if let Some(error) = host.error {
        return Err(error);
    }

    Ok(())
}

#[derive(Default)]
struct EngineHost {
    application: Option<RunningApplication>,
    error: Option<HostError>,
}

struct RunningApplication {
    runtime: EngineRuntime,
    window: Arc<Window>,
    occluded: bool,
}

impl RunningApplication {
    fn start(event_loop: &ActiveEventLoop) -> Result<Self, HostError> {
        let attributes = Window::default_attributes()
            .with_title("Pulsar Engine")
            .with_inner_size(LogicalSize::new(1280, 720))
            .with_resizable(true);

        let window = Arc::new(event_loop.create_window(attributes)?);
        let mut runtime =
            EngineRuntime::new(Arc::clone(&window), event_loop.owned_display_handle())?;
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

        match RunningApplication::start(event_loop) {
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
