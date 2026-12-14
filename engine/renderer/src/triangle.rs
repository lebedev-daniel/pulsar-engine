// Each vertex contains a clip-space position (x, y) and a linear RGB color.
const VERTICES: [[f32; 5]; 3] = [
    [0.0, 0.65, 1.0, 0.25, 0.12],
    [-0.55, -0.5, 0.1, 0.85, 0.45],
    [0.55, -0.5, 0.12, 0.45, 1.0],
];

const VERTEX_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: size_of_val(&VERTICES[0]) as wgpu::BufferAddress,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x3],
};

pub(super) struct Triangle {
    vertices: wgpu::Buffer,
    shader: wgpu::ShaderModule,
    pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
}

impl Triangle {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let vertex_bytes: Vec<u8> = VERTICES
            .into_iter()
            .flatten()
            .flat_map(f32::to_ne_bytes)
            .collect();
        let vertices = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Triangle vertices"),
            size: vertex_bytes.len() as wgpu::BufferAddress,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&vertices, 0, &vertex_bytes);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Triangle shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("triangle.wgsl").into()),
        });

        Self {
            vertices,
            shader,
            pipeline: None,
        }
    }

    pub(super) fn draw(
        &mut self,
        device: &wgpu::Device,
        target_format: wgpu::TextureFormat,
        pass: &mut wgpu::RenderPass<'_>,
    ) {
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
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.draw(0..VERTICES.len() as u32, 0..1);
    }
}
