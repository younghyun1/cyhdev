struct Uniforms {
    resolution: vec4<f32>,
    seed_data: vec4<u32>,
    cam_eye: vec4<f32>,
    cam_forward: vec4<f32>,
    cam_right: vec4<f32>,
    cam_up: vec4<f32>,
    cam_params: vec4<f32>,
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
const MAT_EMISSIVE: u32 = 3u;

const PI: f32 = 3.14159265359;
const FIREFLY_CLAMP: f32 = 16.0;
const ROOM_HALF_W: f32 = 4.2;
const ROOM_HALF_D: f32 = 3.0;
const ROOM_H: f32 = 5.6;
const LIGHT_MIN: vec3<f32> = vec3<f32>(-1.3, ROOM_H - 0.02, -0.9);
const LIGHT_U: vec3<f32> = vec3<f32>(2.6, 0.0, 0.0);
const LIGHT_V: vec3<f32> = vec3<f32>(0.0, 0.0, 1.8);
const LIGHT_NRM: vec3<f32> = vec3<f32>(0.0, -1.0, 0.0);
const LIGHT_AREA: f32 = 4.68;
const LIGHT_EMIT: vec3<f32> = vec3<f32>(18.0, 16.2, 12.6);

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

struct HitGeom {
    hit: bool,
    t: f32,
    n: vec3<f32>,
    front: bool,
};

struct Hit {
    hit: bool,
    t: f32,
    p: vec3<f32>,
    n: vec3<f32>,
    mat_id: u32,
    front: bool,
};

struct Material {
    kind: u32,
    albedo: vec3<f32>,
    param: f32,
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

fn hit_sphere(center: vec3<f32>, radius: f32, ro: vec3<f32>, rd: vec3<f32>, t_max: f32) -> HitGeom {
    let oc = ro - center;
    let a = dot(rd, rd);
    let hb = dot(oc, rd);
    let c = dot(oc, oc) - radius * radius;
    let disc = hb * hb - a * c;
    if (disc < 0.0) {
        return HitGeom(false, 0.0, vec3<f32>(0.0), true);
    }

    let sq = sqrt(disc);
    var t = (-hb - sq) / a;
    if (t < EPS || t > t_max) {
        t = (-hb + sq) / a;
        if (t < EPS || t > t_max) {
            return HitGeom(false, 0.0, vec3<f32>(0.0), true);
        }
    }

    let p = ro + rd * t;
    let outward = (p - center) / radius;
    let front = dot(rd, outward) < 0.0;
    let normal = select(-outward, outward, front);
    return HitGeom(true, t, normal, front);
}

fn hit_quad(corner: vec3<f32>, u_vec: vec3<f32>, v_vec: vec3<f32>, ro: vec3<f32>, rd: vec3<f32>, t_max: f32) -> HitGeom {
    let n = cross(u_vec, v_vec);
    let normal = normalize(n);
    let denom = dot(normal, rd);
    if (abs(denom) < 1e-8) {
        return HitGeom(false, 0.0, vec3<f32>(0.0), true);
    }

    let d = dot(normal, corner);
    let t = (d - dot(normal, ro)) / denom;
    if (t < EPS || t > t_max) {
        return HitGeom(false, 0.0, vec3<f32>(0.0), true);
    }

    let p = ro + rd * t;
    let planar = p - corner;
    let n_sq = dot(n, n);
    let alpha = dot(cross(planar, v_vec), n) / n_sq;
    let beta = dot(cross(u_vec, planar), n) / n_sq;
    if (alpha < 0.0 || alpha > 1.0 || beta < 0.0 || beta > 1.0) {
        return HitGeom(false, 0.0, vec3<f32>(0.0), true);
    }

    let front = denom < 0.0;
    let norm = select(-normal, normal, front);
    return HitGeom(true, t, norm, front);
}

fn hit_box(bmin: vec3<f32>, bmax: vec3<f32>, ro: vec3<f32>, rd: vec3<f32>, t_max: f32) -> HitGeom {
    let inv = vec3<f32>(1.0) / rd;
    let t0 = (bmin - ro) * inv;
    let t1 = (bmax - ro) * inv;
    let tsmall = min(t0, t1);
    let tbig = max(t0, t1);
    let tn = max(max(tsmall.x, tsmall.y), tsmall.z);
    let tf = min(min(tbig.x, tbig.y), tbig.z);
    if (tn > tf || tf < EPS) {
        return HitGeom(false, 0.0, vec3<f32>(0.0), true);
    }
    var t = tn;
    var on_far = false;
    if (t < EPS) {
        t = tf;
        on_far = true;
    }
    if (t < EPS || t > t_max) {
        return HitGeom(false, 0.0, vec3<f32>(0.0), true);
    }
    var n = vec3<f32>(0.0);
    if (!on_far) {
        if (tn == tsmall.x) {
            n = vec3<f32>(-sign(rd.x), 0.0, 0.0);
        } else if (tn == tsmall.y) {
            n = vec3<f32>(0.0, -sign(rd.y), 0.0);
        } else {
            n = vec3<f32>(0.0, 0.0, -sign(rd.z));
        }
    } else {
        if (tf == tbig.x) {
            n = vec3<f32>(sign(rd.x), 0.0, 0.0);
        } else if (tf == tbig.y) {
            n = vec3<f32>(0.0, sign(rd.y), 0.0);
        } else {
            n = vec3<f32>(0.0, 0.0, sign(rd.z));
        }
    }
    let front = dot(rd, n) < 0.0;
    let nn = select(-n, n, front);
    return HitGeom(true, t, nn, front);
}

fn checker(p: vec3<f32>) -> vec3<f32> {
    let ix = i32(floor(p.x * 0.7));
    let iz = i32(floor(p.z * 0.7));
    let parity = (ix + iz) & 1;
    return select(vec3<f32>(0.18, 0.19, 0.22), vec3<f32>(0.82, 0.80, 0.76), parity == 0);
}

fn trace_scene(ro: vec3<f32>, rd: vec3<f32>) -> Hit {
    var closest = INF;
    var result = Hit(false, 0.0, vec3<f32>(0.0), vec3<f32>(0.0), 0u, true);

    // Room shell
    var h = hit_quad(vec3<f32>(-ROOM_HALF_W, 0.0, -ROOM_HALF_D), vec3<f32>(2.0 * ROOM_HALF_W, 0.0, 0.0), vec3<f32>(0.0, 0.0, 2.0 * ROOM_HALF_D), ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 9u, h.front); }
    h = hit_quad(vec3<f32>(-ROOM_HALF_W, ROOM_H, -ROOM_HALF_D), vec3<f32>(2.0 * ROOM_HALF_W, 0.0, 0.0), vec3<f32>(0.0, 0.0, 2.0 * ROOM_HALF_D), ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 10u, h.front); }
    h = hit_quad(vec3<f32>(-ROOM_HALF_W, 0.0, -ROOM_HALF_D), vec3<f32>(2.0 * ROOM_HALF_W, 0.0, 0.0), vec3<f32>(0.0, ROOM_H, 0.0), ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 11u, h.front); }
    h = hit_quad(vec3<f32>(-ROOM_HALF_W, 0.0, -ROOM_HALF_D), vec3<f32>(0.0, 0.0, 2.0 * ROOM_HALF_D), vec3<f32>(0.0, ROOM_H, 0.0), ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 1u, h.front); }
    h = hit_quad(vec3<f32>(ROOM_HALF_W, 0.0, -ROOM_HALF_D), vec3<f32>(0.0, 0.0, 2.0 * ROOM_HALF_D), vec3<f32>(0.0, ROOM_H, 0.0), ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 2u, h.front); }

    // Area light
    h = hit_quad(LIGHT_MIN, LIGHT_U, LIGHT_V, ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 3u, h.front); }

    // Spheres
    h = hit_sphere(vec3<f32>(1.5, 1.0, 0.2), 1.0, ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 5u, h.front); }
    h = hit_sphere(vec3<f32>(-1.8, 0.8, -0.4), 0.8, ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 4u, h.front); }
    h = hit_sphere(vec3<f32>(2.7, 0.42, -1.6), 0.42, ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 8u, h.front); }
    h = hit_sphere(vec3<f32>(-1.5, 0.55, 1.5), 0.55, ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 6u, h.front); }
    h = hit_sphere(vec3<f32>(0.2, 0.35, 1.9), 0.35, ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 7u, h.front); }
    h = hit_sphere(vec3<f32>(-3.0, 0.3, 1.4), 0.3, ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 16u, h.front); }

    // Boxes (metal pillar + diffuse riser)
    h = hit_box(vec3<f32>(-3.2, 0.0, -2.4), vec3<f32>(-2.4, 2.2, -1.6), ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 14u, h.front); }
    h = hit_box(vec3<f32>(2.0, 0.0, 1.4), vec3<f32>(2.8, 0.5, 2.2), ro, rd, closest);
    if (h.hit) { closest = h.t; result = Hit(true, h.t, ro + rd * h.t, h.n, 15u, h.front); }

    return result;
}

fn get_material(mat_id: u32) -> Material {
    switch mat_id {
        case 0u: { return Material(MAT_DIFFUSE, vec3<f32>(0.73), 0.0); }
        case 1u: { return Material(MAT_DIFFUSE, vec3<f32>(0.63, 0.26, 0.30), 0.0); }
        case 2u: { return Material(MAT_DIFFUSE, vec3<f32>(0.20, 0.52, 0.50), 0.0); }
        case 3u: { return Material(MAT_EMISSIVE, vec3<f32>(1.0, 0.9, 0.7), 18.0); }
        case 4u: { return Material(MAT_METAL, vec3<f32>(0.95, 0.78, 0.45), 0.02); }
        case 5u: { return Material(MAT_DIELECTRIC, vec3<f32>(1.0), 1.5); }
        case 6u: { return Material(MAT_DIFFUSE, vec3<f32>(0.16, 0.28, 0.72), 0.0); }
        case 7u: { return Material(MAT_DIFFUSE, vec3<f32>(0.72, 0.55, 0.22), 0.0); }
        case 8u: { return Material(MAT_METAL, vec3<f32>(0.86, 0.88, 0.95), 0.14); }
        case 9u: { return Material(MAT_DIFFUSE, vec3<f32>(0.5), 0.0); }
        case 10u: { return Material(MAT_DIFFUSE, vec3<f32>(0.78, 0.78, 0.80), 0.0); }
        case 11u: { return Material(MAT_DIFFUSE, vec3<f32>(0.70, 0.72, 0.75), 0.0); }
        case 12u: { return Material(MAT_DIFFUSE, vec3<f32>(0.74, 0.34, 0.62), 0.0); }
        case 13u: { return Material(MAT_DIFFUSE, vec3<f32>(0.80, 0.71, 0.28), 0.0); }
        case 14u: { return Material(MAT_METAL, vec3<f32>(0.80, 0.84, 0.92), 0.04); }
        case 15u: { return Material(MAT_DIFFUSE, vec3<f32>(0.80, 0.45, 0.20), 0.0); }
        case 16u: { return Material(MAT_EMISSIVE, vec3<f32>(1.0, 0.55, 0.22), 6.0); }
        default: { return Material(MAT_DIFFUSE, vec3<f32>(0.5), 0.0); }
    }
}

fn schlick(cosine: f32, ior: f32) -> f32 {
    var r0 = (1.0 - ior) / (1.0 + ior);
    r0 = r0 * r0;
    return r0 + (1.0 - r0) * pow(1.0 - cosine, 5.0);
}

fn sample_light(p: vec3<f32>, n: vec3<f32>, state: ptr<function, u32>) -> vec3<f32> {
    let q = LIGHT_MIN + LIGHT_U * rand1(state) + LIGHT_V * rand1(state);
    let to = q - p;
    let dist2 = dot(to, to);
    let dist = sqrt(dist2);
    let wi = to / dist;
    let cos_s = dot(n, wi);
    let cos_l = dot(LIGHT_NRM, -wi);
    if (cos_s <= 0.0 || cos_l <= 0.0) {
        return vec3<f32>(0.0);
    }
    let shadow = trace_scene(p + n * EPS, wi);
    if (!shadow.hit || shadow.mat_id != 3u) {
        return vec3<f32>(0.0);
    }
    let g = (cos_s * cos_l) / dist2;
    return LIGHT_EMIT * (g * LIGHT_AREA / PI);
}

fn path_trace(ro0: vec3<f32>, rd0: vec3<f32>, state: ptr<function, u32>) -> vec3<f32> {
    var ro = ro0;
    var rd = rd0;
    var throughput = vec3<f32>(1.0);
    var radiance = vec3<f32>(0.0);
    var specular = true;

    for (var bounce = 0u; bounce < MAX_BOUNCE; bounce = bounce + 1u) {
        let hit = trace_scene(ro, rd);
        if (!hit.hit) {
            break;
        }

        let mat = get_material(hit.mat_id);
        if (mat.kind == MAT_EMISSIVE) {
            // Main light (id 3) is handled by NEE on diffuse paths; only add it
            // directly when reached via a specular/camera ray to avoid double counting.
            if (specular || hit.mat_id != 3u) {
                radiance = radiance + throughput * mat.albedo * mat.param;
            }
            break;
        }

        if (mat.kind == MAT_DIFFUSE) {
            var albedo = mat.albedo;
            if (hit.mat_id == 9u) {
                albedo = checker(hit.p);
            }
            radiance = radiance + throughput * albedo * sample_light(hit.p, hit.n, state);
            ro = hit.p + hit.n * EPS;
            rd = sample_cos_hemisphere(hit.n, state);
            throughput = throughput * albedo;
            specular = false;
        } else if (mat.kind == MAT_METAL) {
            let reflected = reflect(normalize(rd), hit.n);
            ro = hit.p + hit.n * EPS;
            rd = normalize(reflected + vec3<f32>(rand1(state) - 0.5, rand1(state) - 0.5, rand1(state) - 0.5) * mat.param);
            if (dot(rd, hit.n) < 0.0) {
                break;
            }
            throughput = throughput * mat.albedo;
            specular = true;
        } else if (mat.kind == MAT_DIELECTRIC) {
            let ratio = select(mat.param, 1.0 / mat.param, hit.front);
            let unit = normalize(rd);
            let cos_theta = min(dot(-unit, hit.n), 1.0);
            let sin_theta = sqrt(max(0.0, 1.0 - cos_theta * cos_theta));
            let cannot_refract = ratio * sin_theta > 1.0;
            let reflect_prob = schlick(cos_theta, ratio);
            if (cannot_refract || reflect_prob > rand1(state)) {
                rd = reflect(unit, hit.n);
            } else {
                rd = refract(unit, hit.n, ratio);
            }
            ro = hit.p + rd * EPS;
            specular = true;
        }

        if (bounce > 4u) {
            var p = max(max(throughput.x, throughput.y), throughput.z);
            p = max(p, 0.05);
            if (rand1(state) > p) {
                break;
            }
            throughput = throughput / p;
        }
    }

    return radiance;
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
    let px = vec2<u32>(u32(in.pos.x), u32(in.pos.y));
    var rng_state = px.x ^ (px.y * 4093u) ^ (u.seed_data.z * 26699u) ^ u.seed_data.x;
    rng_state = pcg_hash(&rng_state);

    let jitter = vec2<f32>(rand1(&rng_state), rand1(&rng_state)) - vec2<f32>(0.5);
    let pixel = in.pos.xy + jitter;

    let ndc_x = ((2.0 * pixel.x) / u.resolution.x - 1.0) * u.cam_params.x;
    let ndc_y = ((2.0 * pixel.y) / u.resolution.y - 1.0) * u.cam_params.y;

    var dir = normalize(u.cam_forward.xyz + u.cam_right.xyz * ndc_x + u.cam_up.xyz * ndc_y);
    let focus_point = u.cam_eye.xyz + dir * u.cam_params.z;
    let lens = sample_disk(&rng_state) * u.cam_params.w;
    let origin = u.cam_eye.xyz + u.cam_right.xyz * lens.x + u.cam_up.xyz * lens.y;
    dir = normalize(focus_point - origin);

    var sample_color = path_trace(origin, dir, &rng_state);
    sample_color = min(sample_color, vec3<f32>(FIREFLY_CLAMP));
    let prev = textureLoad(prev_accum, vec2<i32>(i32(px.x), i32(px.y)), 0).rgb;
    let n = f32(u.seed_data.y);
    let accum = (prev * n + sample_color) / (n + 1.0);
    return vec4<f32>(accum, 1.0);
}
