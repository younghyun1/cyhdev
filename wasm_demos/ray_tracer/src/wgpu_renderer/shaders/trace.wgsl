struct Sphere {
    center: vec3<f32>,
    radius: f32,
    color: vec3<f32>,
    param: f32,
    kind: vec4<u32>,
};

const BALL_COUNT = 9;
const COLUMN_COUNT = 10;

struct Uniforms {
    resolution: vec4<f32>,
    seed_data: vec4<u32>,
    cam_eye: vec4<f32>,
    cam_forward: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    cam_params: vec4<f32>,
    spheres: array<Sphere, BALL_COUNT>,
    columns: array<vec4<f32>, COLUMN_COUNT>,
};

@group(0) @binding(0) var prev_accum: texture_2d<f32>;
@group(0) @binding(1) var<uniform> u: Uniforms;

const EPS: f32 = 0.001;
const INF: f32 = 1e20;
const PI2: f32 = 6.28318530718;
const MAX_BOUNCE: u32 = 10u;

const MAT_DIFFUSE: u32 = 0u;
const MAT_METAL: u32 = 1u;
const MAT_DIELECTRIC: u32 = 2u;

const PI: f32 = 3.14159265359;
const FIREFLY_CLAMP: f32 = 16.0;
const LIGHT = vec3<f32>(13.0, 11.5, 9.5);
const CORNER = vec3<f32>(-4.0, 5.4, 0.6);
const SIZE = vec2<f32>(3.8, 2.8);

struct VsOut {
    @builtin(position) pos: vec4<f32>,
};

struct Hit {
    t: f32,
    id: i32,
};

fn pcg_hash(state: ptr<function, u32>) -> u32 {
    let old = *state;
    *state = old * 747796405u + 2891336453u;
    let word = ((old >> ((old >> 28u) + 4u)) ^ old) * 277803737u;
    return (word >> 22u) ^ word;
}

fn rand1(state: ptr<function, u32>) -> f32 {
    return f32(pcg_hash(state)) * (1.0 / 4294967296.0);
}

fn sample_disk(state: ptr<function, u32>) -> vec2<f32> {
    let r = sqrt(rand1(state));
    let a = PI2 * rand1(state);
    return vec2<f32>(cos(a), sin(a)) * r;
}

fn sample_cos_hemisphere(n: vec3<f32>, state: ptr<function, u32>) -> vec3<f32> {
    let r1 = rand1(state);
    let r2 = rand1(state);
    let phi = PI2 * r1;
    let cos_theta = sqrt(r2);
    let sin_theta = sqrt(1.0 - r2);

    let up = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.99);
    let t = normalize(cross(up, n));
    let b = cross(n, t);
    return normalize(t * (cos(phi) * sin_theta) + b * (sin(phi) * sin_theta) + n * cos_theta);
}

// A negative id leaves the caller's distance limit intact (floor, light or infinity).
fn geometry(ro: vec3<f32>, rd: vec3<f32>, limit: f32) -> Hit {
    var hit = Hit(limit, -1);
    for (var i = 0; i < BALL_COUNT; i++) {
        let s = u.spheres[i];
        let oc = ro - s.center;
        let hb = dot(oc, rd);
        let disc = hb * hb - (dot(oc, oc) - s.radius * s.radius);
        if (disc >= 0.0) {
            let root = sqrt(disc);
            let t = select(-hb - root, -hb + root, -hb - root < EPS);
            if (t >= EPS && t < hit.t) {
                hit = Hit(t, i);
            }
        }
    }
    // Opaque capped columns. The base coincides with the floor.
    let a = dot(rd.xz, rd.xz);
    for (var i = 0; i < COLUMN_COUNT; i++) {
        let c = u.columns[i];
        let delta = ro.xz - c.xy;
        let radius2 = c.z*c.z;
        if (rd.y < 0.0 && ro.y > c.w) {
            let t = (c.w - ro.y) / rd.y;
            if (t >= hit.t) { continue; }
            let cap = delta + rd.xz * t;
            if (t >= EPS && dot(cap,cap) <= radius2) {
                hit = Hit(t, BALL_COUNT + i);
                continue;
            }
        }
        let b = dot(delta,rd.xz);
        let disc = b*b - a*(dot(delta,delta) - radius2);
        if (a < 1e-8 || b >= 0.0 || disc < 0.0) { continue; }
        let t = (-b - sqrt(disc)) / a;
        let y = ro.y + rd.y * t;
        if (t >= EPS && t < hit.t && y >= 0.0 && y <= c.w) {
            hit = Hit(t, BALL_COUNT + i);
        }
    }
    return hit;
}

fn path_trace(ro0: vec3<f32>, rd0: vec3<f32>, primary_fresnel: f32, state: ptr<function, u32>) -> vec4<f32> {
    var ro = ro0;
    var rd = rd0;
    var throughput = vec3<f32>(1.0);
    var radiance = vec3<f32>(0.0);
    var specular = false;
    var surface = -2.0;

    for (var bounce = 0u; bounce < MAX_BOUNCE; bounce++) {
        var limit = INF;
        if (rd.y < 0.0 && -ro.y / rd.y >= EPS) {
            limit = -ro.y / rd.y;
        }
        let hit = geometry(ro, rd, limit);
        if (bounce == 0u && hit.t < INF) { surface = f32(hit.id); }
        let gate = portal(ro,rd,hit.t);
        radiance += throughput * gate.glow;
        if (gate.crossed) {
            if (bounce == 0u) { surface = f32(BALL_COUNT + COLUMN_COUNT); }
            throughput *= 0.88;
            ro = OUT*8.2 + UP*2.48;
            rd = gate.exit_dir;
            continue;
        }
        if (hit.t == INF) {
            radiance += throughput * environment(ro, rd, specular);
            break;
        }

        let p = ro + rd * hit.t;
        specular = true;
        if (hit.id < 0) {
            if (hit.t > 16.0) {
                let haze = min(1.0, (hit.t - 16.0) / 28.0);
                radiance += throughput * environment(ro,rd,false) * haze;
                if (haze >= 1.0) { break; }
                throughput *= 1.0 - haze;
            }
            let n = vec3<f32>(0.0, 1.0, 0.0);
            let coat = 0.14 + 0.86 * pow(clamp(1.0 + rd.y, 0.0, 1.0), 5.0);
            radiance += throughput * floor_color(p) * direct(p, n, state) * (1.0 - coat);
            throughput *= coat;
            ro = p + n * EPS;
            rd = reflect(rd, visible_normal(rd,n,0.006,state));
            if (rd.y <= 0.0) { break; }
            throughput *= shadow(rd.y,0.006);
        } else if (hit.id >= BALL_COUNT) {
            let c = u.columns[hit.id-BALL_COUNT];
            var n = vec3<f32>(0.0,1.0,0.0);
            if (p.y < c.w - 0.00001) {
                n = normalize(vec3<f32>(p.x - c.x, 0.0, p.z - c.y));
            }
            let tint = column_finish(p,n,c.w);
            radiance += throughput * tint * direct(p,n,state) * 0.22;
            throughput *= tint * 0.78;
            ro = p + n * EPS;
            rd = reflect(rd, visible_normal(rd,n,0.012,state));
            if (dot(rd,n) <= 0.0) { break; }
            throughput *= shadow(dot(rd,n),0.012);
        } else {
            let s = u.spheres[hit.id];
            let outward = normalize(p - s.center);
            let front = dot(rd, outward) < 0.0;
            let n = select(-outward, outward, front);
            let cosine = clamp(dot(-rd, n), 0.0, 1.0);
            ro = p + n * EPS;
            if (s.kind.x == MAT_DIFFUSE) {
                throughput *= sphere_finish(s,n,cosine);
                radiance += throughput * direct(p, n, state);
                rd = sample_cos_hemisphere(n, state);
                specular = false;
            } else if (s.kind.x == MAT_METAL) {
                let facet = visible_normal(rd,n,s.param,state);
                let incidence = clamp(dot(-rd,facet),0.0,1.0);
                rd = reflect(rd,facet);
                if (dot(rd, n) <= 0.0) { break; }
                throughput *= mix(sphere_finish(s,n,cosine), vec3<f32>(1.0), pow(1.0 - incidence, 5.0)) * shadow(dot(rd,n),s.param);
            } else if (s.kind.x == MAT_DIELECTRIC) {
                if (!front) {
                    throughput *= exp(-s.color * hit.t);
                }
                let ratio = select(s.param, 1.0 / s.param, front);
                let r = (1.0 - ratio) / (1.0 + ratio);
                let fresnel = r*r + (1.0 - r*r) * pow(1.0 - cosine, 5.0);
                let draw = select(rand1(state), primary_fresnel, bounce == 0u);
                if (ratio * ratio * (1.0 - cosine * cosine) > 1.0 || fresnel > draw) {
                    rd = reflect(rd, n);
                } else {
                    rd = normalize(refract(rd, n, ratio));
                    ro = p - n * EPS;
                }
            }
        }
        if (bounce > 4u) {
            let probability = clamp(max(max(throughput.x, throughput.y), throughput.z), 0.05, 1.0);
            if (rand1(state) > probability) { break; }
            throughput /= probability;
        }
    }
    return vec4<f32>(radiance, surface);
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
    return out;
}

fn trace_pixel(px: vec2<u32>, count: u32) -> vec4<f32> {
    var rng_state = px.x ^ (px.y * 4093u) ^ (count * 26699u) ^ u.seed_data.x;
    rng_state = pcg_hash(&rng_state);

    // Shift a low-discrepancy R2 sequence independently for each pixel.
    var phase_seed = px.x + px.y * u32(u.resolution.x);
    phase_seed = pcg_hash(&phase_seed);
    let shift = vec2<f32>(rand1(&phase_seed), rand1(&phase_seed));
    let jitter = fract(shift + vec2<f32>(0.754877666, 0.569840296) * f32(count % 65536u));
    let pixel = vec2<f32>(px) + jitter;

    let ndc_x = ((2.0 * pixel.x) / u.resolution.x - 1.0) * u.cam_params.x;
    let ndc_y = ((2.0 * pixel.y) / u.resolution.y - 1.0) * u.cam_params.y;

    var dir = u.cam_forward.xyz + u.cam_right.xyz * ndc_x + u.cam_up.xyz * ndc_y;
    let focus_point = u.cam_eye.xyz + dir * u.cam_params.z;
    let lens = sample_disk(&rng_state) * u.cam_params.w;
    let origin = u.cam_eye.xyz + u.cam_right.xyz * lens.x + u.cam_up.xyz * lens.y;
    dir = normalize(focus_point - origin);

    // The softbox appears in only a few percent of glass paths. Space those
    // reflections out over time with a golden-ratio sequence per pixel.
    let draw = fract(rand1(&phase_seed) + f32(count % 4096u) * 0.61803399);
    let sample_hit = path_trace(origin, dir, draw, &rng_state);
    return vec4<f32>(min(sample_hit.rgb, vec3<f32>(FIREFLY_CLAMP)), sample_hit.a);
}

// WebGL2 submits one sample at a time. WebGPU keeps a batch in registers
// and writes the running mean to the other texture once per frame.
fn accumulate(px: vec2<u32>) -> vec4<f32> {
    let count = u.seed_data.y;
    var mean = vec3<f32>(0.0);
    if (count > 0u) { mean = textureLoad(prev_accum, vec2<i32>(px), 0).rgb; }
    var surface = -2.0;
    for (var i = 0u; i < u.seed_data.w; i++) {
        let result = trace_pixel(px, count + i);
        mean += (result.rgb - mean) / (f32(count + i) + 1.0);
        surface = result.a;
    }
    // The integer part labels the surface. The fraction fades the preview
    // out smoothly without another texture or uniform binding.
    let fade = 0.5 * smoothstep(64.0, 512.0, f32(count));
    return vec4<f32>(mean, surface + fade);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    return accumulate(vec2<u32>(in.pos.xy));
}
