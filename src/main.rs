use std::error::Error;

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalSize};
use winit::error::OsError;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

fn main() -> Result<(), Box<dyn Error>> {
    let event_loop = EventLoop::new()?;
    event_loop.set_control_flow(ControlFlow::Wait);

    let mut host = EngineHost::default();
    event_loop.run_app(&mut host)?;

    if let Some(error) = host.window_error {
        return Err(error.into());
    }

    Ok(())
}

#[derive(Default)]
struct EngineHost {
    window: Option<Window>,
    inner_size: PhysicalSize<u32>,
    window_error: Option<OsError>,
}

impl ApplicationHandler for EngineHost {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() || event_loop.exiting() {
            return;
        }

        let attributes = Window::default_attributes()
            .with_title("Pulsar Engine")
            .with_inner_size(LogicalSize::new(1280, 720))
            .with_resizable(true);

        match event_loop.create_window(attributes) {
            Ok(window) => {
                self.inner_size = window.inner_size();
                self.window = Some(window);
            }
            Err(error) => {
                self.window_error = Some(error);
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        if self.window.as_ref().map(Window::id) != Some(window_id) {
            return;
        }

        match event {
            WindowEvent::Resized(size) => self.inner_size = size,
            WindowEvent::CloseRequested => event_loop.exit(),
            _ => {}
        }
    }
}
