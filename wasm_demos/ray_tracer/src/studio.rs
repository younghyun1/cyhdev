//! Lighting for the open studio. Keep the analytic lights in sync with lighting.wgsl.

use crate::rng::Rng;
use crate::scene::{EPS, Ray, occluded};
use crate::vec3::V3;

const LIGHT: V3 = V3 {
    x: 13.0,
    y: 11.5,
    z: 9.5,
};
const CORNER: V3 = V3 {
    x: -4.0,
    y: 5.4,
    z: 0.6,
};
const WIDTH: f32 = 3.8;
const DEPTH: f32 = 2.8;

pub(crate) fn direct(p: V3, n: V3, rng: &mut Rng) -> V3 {
    let q = CORNER + V3::new(WIDTH * rng.f32(), 0.0, DEPTH * rng.f32());
    let to = q - p;
    let dist2 = to.dot(to);
    let dist = dist2.sqrt();
    let wi = to / dist;
    let cos = n.dot(wi);
    if cos <= 0.0
        || occluded(
            &Ray {
                o: p + n * EPS,
                d: wi,
            },
            dist,
        )
    {
        return V3::splat(0.0);
    }
    LIGHT * (cos * wi.y * WIDTH * DEPTH / (dist2 * std::f32::consts::PI))
}

// Diffuse paths already sample the key light explicitly. Only specular
// rays see the softbox. Keep the rig out of the camera on tall screens.
pub(crate) fn environment(ray: &Ray, show_key: bool) -> V3 {
    let d = ray.d;
    if show_key && d.y > EPS {
        let p = ray.o + d * ((CORNER.y - ray.o.y) / d.y) - CORNER;
        if (0.0..WIDTH).contains(&p.x) && (0.0..DEPTH).contains(&p.z) {
            return LIGHT;
        }
    }
    let horizon = (-d.y.abs() * 13.0).exp();
    let rim = (d.x * 0.92 + d.y * 0.38).max(0.0).powi(16);
    let fill = (d.z * 0.86 + d.y * 0.5).max(0.0).powi(5);
    let strip = (-d.x * 0.96 + d.y * 0.28).max(0.0).powi(28);
    V3::new(0.012, 0.020, 0.046)
        + V3::new(0.06, 0.145, 0.215) * horizon
        + V3::new(1.0, 1.85, 2.5) * rim
        + V3::new(0.68, 0.48, 0.33) * fill
        + V3::new(4.8, 2.45, 1.0) * strip
}

// A thin luminous hoop behind the group. Evaluate only the visible segment
// of each path so the glow follows reflections, refraction and occlusion.
pub(crate) fn hoop(ray: &Ray, limit: f32) -> V3 {
    if ray.d.z.abs() < EPS {
        return V3::splat(0.0);
    }
    let t = (-1.84 - ray.o.z) / ray.d.z;
    if t < EPS || t >= limit {
        return V3::splat(0.0);
    }
    let p = ray.o + ray.d * t;
    let r = ((p.x + 1.03).powi(2) + (p.y - 1.54).powi(2)).sqrt();
    let distance = ((r - 1.45).abs() - 0.032).max(0.0);
    let intensity = 7.0 * (-distance * 150.0).exp() + 0.48 * (-distance * 9.0).exp();
    V3::new(1.0, 0.47, 0.15) * intensity
}

pub(crate) fn floor_color(p: V3) -> V3 {
    let r = (p.x * p.x + p.z * p.z).sqrt();
    let tick = (2.82..3.02).contains(&r) && {
        let angle = p.z.atan2(p.x);
        (angle * 60.0).sin().abs() < 0.15 && (r > 2.93 || (angle * 12.0).sin().abs() < 0.05)
    };
    if tick || (r - 3.02).abs() < 0.012 || (r - 3.11).abs() < 0.006 {
        V3::new(0.40, 0.22, 0.08)
    } else {
        V3::new(0.042, 0.079, 0.103)
    }
}
