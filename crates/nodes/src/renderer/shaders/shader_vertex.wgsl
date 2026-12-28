struct RenderUniform {
  position: vec2<f32>,
  size: vec2<f32>,
}

struct VertexOutput {
  @builtin(position) position: vec4<f32>,
  @location(0) uv: vec2<f32>,
}

struct MVPMatrix {
  mvp: mat4x4<f32>,
}

@group(0) @binding(0)
var<uniform> mvp: MVPMatrix;

@group(1) @binding(0)
var<uniform> render_uniform: RenderUniform;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
  // Generate the two triangles without a function-local array decorated with ArrayStride.
  let uv = vec2<f32>(
    select(0.0, 1.0, vertex_index == 1u || vertex_index == 3u || vertex_index == 4u),
    select(0.0, 1.0, vertex_index == 2u || vertex_index >= 4u),
  );
  let position = render_uniform.position + uv * render_uniform.size;
  return VertexOutput(mvp.mvp * vec4<f32>(position, 0.0, 1.0), uv);
}
