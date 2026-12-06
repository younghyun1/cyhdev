//! The CPU path tracer's scene: a room, an area light, spheres and boxes,
//! and the ray intersections against them. The GPU shader holds the same
//! scene in WGSL.

use crate::vec3::V3;

pub(crate) struct Ray {
    pub(crate) o: V3,
    pub(crate) d: V3,
}

pub(crate) struct Hit {
    #[allow(dead_code)]
    pub(crate) t: f32,
    pub(crate) pos: V3,
    pub(crate) normal: V3,
    pub(crate) mat_id: u8,
    pub(crate) front: bool,
}

pub(crate) const EPS: f32 = 0.001;
const INF: f32 = 1e20;

// ---- Intersections ----
fn hit_sphere(center: V3, radius: f32, ray: &Ray, t_max: f32) -> Option<(f32, V3, bool)> {
    let oc = ray.o - center;
    let a = ray.d.dot(ray.d);
    let hb = oc.dot(ray.d);
    let c = oc.dot(oc) - radius * radius;
    let disc = hb * hb - a * c;
    if disc < 0.0 {
        return None;
    }
    let sq = disc.sqrt();
    let mut t = (-hb - sq) / a;
    if t < EPS || t > t_max {
        t = (-hb + sq) / a;
        if t < EPS || t > t_max {
            return None;
        }
    }
    let pos = ray.o + ray.d * t;
    let outward = (pos - center) / radius;
    let front = ray.d.dot(outward) < 0.0;
    let normal = if front { outward } else { -outward };
    Some((t, normal, front))
}

fn hit_quad(corner: V3, u: V3, v: V3, ray: &Ray, t_max: f32) -> Option<(f32, V3, bool)> {
    let n = u.cross(v);
    let normal = n.norm();
    let denom = normal.dot(ray.d);
    if denom.abs() < 1e-8 {
        return None;
    }
    let d = normal.dot(corner);
    let t = (d - normal.dot(ray.o)) / denom;
    if t < EPS || t > t_max {
        return None;
    }
    let p = ray.o + ray.d * t;
    let planar = p - corner;
    let n_sq = n.dot(n);
    let alpha = planar.cross(v).dot(n) / n_sq;
    let beta = u.cross(planar).dot(n) / n_sq;
    if alpha < 0.0 || alpha > 1.0 || beta < 0.0 || beta > 1.0 {
        return None;
    }
    let front = denom < 0.0;
    let norm = if front { normal } else { -normal };
    Some((t, norm, front))
}

pub(crate) fn trace_scene(ray: &Ray) -> Option<Hit> {
    let mut closest = INF;
    let mut result: Option<Hit> = None;
    const HW: f32 = 4.2;
    const HD: f32 = 3.0;
    const RH: f32 = 5.6;

    macro_rules! check {
        ($test:expr, $mat:expr) => {
            if let Some((t, normal, front)) = $test {
                if t < closest {
                    closest = t;
                    result = Some(Hit {
                        t,
                        pos: ray.o + ray.d * t,
                        normal,
                        mat_id: $mat,
                        front,
                    });
                }
            }
        };
    }

    // Room shell
    check!(
        hit_quad(
            V3::new(-HW, 0.0, -HD),
            V3::new(2.0 * HW, 0.0, 0.0),
            V3::new(0.0, 0.0, 2.0 * HD),
            ray,
            closest
        ),
        9
    );
    check!(
        hit_quad(
            V3::new(-HW, RH, -HD),
            V3::new(2.0 * HW, 0.0, 0.0),
            V3::new(0.0, 0.0, 2.0 * HD),
            ray,
            closest
        ),
        10
    );
    check!(
        hit_quad(
            V3::new(-HW, 0.0, -HD),
            V3::new(2.0 * HW, 0.0, 0.0),
            V3::new(0.0, RH, 0.0),
            ray,
            closest
        ),
        11
    );
    check!(
        hit_quad(
            V3::new(-HW, 0.0, -HD),
            V3::new(0.0, 0.0, 2.0 * HD),
            V3::new(0.0, RH, 0.0),
            ray,
            closest
        ),
        1
    );
    check!(
        hit_quad(
            V3::new(HW, 0.0, -HD),
            V3::new(0.0, 0.0, 2.0 * HD),
            V3::new(0.0, RH, 0.0),
            ray,
            closest
        ),
        2
    );
    // Area light
    check!(
        hit_quad(
            V3::new(-1.3, RH - 0.02, -0.9),
            V3::new(2.6, 0.0, 0.0),
            V3::new(0.0, 0.0, 1.8),
            ray,
            closest
        ),
        3
    );
    // Spheres
    check!(hit_sphere(V3::new(1.5, 1.0, 0.2), 1.0, ray, closest), 5);
    check!(hit_sphere(V3::new(-1.8, 0.8, -0.4), 0.8, ray, closest), 4);
    check!(hit_sphere(V3::new(2.7, 0.42, -1.6), 0.42, ray, closest), 8);
    check!(hit_sphere(V3::new(-1.5, 0.55, 1.5), 0.55, ray, closest), 6);
    check!(hit_sphere(V3::new(0.2, 0.35, 1.9), 0.35, ray, closest), 7);
    check!(hit_sphere(V3::new(-3.0, 0.3, 1.4), 0.3, ray, closest), 16);
    // Boxes (metal pillar + diffuse riser)
    check!(
        hit_box(
            V3::new(-3.2, 0.0, -2.4),
            V3::new(-2.4, 2.2, -1.6),
            ray,
            closest
        ),
        14
    );
    check!(
        hit_box(V3::new(2.0, 0.0, 1.4), V3::new(2.8, 0.5, 2.2), ray, closest),
        15
    );
    let _ = closest;
    result
}

fn hit_box(bmin: V3, bmax: V3, ray: &Ray, t_max: f32) -> Option<(f32, V3, bool)> {
    let inv = V3::new(1.0 / ray.d.x, 1.0 / ray.d.y, 1.0 / ray.d.z);
    let t0 = (bmin - ray.o) * inv;
    let t1 = (bmax - ray.o) * inv;
    let tsmall = V3::new(t0.x.min(t1.x), t0.y.min(t1.y), t0.z.min(t1.z));
    let tbig = V3::new(t0.x.max(t1.x), t0.y.max(t1.y), t0.z.max(t1.z));
    let tn = tsmall.x.max(tsmall.y).max(tsmall.z);
    let tf = tbig.x.min(tbig.y).min(tbig.z);
    if tn > tf || tf < EPS {
        return None;
    }
    let (t, on_far) = if tn < EPS { (tf, true) } else { (tn, false) };
    if t < EPS || t > t_max {
        return None;
    }
    let mut n = if !on_far {
        if tn == tsmall.x {
            V3::new(-ray.d.x.signum(), 0.0, 0.0)
        } else if tn == tsmall.y {
            V3::new(0.0, -ray.d.y.signum(), 0.0)
        } else {
            V3::new(0.0, 0.0, -ray.d.z.signum())
        }
    } else if tf == tbig.x {
        V3::new(ray.d.x.signum(), 0.0, 0.0)
    } else if tf == tbig.y {
        V3::new(0.0, ray.d.y.signum(), 0.0)
    } else {
        V3::new(0.0, 0.0, ray.d.z.signum())
    };
    let front = ray.d.dot(n) < 0.0;
    if !front {
        n = -n;
    }
    Some((t, n, front))
}

pub(crate) fn checker(p: V3) -> V3 {
    let ix = (p.x * 0.7).floor() as i32;
    let iz = (p.z * 0.7).floor() as i32;
    if (ix + iz) & 1 == 0 {
        V3::new(0.82, 0.80, 0.76)
    } else {
        V3::new(0.18, 0.19, 0.22)
    }
}
