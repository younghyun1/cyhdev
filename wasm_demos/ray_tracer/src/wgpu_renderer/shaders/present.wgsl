@group(0) @binding(0) var accum_tex: texture_2d<f32>;
@group(0) @binding(1) var accum_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

fn tonemap(c: vec3<f32>) -> vec3<f32> {
    let mapped = clamp((c * (2.51 * c + 0.03)) / (c * (2.43 * c + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    return pow(mapped, vec3<f32>(1.0 / 2.2));
}

fn ign(p: vec2<f32>) -> f32 {
    let m = vec3<f32>(0.06711056, 0.00583715, 52.9829189);
    return fract(m.z * fract(dot(p, m.xy)));
}

@vertex
fn vs_main(@builtin(vertex_index) index: u32) -> VsOut {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );

    var out: VsOut;
    out.pos = vec4<f32>(p[index], 0.0, 1.0);
    out.uv = p[index] * 0.5 + vec2<f32>(0.5);
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(accum_tex, accum_sampler, in.uv).rgb;
    let mapped = tonemap(c);

    // Dither prior to UNORM/SRGB quantization to reduce visible banding in smooth gradients.
    let d = (vec3<f32>(
        ign(in.pos.xy),
        ign(in.pos.yx + vec2<f32>(17.0, 31.0)),
        ign(in.pos.xy + vec2<f32>(47.0, 13.0))
    ) - vec3<f32>(0.5)) / 255.0;
    let out_c = clamp(mapped + d, vec3<f32>(0.0), vec3<f32>(1.0));
    return vec4<f32>(out_c, 1.0);
}
