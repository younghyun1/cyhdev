//! Studio geometry shared by the CPU tracer and the GPU uniform buffer.

use crate::columns::{self, COLUMNS};
use crate::finishes::{COPPER, FILM, GOLD, MALACHITE, MARBLE, SILVER};
use crate::vec3::V3;

pub(crate) struct Ray {
    pub(crate) o: V3,
    pub(crate) d: V3,
}

pub(crate) struct Hit {
    pub(crate) t: f32,
    pub(crate) normal: V3,
    pub(crate) front: bool,
    pub(crate) surface: Surface,
}

pub(crate) enum Surface {
    Floor,
    Column(f32),
    Ball(Sphere),
}

pub(crate) const EPS: f32 = 0.001;
pub(crate) const DIFFUSE: u32 = 0;
pub(crate) const METAL: u32 = 1;
pub(crate) const GLASS: u32 = 2;

/// Three 16-byte rows, matching Sphere in trace.wgsl.
#[repr(C)]
#[derive(Clone, Copy)]
#[cfg_attr(target_arch = "wasm32", derive(bytemuck::Pod, bytemuck::Zeroable))]
pub(crate) struct Sphere {
    pub(crate) center: [f32; 3],
    pub(crate) radius: f32,
    pub(crate) color: [f32; 3],
    pub(crate) param: f32,
    pub(crate) kind: u32,
    pub(crate) finish: u32,
    padding: [u32; 2],
}

const fn sphere(x: f32, z: f32, radius: f32, color: [f32; 3], kind: u32, param: f32) -> Sphere {
    Sphere {
        center: [x, radius, z],
        radius,
        color,
        param,
        kind,
        finish: 0,
        padding: [0; 2],
    }
}

const fn on_column(index: usize, radius: f32, color: [f32; 3], kind: u32) -> Sphere {
    let [x, z, _, h] = COLUMNS[index];
    let mut ball = sphere(x, z, radius, color, kind, 0.006);
    ball.center[1] += h;
    ball
}

// Metal uses GGX slope roughness. Glass uses index of refraction and absorption per unit.
pub(crate) const SPHERES: [Sphere; 9] = [
    sphere(-0.99, -0.35, 1.12, GOLD, METAL, 0.007).coated(FILM),
    sphere(1.2, 0.21, 0.94, [0.15, 0.56, 0.095], GLASS, 1.50),
    sphere(-2.19, 0.78, 0.54, [0.82, 0.065, 0.026], DIFFUSE, 0.0).coated(MALACHITE),
    sphere(-0.25, 1.21, 0.40, [0.97, 0.84, 0.98], DIFFUSE, 0.0).coated(MARBLE),
    sphere(0.68, 1.53, 0.205, GOLD, METAL, 0.004),
    sphere(2.61, -0.72, 0.48, SILVER, METAL, 0.018),
    on_column(2, 0.245, COPPER, METAL),
    on_column(6, 0.28, [0.88, 0.69, 0.45], DIFFUSE),
    on_column(8, 0.18, [0.88, 0.10, 0.04], DIFFUSE),
];

impl Sphere {
    const fn coated(mut self, finish: u32) -> Self {
        self.finish = finish;
        self
    }
    pub(crate) fn position(&self) -> V3 {
        V3::new(self.center[0], self.center[1], self.center[2])
    }

    // All directions are unit length, including the shadow rays.
    fn intersect(&self, ray: &Ray, limit: f32) -> Option<f32> {
        let oc = ray.o - self.position();
        let hb = oc.dot(ray.d);
        let disc = hb * hb - (oc.dot(oc) - self.radius * self.radius);
        if disc < 0.0 {
            return None;
        }
        let root = disc.sqrt();
        let near = -hb - root;
        let t = if near < EPS { -hb + root } else { near };
        (t >= EPS && t < limit).then_some(t)
    }
}

pub(crate) fn occluded(ray: &Ray, distance: f32) -> bool {
    SPHERES.iter().any(|s| s.intersect(ray, distance).is_some())
        || COLUMNS
            .iter()
            .any(|&c| columns::intersect(ray, c, distance).is_some())
}

pub(crate) fn trace_scene(ray: &Ray) -> Option<Hit> {
    let mut result = None;
    let mut closest = f32::INFINITY;
    if ray.d.y < 0.0 {
        let t = -ray.o.y / ray.d.y;
        if t >= EPS {
            closest = t;
            result = Some(Hit {
                t,
                normal: V3::new(0.0, 1.0, 0.0),
                front: true,
                surface: Surface::Floor,
            });
        }
    }
    for sphere in SPHERES {
        if let Some(t) = sphere.intersect(ray, closest) {
            let outward = (ray.o + ray.d * t - sphere.position()).norm();
            let front = ray.d.dot(outward) < 0.0;
            closest = t;
            result = Some(Hit {
                t,
                normal: if front { outward } else { -outward },
                front,
                surface: Surface::Ball(sphere),
            });
        }
    }
    for c in COLUMNS {
        if let Some((t, normal)) = columns::intersect(ray, c, closest) {
            closest = t;
            result = Some(Hit {
                t,
                normal,
                front: true,
                surface: Surface::Column(c[3]),
            });
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{GLASS, Ray, SPHERES, occluded, trace_scene};
    use crate::vec3::V3;

    #[test]
    fn spheres_rest_on_the_floor_or_columns_without_overlapping() {
        for (index, sphere) in SPHERES.iter().enumerate() {
            assert!(
                sphere.center[1] == sphere.radius
                    || super::COLUMNS
                        .iter()
                        .any(|&[x, z, _, h]| sphere.center == [x, h + sphere.radius, z])
            );
            for other in &SPHERES[..index] {
                assert!(
                    (other.position() - sphere.position()).len() > other.radius + sphere.radius
                );
            }
        }
    }

    #[test]
    fn glass_exit_uses_the_far_root_and_inward_normal() -> Result<(), &'static str> {
        let glass = SPHERES
            .iter()
            .find(|s| s.kind == GLASS)
            .ok_or("missing glass")?;
        let ray = Ray {
            o: glass.position(),
            d: V3::new(0.0, 1.0, 0.0),
        };
        let hit = trace_scene(&ray).ok_or("missing exit")?;
        assert!(!hit.front);
        assert!((hit.t - glass.radius).abs() < 1e-5);
        assert!(hit.normal.dot(ray.d) < -0.999);
        assert!(!occluded(&ray, glass.radius * 0.5));
        assert!(occluded(&ray, glass.radius * 1.5));
        Ok(())
    }
}
