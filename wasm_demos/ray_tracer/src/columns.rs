//! Capped columns, each described by floor coordinates, radius and height.
//! They are opaque and rest on the floor, so only entry faces are visible.

use crate::scene::{EPS, Ray};
use crate::vec3::V3;

pub(crate) const COLUMNS: [[f32; 4]; 10] = [
    [-3.36, 1.18, 0.24, 0.98],
    [-3.34, 0.47, 0.30, 1.47],
    [-3.35, -0.32, 0.32, 2.28],
    [-3.13, -1.19, 0.35, 1.86],
    [-2.67, -2.01, 0.25, 1.32],
    [0.50, -3.02, 0.31, 1.70],
    [1.27, -3.08, 0.32, 2.65],
    [2.10, -2.91, 0.30, 2.14],
    [2.82, -2.55, 0.26, 1.54],
    [3.33, -1.93, 0.24, 0.91],
];

pub(crate) fn intersect(ray: &Ray, column: [f32; 4], limit: f32) -> Option<(f32, V3)> {
    let [x, z, r, h] = column;
    let offset = V3::new(ray.o.x - x, 0.0, ray.o.z - z);
    let d = V3::new(ray.d.x, 0.0, ray.d.z);
    if ray.d.y < 0.0 && ray.o.y > h {
        let t = (h - ray.o.y) / ray.d.y;
        if t >= limit {
            return None;
        }
        let cap = offset + d * t;
        if t >= EPS && cap.dot(cap) <= r * r {
            return Some((t, V3::new(0.0, 1.0, 0.0)));
        }
    }
    let a = d.dot(d);
    let b = offset.dot(d);
    let disc = b * b - a * (offset.dot(offset) - r * r);
    if a < 1e-8 || b >= 0.0 || disc < 0.0 {
        return None;
    }
    let t = (-b - disc.sqrt()) / a;
    if t < EPS || t >= limit || !(0.0..=h).contains(&(ray.o.y + ray.d.y * t)) {
        return None;
    }
    Some((t, (offset + d * t).norm()))
}

pub(crate) fn finish(y: f32, height: f32) -> V3 {
    let rim = (height - y).min(y);
    if rim < 0.044 || (rim - 0.10).abs() < 0.009 {
        V3::new(0.96, 0.50, 0.14)
    } else {
        V3::new(0.12, 0.30, 0.42)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn column_cap_side_and_shadow_distance() -> Result<(), &'static str> {
        let c = [0.0, 0.0, 0.5, 1.5];
        let mut ray = Ray {
            o: V3::new(0.0, 3.0, 0.0),
            d: V3::new(0.0, -1.0, 0.0),
        };
        let (t, n) = intersect(&ray, c, 5.0).ok_or("missed cap")?;
        assert_eq!((t, n.y), (1.5, 1.0));
        ray.o = V3::new(2.0, 1.0, 0.0);
        ray.d = V3::new(-1.0, 0.0, 0.0);
        let (t, n) = intersect(&ray, c, 5.0).ok_or("missed side")?;
        assert_eq!((t, n.x), (1.5, 1.0));
        assert!(intersect(&ray, c, 1.49).is_none());
        ray.o.y = 2.0;
        assert!(intersect(&ray, c, 5.0).is_none());
        Ok(())
    }
}
