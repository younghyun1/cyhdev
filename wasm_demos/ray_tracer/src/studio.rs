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
    let arc = d.y - 0.11 - 0.042 * (d.x * 7.0 + d.z * 2.0).sin();
    let aurora = V3::new(0.002, 0.024, 0.042) * (-arc * arc * 90.0).exp();
    let horizon = (-d.y.abs() * 13.0).exp();
    let rim = (d.x * 0.92 + d.y * 0.38).max(0.0).powi(16);
    let fill = (d.z * 0.86 + d.y * 0.5).max(0.0).powi(5);
    let strip = (-d.x * 0.96 + d.y * 0.28).max(0.0).powi(28);
    stars(d)
        + aurora
        + V3::new(0.005, 0.003, 0.022)
        + V3::new(0.075, 0.032, 0.161) * horizon
        + V3::new(0.4, 1.85, 2.8) * rim
        + V3::new(0.68, 0.48, 0.33) * fill
        + V3::new(4.5, 1.2, 1.7) * strip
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
        crate::finishes::tile(p)
    }
}

// Stable spherical cells keep the stars fixed as the camera moves. The
// longitude wraps at 256 cells, including the jitter of each star centre.
fn stars(d: V3) -> V3 {
    let x = d.x.atan2(d.z) * (256.0 / std::f32::consts::TAU);
    let y = d.y * 42.0;
    let i = (x.floor() as i32 & 255) as u32;
    let j = (y.floor() as i32 + 43) as u32;
    let mut hash = (i + 256 * j).wrapping_mul(0x9e37_79b9);
    hash = (hash ^ (hash >> 16)).wrapping_mul(0x7feb_352d);
    hash ^= hash >> 15;
    if hash & 3 != 0 {
        return V3::splat(0.0);
    }
    let dx = x - x.floor() - 0.2 - 0.6 * ((hash >> 8) & 255) as f32 / 255.0;
    let dy = y - y.floor() - 0.2 - 0.6 * ((hash >> 16) & 255) as f32 / 255.0;
    let power = (hash >> 24) as f32 / 255.0;
    V3::new(0.72, 0.86, 1.0) * power * power * 1.4 * (-480.0 * (dx * dx + dy * dy)).exp()
}
