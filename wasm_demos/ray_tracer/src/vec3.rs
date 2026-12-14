//! Three-component vector used by the CPU path tracer for positions,
//! directions and colours.

use std::ops::{Add, Div, Mul, Neg, Sub};

#[derive(Clone, Copy)]
pub(crate) struct V3 {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) z: f32,
}

impl V3 {
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn uniform(self) -> [f32; 4] {
        [self.x, self.y, self.z, 0.0]
    }
    pub(crate) fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    pub(crate) fn splat(v: f32) -> Self {
        Self { x: v, y: v, z: v }
    }
    pub(crate) fn dot(self, b: Self) -> f32 {
        self.x * b.x + self.y * b.y + self.z * b.z
    }
    pub(crate) fn cross(self, b: Self) -> Self {
        Self {
            x: self.y * b.z - self.z * b.y,
            y: self.z * b.x - self.x * b.z,
            z: self.x * b.y - self.y * b.x,
        }
    }
    pub(crate) fn len(self) -> f32 {
        self.dot(self).sqrt()
    }
    pub(crate) fn norm(self) -> Self {
        let l = self.len();
        if l < 1e-10 { self } else { self * (1.0 / l) }
    }
    pub(crate) fn reflect(self, n: Self) -> Self {
        self - n * (2.0 * self.dot(n))
    }
    pub(crate) fn refract(self, n: Self, eta: f32) -> Self {
        let cos_i = (-self).dot(n).min(1.0);
        let r_perp = (self + n * cos_i) * eta;
        let r_par = n * -(1.0 - r_perp.dot(r_perp)).abs().sqrt();
        r_perp + r_par
    }
    pub(crate) fn max_comp(self) -> f32 {
        self.x.max(self.y.max(self.z))
    }
    pub(crate) fn clamp01(self) -> Self {
        Self {
            x: self.x.clamp(0.0, 1.0),
            y: self.y.clamp(0.0, 1.0),
            z: self.z.clamp(0.0, 1.0),
        }
    }
}

impl Add for V3 {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self {
            x: self.x + b.x,
            y: self.y + b.y,
            z: self.z + b.z,
        }
    }
}
impl Sub for V3 {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self {
            x: self.x - b.x,
            y: self.y - b.y,
            z: self.z - b.z,
        }
    }
}
impl Mul<f32> for V3 {
    type Output = Self;
    fn mul(self, s: f32) -> Self {
        Self {
            x: self.x * s,
            y: self.y * s,
            z: self.z * s,
        }
    }
}
impl Mul<V3> for V3 {
    type Output = Self;
    fn mul(self, b: Self) -> Self {
        Self {
            x: self.x * b.x,
            y: self.y * b.y,
            z: self.z * b.z,
        }
    }
}
impl Div<f32> for V3 {
    type Output = Self;
    fn div(self, s: f32) -> Self {
        self * (1.0 / s)
    }
}
impl Neg for V3 {
    type Output = Self;
    fn neg(self) -> Self {
        Self {
            x: -self.x,
            y: -self.y,
            z: -self.z,
        }
    }
}
