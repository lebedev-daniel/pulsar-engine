//! GPU initialization, drawing, and presentation for a native window.

mod geometry;
mod triangle;

use std::error::Error;
use std::fmt::Debug;
use std::sync::{Arc, mpsc};

pub use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use self::geometry::GeometryStore;
use self::triangle::Triangle;

type RenderError = Box<dyn Error + Send + Sync>;

// Preserve the historical log target for existing filters.
const LOG_TARGET: &str = "engine_renderer";

const BACKGROUND: wgpu::Color = wgpu::Color {
    r: 0.025,
    g: 0.04,
    b: 0.07,
    a: 1.0,
};

/// Owns the graphics resources for a single window.
pub struct Renderer {
    surface: Option<wgpu::Surface<'static>>,
    gpu: Gpu,
    instance: wgpu::Instance,
    // Keep a provider for recreation after the previous surface is dropped.
    window: Arc<dyn HasWindowHandle + Send + Sync>,
    triangle_source: String,
    size: (u32, u32),
    configured_size: Option<(u32, u32)>,
}

impl Renderer {
    /// Loads the triangle shader by logical path and retains its WGSL for device recovery.
    ///
    /// The display must be the same connection that created the window.
    pub fn new(
        window: Arc<impl HasWindowHandle + Send + Sync + 'static>,
        display: impl HasDisplayHandle + Debug + Send + Sync + 'static,
        load_shader: impl FnOnce(&str) -> Result<String, RenderError>,
    ) -> Result<Self, RenderError> {
        let triangle_source = load_shader("shaders/triangle.wgsl")?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(display),
        ));
        let surface = instance.create_surface(wgpu::SurfaceTarget::from_window_without_display(
            Arc::clone(&window),
        ))?;
        let gpu = Gpu::new(&instance, &surface, &triangle_source)?;

        Ok(Self {
            surface: Some(surface),
            gpu,
            instance,
            window,
            triangle_source,
            size: (0, 0),
            configured_size: None,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let size = (width, height);
        if self.size != size {
            self.size = size;
            self.configured_size = None;
        }
    }

    pub fn render_frame(&mut self, mut before_present: impl FnMut()) -> Result<(), RenderError> {
        if self.size.0 == 0 || self.size.1 == 0 {
            return Ok(());
        }

        // An event-driven host may not get another redraw after a transient failure.
        // Try once more without starting a redraw loop.
        for attempt in 0..2 {
            let frame = self.draw_frame(&mut before_present);
            let device_lost = self.gpu.device_lost.try_recv().ok();
            let surface_lost = matches!(frame, Ok(Frame::SurfaceLost));

            if let Some(reason) = device_lost.as_deref() {
                if attempt == 1 {
                    return Err(
                        format!("Graphics device lost while retrying the frame: {reason}").into(),
                    );
                }
                log::warn!(target: LOG_TARGET, "Graphics device lost ({reason}). Attempting recovery");
            }
            if device_lost.is_none() {
                match frame? {
                    Frame::Finished => return Ok(()),
                    Frame::Retry => continue,
                    Frame::SurfaceLost => {}
                }
            }

            if surface_lost {
                log::warn!(target: LOG_TARGET, "Rendering surface lost. Recreating the surface");
                self.recreate_surface()?;
            }
            let surface = self
                .surface
                .as_ref()
                .ok_or("Rendering surface is unavailable")?;
            if device_lost.is_some() || !self.gpu.adapter.is_surface_supported(surface) {
                self.gpu = Gpu::new(&self.instance, surface, &self.triangle_source)?;
                self.configured_size = None;
            }
        }

        Ok(())
    }

    fn recreate_surface(&mut self) -> Result<(), RenderError> {
        self.configured_size = None;
        // Release the previous swapchain before attaching another to the same window.
        drop(self.surface.take());
        self.surface = Some(self.instance.create_surface(
            wgpu::SurfaceTarget::from_window_without_display(Arc::clone(&self.window)),
        )?);
        Ok(())
    }

    fn draw_frame(&mut self, before_present: impl FnOnce()) -> Result<Frame, RenderError> {
        let surface = self
            .surface
            .as_ref()
            .ok_or("Rendering surface is unavailable")?;
        self.gpu.device.poll(wgpu::PollType::Poll)?;
        self.gpu.check_error()?;
        self.gpu.geometry.collect_completed();
        if self.configured_size != Some(self.size) {
            let config = surface
                .get_default_config(&self.gpu.adapter, self.size.0, self.size.1)
                .ok_or("The graphics adapter cannot present to this surface")?;
            surface.configure(&self.gpu.device, &config);
            self.gpu.check_error()?;
            self.configured_size = Some(self.size);
        }

        let (texture, suboptimal) = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(texture) => (texture, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(texture) => (texture, true),
            wgpu::CurrentSurfaceTexture::Timeout => return Ok(Frame::Retry),
            wgpu::CurrentSurfaceTexture::Occluded => return Ok(Frame::Finished),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.configured_size = None;
                return Ok(Frame::Retry);
            }
            wgpu::CurrentSurfaceTexture::Lost => return Ok(Frame::SurfaceLost),
            wgpu::CurrentSurfaceTexture::Validation => {
                self.gpu.check_error()?;
                return Err("Surface texture acquisition failed validation".into());
            }
        };

        let view = texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Frame commands"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Forward pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(BACKGROUND),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            self.gpu.triangle.draw(
                &self.gpu.device,
                texture.texture.format(),
                &self.gpu.geometry,
                &mut pass,
            )?;
        }
        if self.gpu.queue.submit([encoder.finish()]).is_some() {
            self.gpu.geometry.on_submitted(&self.gpu.queue);
        }
        self.gpu.check_error()?;
        before_present();
        self.gpu.queue.present(texture);
        self.gpu.check_error()?;

        if suboptimal {
            self.configured_size = None;
        }
        Ok(Frame::Finished)
    }
}

enum Frame {
    Finished,
    Retry,
    SurfaceLost,
}

struct Gpu {
    triangle: Triangle,
    geometry: GeometryStore,
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    device_lost: mpsc::Receiver<String>,
    errors: mpsc::Receiver<wgpu::Error>,
}

impl Gpu {
    fn new(
        instance: &wgpu::Instance,
        surface: &wgpu::Surface<'_>,
        triangle_source: &str,
    ) -> Result<Self, RenderError> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(surface),
            ..Default::default()
        }))?;
        if log::log_enabled!(target: LOG_TARGET, log::Level::Info) {
            let info = adapter.get_info();
            log::info!(
                target: LOG_TARGET,
                "Selected graphics adapter {} ({:?})",
                info.name,
                info.backend
            );
        }
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                label: Some("Pulsar graphics device"),
                required_limits:
                    wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
                ..Default::default()
            }))?;

        let (report_device_loss, device_lost) = mpsc::channel();
        device.set_device_lost_callback(move |reason, message| {
            let _ = report_device_loss.send(format!("{reason:?}: {message}"));
        });
        let (report_error, errors) = mpsc::channel();
        device.on_uncaptured_error(Arc::new(move |error| {
            let _ = report_error.send(error);
        }));

        let mut geometry = GeometryStore::new(&device)?;
        let triangle = Triangle::new(&device, &queue, &mut geometry, triangle_source)?;
        Ok(Self {
            triangle,
            geometry,
            adapter,
            device,
            queue,
            device_lost,
            errors,
        })
    }

    fn check_error(&self) -> Result<(), RenderError> {
        match self.errors.try_recv() {
            Ok(error) => Err(error.into()),
            Err(_) => Ok(()),
        }
    }
}
