// A visible crossing consumes one of the path's existing bounces. The reverse
// side shows the rim alone so the geometry remains accessible while orbiting.
struct Crossing {
    glow: vec3<f32>,
    exit_dir: vec3<f32>,
    crossed: bool,
};

const RIGHT = vec3<f32>(0.87758255,0.0,-0.47942555);
const OUT = vec3<f32>(0.47942555,0.0,0.87758255);
const UP = vec3<f32>(0.0,1.0,0.0);

fn portal(ro: vec3<f32>, rd: vec3<f32>, limit: f32) -> Crossing {
    var result: Crossing;
    let dz = dot(rd,OUT);
    if (abs(dz) < EPS) { return result; }
    let t = (-4.35-dot(ro,OUT))/dz;
    if (t < EPS || t >= limit) { return result; }
    let p = ro+rd*t;
    let q = vec2<f32>(dot(p,RIGHT),p.y-2.27);
    let r = length(q);
    if (r > 3.0) { return result; }
    let gap = abs(r-2.06);
    let angle = atan2(q.y,q.x);
    let colour = 0.54 + cos(angle + vec3<f32>(0.7,2.8,4.9))*0.46;
    let core = 5.0*exp(-max(0.0,gap-0.024)*160.0)+0.45*exp(-gap*7.0);
    let arc = 2.4*exp(-abs(r-2.23)*100.0)*(0.5+0.5*cos(angle*12.0));
    result.glow = colour*core + vec3<f32>(1.0,0.45,0.10)*arc;
    if (dz < 0.0 && r < 2.06) {
        let uv = vec2<f32>(dot(rd,RIGHT),rd.y)/(-dz)+vec2<f32>(0.0,0.04)+0.14*q;
        let twist = 2.32+0.23*r*r;
        let s = sin(twist);
        let c = cos(twist);
        result.exit_dir = normalize(RIGHT*(uv.x*c-uv.y*s)+UP*(uv.x*s+uv.y*c-0.13)-OUT);
        result.crossed = true;
    }
    return result;
}
