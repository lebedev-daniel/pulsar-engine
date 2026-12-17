struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) model_x: vec4<f32>,
    @location(3) model_y: vec4<f32>,
    @location(4) model_z: vec4<f32>,
    @location(5) model_w: vec4<f32>,
}

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) color: vec3<f32>,
}

@group(0) @binding(0)
var<uniform> view_projection: mat4x4<f32>;

@vertex
fn vs_scene(input: VertexInput) -> VertexOutput {
    let model = mat4x4<f32>(input.model_x, input.model_y, input.model_z, input.model_w);
    let world_position = model * vec4<f32>(input.position, 1.0);
    return VertexOutput(view_projection * world_position, input.color);
}

@fragment
fn fs_main(input: VertexOutput) -> @location(0) vec4<f32> {
    return vec4<f32>(input.color, 1.0);
}
