// Visible GGX normals via spherical caps (Dupuy and Benyoub).
// Scale only the tangential component when stretching to the unit hemisphere.
fn stretch(v: vec3<f32>, n: vec3<f32>, alpha: f32) -> vec3<f32> {
    return normalize(alpha * v + n * ((1.0 - alpha) * dot(v,n)));
}

fn visible_normal(rd: vec3<f32>, n: vec3<f32>, alpha: f32, state: ptr<function,u32>) -> vec3<f32> {
    let view = stretch(-rd,n,alpha);
    let z = 1.0 - min(rand1(state), 0.99999988) * (1.0 + clamp(dot(view,n),0.0,1.0));
    let radius = sqrt(max(0.0,1.0-z*z));
    let phi = PI2 * rand1(state);
    let axis = select(vec3<f32>(1.0,0.0,0.0), vec3<f32>(0.0,1.0,0.0), abs(n.y) < 0.99);
    let t = normalize(cross(axis,n));
    let cap = n*z + (t*cos(phi) + cross(n,t)*sin(phi))*radius;
    return stretch(view + cap,n,alpha);
}

fn shadow(cosine: f32, alpha: f32) -> f32 {
    let a2 = alpha*alpha;
    return 2.0*cosine / (cosine + sqrt(a2 + (1.0-a2)*cosine*cosine));
}

// Keep the lighting, materials and sampling rules paired with studio.rs and path_trace.rs.
fn direct(p: vec3<f32>, n: vec3<f32>, state: ptr<function, u32>) -> vec3<f32> {
    let q = CORNER + vec3<f32>(SIZE.x * rand1(state), 0.0, SIZE.y * rand1(state));
    let to = q - p;
    let dist2 = dot(to, to);
    let dist = sqrt(dist2);
    let wi = to / dist;
    let cosine = dot(n, wi);
    if (cosine <= 0.0 || geometry(p + n * EPS, wi, dist).id >= 0) {
        return vec3<f32>(0.0);
    }
    return LIGHT * (cosine * wi.y * SIZE.x * SIZE.y / (dist2 * PI));
}

fn environment(ro: vec3<f32>, rd: vec3<f32>, specular: bool) -> vec3<f32> {
    if (specular && rd.y > EPS) {
        let p = (ro + rd * ((CORNER.y - ro.y) / rd.y) - CORNER).xz;
        if (all(p >= vec2<f32>(0.0)) && all(p < SIZE)) {
            return LIGHT;
        }
    }
    let arc = rd.y - 0.11 - 0.042*sin(rd.x*7.0+rd.z*2.0);
    let aurora = vec3<f32>(0.002,0.024,0.042)*exp(-arc*arc*90.0);
    let horizon = exp(-abs(rd.y) * 13.0);
    let rim = pow(max(rd.x * 0.92 + rd.y * 0.38, 0.0), 16.0);
    let fill = pow(max(rd.z * 0.86 + rd.y * 0.5, 0.0), 5.0);
    let strip = pow(max(-rd.x * 0.96 + rd.y * 0.28, 0.0), 28.0);
    return stars(rd) + aurora + vec3<f32>(0.005, 0.003, 0.022)
        + vec3<f32>(0.075, 0.032, 0.161) * horizon
        + vec3<f32>(0.4, 1.85, 2.8) * rim
        + vec3<f32>(0.68, 0.48, 0.33) * fill
        + vec3<f32>(4.5, 1.2, 1.7) * strip;
}


fn floor_color(p: vec3<f32>) -> vec3<f32> {
    let r = length(p.xz);
    var tick = false;
    if (r >= 2.82 && r < 3.02) {
        let angle = atan2(p.z,p.x);
        tick = abs(sin(angle*60.0)) < 0.15 && (r > 2.93 || abs(sin(angle*12.0)) < 0.05);
    }
    let brass = tick || abs(r - 3.02) < 0.012 || abs(r - 3.11) < 0.006;
    let stone = textureSampleLevel(masks,tiled,p.xz*0.24,0.0).r;
    let tile = mix(vec3<f32>(0.009,0.008,0.029),vec3<f32>(0.10,0.061,0.18),stone);
    return select(tile, vec3<f32>(0.40, 0.22, 0.08), brass);
}

@group(1) @binding(0) var masks: texture_2d<f32>;
@group(1) @binding(1) var tiled: sampler;

fn sphere_finish(s: Sphere, n: vec3<f32>, cosine: f32) -> vec3<f32> {
    switch s.kind.y {
        case 1u: {
            let curl = sin(n.x*4.0 + sin(n.y*5.0+n.z*3.0)*1.7);
            let phase = 9.0*cosine + 1.9*curl + 2.4*n.y + 0.4*n.z;
            return 0.52 + cos(vec3<f32>(phase,phase+2.1,phase+4.2))*0.46;
        }
        case 2u: {
            let band = sin(25.0*n.y + 8.0*n.z + 4.0*sin(n.x*5.0 + n.y*2.0));
            let vein = pow(0.5+0.5*band,3.0);
            return mix(vec3<f32>(0.005,0.060,0.057),vec3<f32>(0.14,0.92,0.52),vein);
        }
        case 3u: {
            let uv = vec2<f32>(n.x*0.34+n.z*0.18,n.y*0.38+0.5);
            let grain = textureSampleLevel(masks,tiled,uv,0.0).a;
            return mix(vec3<f32>(0.030,0.009,0.067),s.color,grain);
        }
        default: { return s.color; }
    }
}

fn column_finish(p: vec3<f32>, n: vec3<f32>, height: f32) -> vec3<f32> {
    let rim = min(height-p.y,p.y);
    if (rim < 0.044 || abs(rim-0.10) < 0.009) { return vec3<f32>(0.9473,0.7835,0.305); }
    let longitude = atan2(n.z,n.x)/PI2;
    if (p.x < -2.0) {
        let grain = textureSampleLevel(masks,tiled,vec2<f32>(longitude,p.y*0.36),0.0).g;
        return mix(vec3<f32>(0.10,0.013,0.040),vec3<f32>(0.86,0.26,0.092),grain*grain);
    }
    let patina = textureSampleLevel(masks,tiled,vec2<f32>(longitude,p.y*0.48),0.0).b;
    return mix(vec3<f32>(0.012,0.085,0.164),vec3<f32>(0.084,0.68,0.54),patina);
}

fn stars(d: vec3<f32>) -> vec3<f32> {
    let cell = vec2<f32>(atan2(d.x,d.z)*(256.0/PI2),d.y*42.0);
    let i = u32(i32(floor(cell.x)) & 255);
    let j = u32(floor(cell.y)+43.0);
    var hash = (i+256u*j)*0x9e3779b9u;
    hash = (hash ^ (hash >> 16u))*0x7feb352du;
    hash ^= hash >> 15u;
    if ((hash & 3u) != 0u) {return vec3<f32>(0.0);}
    let jitter = vec2<f32>(f32((hash >> 8u)&255u),f32((hash >> 16u)&255u))/255.0;
    let delta = fract(cell)-0.2-0.6*jitter;
    let power = f32(hash >> 24u)/255.0;
    return vec3<f32>(0.72,0.86,1.0)*power*power*1.4*exp(-480.0*dot(delta,delta));
}
