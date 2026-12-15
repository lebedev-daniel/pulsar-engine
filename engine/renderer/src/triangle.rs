use crate::RenderError;
use crate::geometry::{GeometryStore, GeometryVertex, MeshHandle};

const VERTICES: [GeometryVertex; 3] = [
    [0.0, 0.65, 1.0, 0.25, 0.12],
    [-0.55, -0.5, 0.1, 0.85, 0.45],
    [0.55, -0.5, 0.12, 0.45, 1.0],
];
const INDICES: [u32; 3] = [0, 1, 2];

const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of::<GeometryVertex>() as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x3],
};

pub(super) struct Triangle {
    mesh: MeshHandle,
    shader: wgpu::ShaderModule,
    pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl Triangle {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geometry: &mut GeometryStore,
        shader_source: &str,
    ) -> Result<Self, RenderError> {
        let mesh = geometry.allocate_and_upload(device, queue, &VERTICES, &INDICES)?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Triangle shader"),
            source: wgpu::ShaderSource::Wgsl(shader_source.into()),
        });

        Ok(Self {
            mesh,
            shader,
            pipeline: None,
        })
    }

    pub(super) fn draw(
        &mut self,
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        geometry: &GeometryStore,
        pass: &mut wgpu::RenderPass<'_>,
    ) -> Result<(), RenderError> {
        let mesh = geometry
            .resolve(self.mesh)
            .ok_or("The triangle mesh handle is no longer valid")?;
        if self
            .pipeline
            .as_ref()
            .is_some_and(|(format, _)| *format != target_format)
        {
            self.pipeline = None;
        }

        let (_, pipeline) = self.pipeline.get_or_insert_with(|| {
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Triangle pipeline"),
                layout: None,
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_main"),
                    compilation_options: Default::default(),
                    buffers: &[Some(VERTEX_LAYOUT)],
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
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });
            (target_format, pipeline)
        });

        pass.set_pipeline(pipeline);
        pass.set_vertex_buffer(0, mesh.vertices);
        pass.set_index_buffer(mesh.indices, mesh.index_format);
        pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        Ok(())
    }
}
