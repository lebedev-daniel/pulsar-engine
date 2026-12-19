//! GPU initialization, drawing, and presentation for a native window.

mod geometry;
mod mesh;
mod mesh_pipeline;
mod view;

use std::error::Error;
use std::fmt::Debug;
use std::sync::{Arc, mpsc};

pub use glam::{Mat4, Quat, Vec3};
pub use pulsar_api::view::{Projection, RenderView};
pub use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use self::geometry::GeometryStore;
use self::mesh::Meshes;
pub use self::mesh::{DrawCommand, GeometryVertex, MeshHandle};
use self::mesh_pipeline::MeshPipeline;

type RenderError = Box<dyn Error + Send + Sync>;

// Preserve the historical log target for existing filters.
const LOG_TARGET: &str = "engine_renderer";

const BACKGROUND: wgpu::Color = wgpu::Color {
    r: 0.025,
    g: 0.04,
    b: 0.07,
    a: 1.0,
};
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Owns the graphics resources for a single window.
pub struct Renderer {
    surface: Option<wgpu::Surface<'static>>,
    gpu: Gpu,
    gpu_needs_rebuild: bool,
    instance: wgpu::Instance,
    // Keep a provider for recreation after the previous surface is dropped.
    window: Arc<dyn HasWindowHandle + Send + Sync>,
    mesh_shader_source: String,
    meshes: Meshes,
    size: (u32, u32),
    configured_size: Option<(u32, u32)>,
}

impl Renderer {
    /// Loads the mesh shader by logical path and retains its WGSL for device recovery.
    ///
    /// The display must be the same connection that created the window.
    pub fn new(
        window: Arc<impl HasWindowHandle + Send + Sync + 'static>,
        display: impl HasDisplayHandle + Debug + Send + Sync + 'static,
        load_shader: impl FnOnce(&str) -> Result<String, RenderError>,
    ) -> Result<Self, RenderError> {
        let mesh_shader_source = load_shader("shaders/triangle.wgsl")?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_with_display_handle(
            Box::new(display),
        ));
        let surface = instance.create_surface(wgpu::SurfaceTarget::from_window_without_display(
            Arc::clone(&window),
        ))?;
        let gpu = Gpu::new(&instance, &surface, &mesh_shader_source)?;

        Ok(Self {
            surface: Some(surface),
            gpu,
            gpu_needs_rebuild: false,
            instance,
            window,
            mesh_shader_source,
            meshes: Meshes::new()?,
            size: (0, 0),
            configured_size: None,
        })
    }

    /// Uploads an indexed triangle mesh and retains its geometry for device recovery.
    ///
    /// Vertices must have finite positions and colors. Indices must identify
    /// existing vertices and describe one or more complete triangles.
    pub fn create_mesh(
        &mut self,
        vertices: &[GeometryVertex],
        indices: &[u32],
    ) -> Result<MeshHandle, RenderError> {
        self.meshes.create(&mut self.gpu, vertices, indices)
    }

    /// Releases a mesh between frames and invalidates every copy of its handle.
    ///
    /// Returns whether the handle identified a live mesh in this Renderer.
    /// Its GPU regions become reusable after previously submitted work completes.
    pub fn release_mesh(&mut self, handle: MeshHandle) -> bool {
        self.meshes.release(&mut self.gpu, handle)
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        let size = (width, height);
        if self.size != size {
            self.size = size;
            self.configured_size = None;
        }
    }

    /// Presents a frame and notifies the caller immediately before presentation.
    ///
    /// With a valid view, draws use finite mesh-local-to-world model matrices.
    /// An absent or invalid view skips scene draws and presents a cleared surface.
    /// An invalid view also produces a diagnostic.
    pub fn render_frame(
        &mut self,
        view: Option<&RenderView>,
        draws: &[DrawCommand],
        mut before_present: impl FnMut(),
    ) -> Result<(), RenderError> {
        if self.size.0 == 0 || self.size.1 == 0 {
            return Ok(());
        }

        if self.surface.is_none() {
            self.recreate_surface()?;
        }
        self.recover_gpu()?;

        // An event-driven host may not get another redraw after a transient failure.
        // Try once more without starting a redraw loop.
        for attempt in 0..2 {
            let frame = self.draw_frame(view, draws, &mut before_present);
            let device_lost = self.gpu.device_lost.try_recv().ok();
            let surface_lost = matches!(frame, Ok(Frame::SurfaceLost));

            if let Some(reason) = device_lost.as_deref() {
                self.gpu_needs_rebuild = true;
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
            self.recover_gpu()?;
        }

        Ok(())
    }

    fn validate_draws(&self, draws: &[DrawCommand]) -> Result<(), RenderError> {
        for draw in draws {
            self.meshes
                .allocation(draw.mesh)
                .ok_or("Draw references an invalid mesh handle")?;
            if !draw.model.is_finite() {
                return Err("Draw model matrix must be finite".into());
            }
        }
        Ok(())
    }

    fn recreate_surface(&mut self) -> Result<(), RenderError> {
        self.configured_size = None;
        // Release the previous swapchain before attaching another to the same window.
        drop(self.surface.take());
        let surface =
            self.instance
                .create_surface(wgpu::SurfaceTarget::from_window_without_display(
                    Arc::clone(&self.window),
                ))?;
        self.gpu_needs_rebuild |= !self.gpu.adapter.is_surface_supported(&surface);
        self.surface = Some(surface);
        Ok(())
    }

    fn recover_gpu(&mut self) -> Result<(), RenderError> {
        if !self.gpu_needs_rebuild {
            return Ok(());
        }
        let surface = self
            .surface
            .as_ref()
            .ok_or("Rendering surface is unavailable")?;
        let mut gpu = Gpu::new(&self.instance, surface, &self.mesh_shader_source)?;
        self.meshes.restore(&mut gpu)?;
        self.gpu = gpu;
        self.gpu_needs_rebuild = false;
        self.configured_size = None;
        Ok(())
    }

    fn draw_frame(
        &mut self,
        render_view: Option<&RenderView>,
        draws: &[DrawCommand],
        before_present: impl FnOnce(),
    ) -> Result<Frame, RenderError> {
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
        let viewport = texture.texture.size();
        let mesh_pipeline = if let Some(render_view) = render_view {
            match view::view_projection(render_view, viewport.width, viewport.height) {
                Ok(view_projection) if !draws.is_empty() => {
                    self.validate_draws(draws)?;
                    Some(self.gpu.mesh_pipeline.prepare(
                        &self.gpu.device,
                        &self.gpu.queue,
                        texture.texture.format(),
                        draws,
                        view_projection,
                    )?)
                }
                Ok(_) => None,
                Err(reason) => {
                    log::warn!(target: LOG_TARGET, "Skipping scene rendering for an invalid RenderView ({reason})");
                    None
                }
            }
        } else {
            None
        };
        let depth_stencil_attachment = if mesh_pipeline.is_some() {
            let depth_view = match &mut self.gpu.depth_view {
                Some(view) if view.texture().size() == viewport => view,
                slot => slot.insert(gpu_operation(&self.gpu.device, || {
                    self.gpu
                        .device
                        .create_texture(&wgpu::TextureDescriptor {
                            label: Some("Forward pass depth buffer"),
                            size: viewport,
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format: DEPTH_FORMAT,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                            view_formats: &[],
                            texture_binding_view_dimension: None,
                        })
                        .create_view(&wgpu::TextureViewDescriptor::default())
                })?),
            };
            Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            })
        } else {
            None
        };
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
                depth_stencil_attachment,
                ..Default::default()
            });
            if let Some(mesh_pipeline) = mesh_pipeline {
                pass.set_pipeline(mesh_pipeline.pipeline);
                pass.set_bind_group(0, mesh_pipeline.view_bind_group, &[]);
                pass.set_vertex_buffer(1, mesh_pipeline.models.slice(..));
                for (instance, draw) in (0..).zip(draws) {
                    let mesh = self
                        .meshes
                        .allocation(draw.mesh)
                        .and_then(|allocation| self.gpu.geometry.resolve(allocation))
                        .ok_or("Draw mesh has no current geometry allocation")?;
                    pass.set_vertex_buffer(0, mesh.vertices);
                    pass.set_index_buffer(mesh.indices, mesh.index_format);
                    pass.draw_indexed(0..mesh.index_count, 0, instance..instance + 1);
                }
            }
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
    mesh_pipeline: MeshPipeline,
    depth_view: Option<wgpu::TextureView>,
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
        mesh_shader_source: &str,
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

        let geometry = GeometryStore::new(&device)?;
        let mesh_pipeline = MeshPipeline::new(&device, mesh_shader_source)?;
        Ok(Self {
            mesh_pipeline,
            depth_view: None,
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

fn gpu_operation<T>(
    device: &wgpu::Device,
    operation: impl FnOnce() -> T,
) -> Result<T, RenderError> {
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let out_of_memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = operation();
    let validation_error = pollster::block_on(validation.pop());
    let allocation_error = pollster::block_on(out_of_memory.pop());
    let internal_error = pollster::block_on(internal.pop());
    match validation_error.or(allocation_error).or(internal_error) {
        Some(error) => Err(error.into()),
        None => Ok(result),
    }
}
