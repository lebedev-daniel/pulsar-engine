use std::num::NonZeroU64;

use crate::{DEPTH_FORMAT, DrawCommand, GeometryVertex, Mat4, RenderError, gpu_operation};

const MODEL_STRIDE: usize = size_of::<[f32; 16]>();
const VIEW_UNIFORM_SIZE: usize = size_of::<[f32; 16]>();

const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<GeometryVertex>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3],
};

const MODEL_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: MODEL_STRIDE as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4],
};

pub(super) struct MeshPipeline {
    shader: wgpu::ShaderModule,
    pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    view: ViewUniform,
    models: Option<wgpu::Buffer>,
    model_bytes: Vec<u8>,
}

pub(super) struct PreparedMeshPipeline<'a> {
    pub(super) pipeline: &'a wgpu::RenderPipeline,
    pub(super) models: &'a wgpu::Buffer,
    pub(super) view_bind_group: &'a wgpu::BindGroup,
}

impl MeshPipeline {
    pub(super) fn new(device: &wgpu::Device, shader_source: &str) -> Result<Self, RenderError> {
        let (shader, view) = gpu_operation(device, || {
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Mesh shader"),
                source: wgpu::ShaderSource::Wgsl(shader_source.into()),
            });
            (shader, ViewUniform::new(device))
        })?;
        Ok(Self {
            shader,
            pipeline: None,
            view,
            models: None,
            model_bytes: Vec::new(),
        })
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        target_format: wgpu::TextureFormat,
        draws: &[DrawCommand],
        view_projection: Mat4,
    ) -> Result<PreparedMeshPipeline<'_>, RenderError> {
        u32::try_from(draws.len())?;
        let byte_count = draws
            .len()
            .checked_mul(MODEL_STRIDE)
            .ok_or("Model matrix buffer size overflow")?;
        let buffer_size = u64::try_from(byte_count)?;
        if buffer_size > device.limits().max_buffer_size {
            return Err("Model matrix data exceeds the graphics device buffer size limit".into());
        }

        if self
            .pipeline
            .as_ref()
            .is_none_or(|(format, _)| *format != target_format)
        {
            let pipeline = gpu_operation(device, || {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("Mesh pipeline"),
                    layout: Some(&self.view.pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &self.shader,
                        entry_point: Some("vs_scene"),
                        compilation_options: Default::default(),
                        buffers: &[Some(VERTEX_LAYOUT), Some(MODEL_LAYOUT)],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &self.shader,
                        entry_point: Some("fs_main"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: target_format,
                            blend: None,
                            write_mask: wgpu::ColorWrites::ALL,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState::default(),
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(true),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            })?;
            self.pipeline = Some((target_format, pipeline));
        }

        if self
            .models
            .as_ref()
            .is_none_or(|buffer| buffer.size() < buffer_size)
        {
            let buffer = gpu_operation(device, || {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("Model matrix stream"),
                    size: buffer_size,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })?;
            self.models = Some(buffer);
        }
        let models = self
            .models
            .as_ref()
            .expect("The model matrix buffer is ready");
        self.model_bytes.clear();
        self.model_bytes.try_reserve_exact(byte_count)?;
        self.model_bytes.extend(
            draws
                .iter()
                .flat_map(|draw| draw.model.to_cols_array())
                .flat_map(f32::to_ne_bytes),
        );
        queue.write_buffer(models, 0, &self.model_bytes);

        self.view.write(queue, view_projection);
        let (_, pipeline) = self.pipeline.as_ref().expect("The mesh pipeline is ready");
        Ok(PreparedMeshPipeline {
            pipeline,
            models,
            view_bind_group: &self.view.bind_group,
        })
    }
}

struct ViewUniform {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    pipeline_layout: wgpu::PipelineLayout,
}

impl ViewUniform {
    fn new(device: &wgpu::Device) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("View uniform"),
            size: VIEW_UNIFORM_SIZE as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("View bind group layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: NonZeroU64::new(VIEW_UNIFORM_SIZE as u64),
                },
                count: None,
            }],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("View bind group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Scene mesh pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        Self {
            buffer,
            bind_group,
            pipeline_layout,
        }
    }

    fn write(&self, queue: &wgpu::Queue, view_projection: Mat4) {
        let bytes = view_projection.to_cols_array().map(f32::to_ne_bytes);
        queue.write_buffer(&self.buffer, 0, bytes.as_flattened());
    }
}
