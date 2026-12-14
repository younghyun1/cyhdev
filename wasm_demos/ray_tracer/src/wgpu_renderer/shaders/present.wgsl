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

// Average nearby samples on the same visible surface only. Never feed the
// filtered image back into accumulation. Skip the preview once
// the unfiltered estimate has enough samples.
fn preview(uv: vec2<f32>) -> vec3<f32> {
    let center = textureSampleLevel(accum_tex, accum_sampler, uv, 0.0);
    let fade = 2.0 * fract(center.a);
    if (fade >= 1.0 || center.a < -1.0) { return center.rgb; }
    let step_uv = 1.0 / vec2<f32>(textureDimensions(accum_tex));
    var sum = center.rgb;
    var weight = 1.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            if (x == 0 && y == 0) { continue; }
            let offset = vec2<f32>(f32(x), f32(y)) * step_uv;
            let tap = textureSampleLevel(accum_tex, accum_sampler, uv + offset, 0.0);
            if (tap.a == center.a) {
                let delta = (tap.rgb - center.rgb) / (0.14 + tap.rgb + center.rgb);
                let w = 1.0 / (1.0 + 2.0 * dot(delta, delta));
                sum += tap.rgb * w;
                weight += w;
            }
        }
    }
    return mix(sum / weight, center.rgb, fade);
}

fn display(in: VsOut) -> vec4<f32> {
    let c = preview(in.uv);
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

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return display(in);
}

// Undo the display encoding before an sRGB surface applies its own.
@fragment
fn fs_srgb(in: VsOut) -> @location(0) vec4<f32> {
    let c = display(in).rgb;
    return vec4<f32>(select(c / 12.92, pow((c + 0.055) / 1.055, vec3<f32>(2.4)), c > vec3<f32>(0.04045)), 1.0);
}
