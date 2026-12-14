//! The aperture at the back of the studio rotates incoming rays and sends
//! them back across the stage. Each crossing consumes one path bounce.

use crate::scene::{EPS, Ray};
use crate::vec3::V3;

const RIGHT: V3 = V3 {
    x: 0.87758255,
    y: 0.0,
    z: -0.47942555,
};
const OUT: V3 = V3 {
    x: 0.47942555,
    y: 0.0,
    z: 0.87758255,
};
const UP: V3 = V3 {
    x: 0.0,
    y: 1.0,
    z: 0.0,
};
const RADIUS: f32 = 2.06;

pub(crate) struct Portal {
    pub(crate) glow: V3,
    pub(crate) exit: Option<Ray>,
}

pub(crate) fn cross(ray: &Ray, limit: f32) -> Option<Portal> {
    let dz = ray.d.dot(OUT);
    if dz.abs() < EPS {
        return None;
    }
    let t = (-4.35 - ray.o.dot(OUT)) / dz;
    if t < EPS || t >= limit {
        return None;
    }
    let p = ray.o + ray.d * t;
    let x = p.dot(RIGHT);
    let y = p.y - 2.27;
    let r = (x * x + y * y).sqrt();
    if r > 3.0 {
        return None;
    }
    let gap = (r - RADIUS).abs();
    let angle = y.atan2(x);
    let colour = V3::new(0.54, 0.54, 0.54)
        + V3::new(
            (angle + 0.7).cos(),
            (angle + 2.8).cos(),
            (angle + 4.9).cos(),
        ) * 0.46;
    let core = 5.0 * (-(gap - 0.024).max(0.0) * 160.0).exp() + 0.45 * (-gap * 7.0).exp();
    let arc = 2.4 * (-((r - 2.23).abs()) * 100.0).exp() * (0.5 + 0.5 * (angle * 12.0).cos());
    let glow = colour * core + V3::new(1.0, 0.45, 0.10) * arc;
    // Leave the back open so orbiting behind the aperture still shows the stage.
    let exit = if dz < 0.0 && r < RADIUS {
        let u = ray.d.dot(RIGHT) / (-dz) + 0.14 * x;
        let v = ray.d.y / (-dz) + 0.04 + 0.14 * y;
        let (s, c) = (2.32 + 0.23 * r * r).sin_cos();
        Some(Ray {
            o: OUT * 8.2 + UP * 2.48,
            d: (RIGHT * (u * c - v * s) + UP * (u * s + v * c - 0.13) - OUT).norm(),
        })
    } else {
        None
    };
    Some(Portal { glow, exit })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unobstructed_rays_enter_the_front() -> Result<(), &'static str> {
        let ray = Ray {
            o: UP * 2.27,
            d: -OUT,
        };
        assert!(cross(&ray, 4.0).is_none());
        let gate = cross(&ray, 5.0).ok_or("gate missed")?;
        let exit = gate.exit.ok_or("front face did not transfer ray")?;
        assert!(exit.o.dot(OUT) > 8.0 && exit.d.dot(OUT) < 0.0);
        assert!((exit.d.len() - 1.0).abs() < 1e-5);
        let back = Ray {
            o: UP * 2.27 - OUT * 6.0,
            d: OUT,
        };
        assert!(cross(&back, 5.0).ok_or("back missed")?.exit.is_none());
        assert!(cross(&Ray { o: ray.o, d: UP }, 10.0).is_none());
        Ok(())
    }

    #[test]
    fn luminous_rim_surrounds_the_opening() -> Result<(), &'static str> {
        let ray = Ray {
            o: UP * 2.27 + RIGHT * (RADIUS + 0.01),
            d: -OUT,
        };
        let gate = cross(&ray, 6.0).ok_or("missing rim")?;
        assert!(gate.glow.max_comp() > 2.0);
        assert!(gate.exit.is_none());
        Ok(())
    }
}
