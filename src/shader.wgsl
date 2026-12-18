const GRID: vec2<f32> = vec2<f32>(8.0, 4.0);

struct SpriteUniform {
    pos: vec2<f32>,         // top-left corner in physical pixels
    size: vec2<f32>,        // rendered width & height in pixels (e.g. 32.0 or 64.0)
    screen_size: vec2<f32>, // window width & height in pixels
    tile: vec2<f32>,        // (col, row) 0-indexed from top-left, e.g. (3.0, 3.0)
}

@group(0) @binding(0) var<uniform> sprite: SpriteUniform;
@group(0) @binding(1) var cat_texture: texture_2d<f32>;
@group(0) @binding(2) var cat_sampler: sampler;

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(0.0, 1.0),
        vec2<f32>(1.0, 1.0),
    );

    let corner = corners[vertex_index];
    let pixel = sprite.pos + corner * sprite.size;

    let ndc_x = (pixel.x / sprite.screen_size.x) * 2.0 - 1.0;
    let ndc_y = 1.0 - (pixel.y / sprite.screen_size.y) * 2.0;

    var out: VertexOutput;
    out.clip_position = vec4<f32>(ndc_x, ndc_y, 0.0, 1.0);
    out.uv = (sprite.tile + corner) / GRID;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(cat_texture, cat_sampler, in.uv);
}
