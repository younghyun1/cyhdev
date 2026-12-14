//! Isotropic GGX visible-normal sampling using the spherical cap construction
//! of Dupuy and Benyoub. Work in world space by scaling tangent components.

use crate::rng::Rng;
use crate::vec3::V3;

fn stretch(v: V3, n: V3, alpha: f32) -> V3 {
    (v * alpha + n * ((1.0 - alpha) * v.dot(n))).norm()
}

/// Samples a microfacet visible to the incoming ray. The stretched view and
/// a uniform spherical cap direction define its halfway vector.
pub(crate) fn visible_normal(incoming: V3, n: V3, alpha: f32, rng: &mut Rng) -> V3 {
    let view = stretch(-incoming, n, alpha);
    let z = 1.0 - rng.f32().min(1.0 - f32::EPSILON) * (1.0 + view.dot(n).clamp(0.0, 1.0));
    let radius = (1.0 - z * z).max(0.0).sqrt();
    let (s, c) = (rng.f32() * std::f32::consts::TAU).sin_cos();
    let axis = if n.y.abs() < 0.99 {
        V3::new(0.0, 1.0, 0.0)
    } else {
        V3::new(1.0, 0.0, 0.0)
    };
    let t = axis.cross(n).norm();
    let cap = n * z + (t * c + n.cross(t) * s) * radius;
    stretch(view + cap, n, alpha)
}

/// Sampling the visible distribution cancels the incoming Smith masking
/// term. Only shadowing in the outgoing direction remains.
pub(crate) fn shadow(cosine: f32, alpha: f32) -> f32 {
    let a2 = alpha * alpha;
    2.0 * cosine / (cosine + (a2 + (1.0 - a2) * cosine * cosine).sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_facets_face_the_viewer_even_at_grazing_angles() {
        let n = V3::new(0.0, 1.0, 0.0);
        let mut rng = Rng(17);
        for alpha in [0.004, 0.2, 1.0] {
            for y in [0.0001, 0.4, 1.0] {
                let view = V3::new(1.0, y, 0.0).norm();
                for _ in 0..256 {
                    let m = visible_normal(-view, n, alpha, &mut rng);
                    assert!(m.dot(view) >= 0.0 && m.dot(n) >= 0.0);
                    assert!((m.len() - 1.0).abs() < 1e-5);
                }
                assert!((0.0..=1.0).contains(&shadow(y, alpha)));
            }
        }
    }
}
