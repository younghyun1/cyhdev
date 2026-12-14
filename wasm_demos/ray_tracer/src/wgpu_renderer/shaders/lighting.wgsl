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
    let horizon = exp(-abs(rd.y) * 13.0);
    let rim = pow(max(rd.x * 0.92 + rd.y * 0.38, 0.0), 16.0);
    let fill = pow(max(rd.z * 0.86 + rd.y * 0.5, 0.0), 5.0);
    let strip = pow(max(-rd.x * 0.96 + rd.y * 0.28, 0.0), 28.0);
    return vec3<f32>(0.012, 0.020, 0.046)
        + vec3<f32>(0.06, 0.145, 0.215) * horizon
        + vec3<f32>(1.0, 1.85, 2.5) * rim
        + vec3<f32>(0.68, 0.48, 0.33) * fill
        + vec3<f32>(4.8, 2.45, 1.0) * strip;
}

fn hoop(ro: vec3<f32>, rd: vec3<f32>, limit: f32) -> vec3<f32> {
    if (abs(rd.z) < EPS) { return vec3<f32>(0.0); }
    let t = (-1.84 - ro.z) / rd.z;
    if (t < EPS || t >= limit) { return vec3<f32>(0.0); }
    let r = length((ro + rd * t).xy - vec2<f32>(-1.03, 1.54));
    let gap = max(abs(r - 1.45) - 0.032, 0.0);
    let intensity = 7.0 * exp(-gap * 150.0) + 0.48 * exp(-gap * 9.0);
    return vec3<f32>(1.0, 0.47, 0.15) * intensity;
}

fn floor_color(p: vec3<f32>) -> vec3<f32> {
    let r = length(p.xz);
    var tick = false;
    if (r >= 2.82 && r < 3.02) {
        let angle = atan2(p.z,p.x);
        tick = abs(sin(angle*60.0)) < 0.15 && (r > 2.93 || abs(sin(angle*12.0)) < 0.05);
    }
    let brass = tick || abs(r - 3.02) < 0.012 || abs(r - 3.11) < 0.006;
    return select(vec3<f32>(0.042, 0.079, 0.103), vec3<f32>(0.40, 0.22, 0.08), brass);
}
