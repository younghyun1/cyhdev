//! Random sampling for the CPU path tracer.

use crate::vec3::V3;

/// PCG generator; the wrapped value is the per-pixel state carried between samples.
pub(crate) struct Rng(pub(crate) u32);

impl Rng {
    fn next_u32(&mut self) -> u32 {
        let old = self.0;
        self.0 = old.wrapping_mul(747796405).wrapping_add(2891336453);
        let word = ((old >> ((old >> 28).wrapping_add(4))) ^ old).wrapping_mul(277803737);
        (word >> 22) ^ word
    }
    pub(crate) fn f32(&mut self) -> f32 {
        self.next_u32() as f32 / 4294967296.0
    }
    pub(crate) fn unit_disk(&mut self) -> (f32, f32) {
        let r = self.f32().sqrt();
        let a = self.f32() * std::f32::consts::TAU;
        (r * a.cos(), r * a.sin())
    }
    pub(crate) fn cos_hemisphere(&mut self, n: V3) -> V3 {
        let r1 = self.f32();
        let r2 = self.f32();
        let phi = std::f32::consts::TAU * r1;
        let cos_theta = r2.sqrt();
        let sin_theta = (1.0 - r2).sqrt();
        let up = if n.y.abs() > 0.99 {
            V3::new(1.0, 0.0, 0.0)
        } else {
            V3::new(0.0, 1.0, 0.0)
        };
        let t = up.cross(n).norm();
        let b = n.cross(t);
        (t * phi.cos() * sin_theta + b * phi.sin() * sin_theta + n * cos_theta).norm()
    }
}
