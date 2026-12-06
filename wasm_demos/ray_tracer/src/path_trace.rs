//! Light transport for the CPU path tracer: direct light sampling, material
//! scattering, and the tone mapping applied to accumulated radiance.

use crate::materials::get_mat;
use crate::rng::Rng;
use crate::scene::{EPS, Ray, checker, trace_scene};
use crate::vec3::V3;

const MAX_BOUNCE: u32 = 10;

// Next event estimation: sample the ceiling area light directly.
fn sample_light(p: V3, n: V3, rng: &mut Rng) -> V3 {
    let q = V3::new(-1.3, 5.6 - 0.02, -0.9)
        + V3::new(2.6, 0.0, 0.0) * rng.f32()
        + V3::new(0.0, 0.0, 1.8) * rng.f32();
    let to = q - p;
    let dist2 = to.dot(to);
    let dist = dist2.sqrt();
    let wi = to * (1.0 / dist);
    let cos_s = n.dot(wi);
    let cos_l = V3::new(0.0, -1.0, 0.0).dot(-wi);
    if cos_s <= 0.0 || cos_l <= 0.0 {
        return V3::splat(0.0);
    }
    let shadow = Ray {
        o: p + n * EPS,
        d: wi,
    };
    match trace_scene(&shadow) {
        Some(h) if h.mat_id == 3 => {
            let g = (cos_s * cos_l) / dist2;
            V3::new(18.0, 16.2, 12.6) * (g * 4.68 / std::f32::consts::PI)
        }
        _ => V3::splat(0.0),
    }
}

// ---- Fresnel ----
fn schlick(cosine: f32, ior: f32) -> f32 {
    let mut r0 = (1.0 - ior) / (1.0 + ior);
    r0 *= r0;
    r0 + (1.0 - r0) * (1.0 - cosine).powi(5)
}

// ---- Path trace ----
pub(crate) fn path_trace(primary: &Ray, rng: &mut Rng) -> (V3, u32) {
    let mut ray = Ray {
        o: primary.o,
        d: primary.d,
    };
    let mut throughput = V3::splat(1.0);
    let mut radiance = V3::splat(0.0);
    let mut rays = 0u32;
    let mut specular = true;

    for bounce in 0..MAX_BOUNCE {
        rays = rays.wrapping_add(1);
        let hit = match trace_scene(&ray) {
            Some(h) => h,
            None => break,
        };

        let mat = get_mat(hit.mat_id);

        // Emissive: main light (id 3) is covered by NEE on diffuse paths, so only
        // add it directly on specular/camera arrival to avoid double counting.
        if mat.kind == 3 {
            if specular || hit.mat_id != 3 {
                radiance = radiance + throughput * mat.albedo * mat.param;
            }
            break;
        }

        match mat.kind {
            0 => {
                // Diffuse + direct light sampling
                let albedo = if hit.mat_id == 9 {
                    checker(hit.pos)
                } else {
                    mat.albedo
                };
                radiance = radiance + throughput * albedo * sample_light(hit.pos, hit.normal, rng);
                ray.o = hit.pos + hit.normal * EPS;
                ray.d = rng.cos_hemisphere(hit.normal);
                throughput = throughput * albedo;
                specular = false;
            }
            1 => {
                // Metal
                let reflected = ray.d.norm().reflect(hit.normal);
                let fuzz = mat.param;
                ray.o = hit.pos + hit.normal * EPS;
                ray.d = (reflected
                    + V3::new(rng.f32() - 0.5, rng.f32() - 0.5, rng.f32() - 0.5) * fuzz)
                    .norm();
                if ray.d.dot(hit.normal) < 0.0 {
                    break;
                }
                throughput = throughput * mat.albedo;
                specular = true;
            }
            2 => {
                // Dielectric
                let ratio = if hit.front {
                    1.0 / mat.param
                } else {
                    mat.param
                };
                let unit = ray.d.norm();
                let cos_theta = (-unit).dot(hit.normal).min(1.0);
                let sin_theta = (1.0 - cos_theta * cos_theta).max(0.0).sqrt();
                let cannot_refract = ratio * sin_theta > 1.0;
                let should_reflect = schlick(cos_theta, ratio) > rng.f32();

                if cannot_refract || should_reflect {
                    ray.d = unit.reflect(hit.normal);
                } else {
                    ray.d = unit.refract(hit.normal, ratio);
                }
                ray.o = hit.pos + ray.d * EPS;
                specular = true;
            }
            _ => break,
        }

        // Russian roulette
        if bounce > 4 {
            let p = throughput.max_comp().max(0.05);
            if rng.f32() > p {
                break;
            }
            throughput = throughput / p;
        }
    }

    (radiance, rays)
}

// ---- Tone mapping (ACES) ----
pub(crate) fn tonemap(c: V3) -> V3 {
    let mapped = V3 {
        x: (c.x * (2.51 * c.x + 0.03)) / (c.x * (2.43 * c.x + 0.59) + 0.14),
        y: (c.y * (2.51 * c.y + 0.03)) / (c.y * (2.43 * c.y + 0.59) + 0.14),
        z: (c.z * (2.51 * c.z + 0.03)) / (c.z * (2.43 * c.z + 0.59) + 0.14),
    }
    .clamp01();
    V3 {
        x: mapped.x.powf(1.0 / 2.2),
        y: mapped.y.powf(1.0 / 2.2),
        z: mapped.z.powf(1.0 / 2.2),
    }
}
