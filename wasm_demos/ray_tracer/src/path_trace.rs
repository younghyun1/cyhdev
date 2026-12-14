//! Light transport and tone mapping for the CPU fallback.

use crate::rng::Rng;
use crate::scene::{DIFFUSE, EPS, GLASS, METAL, Ray, trace_scene};
use crate::studio::{direct, environment, floor_color, hoop};
use crate::vec3::V3;

const MAX_BOUNCE: u32 = 10;

fn schlick(cosine: f32, ior: f32) -> f32 {
    let r0 = ((1.0 - ior) / (1.0 + ior)).powi(2);
    r0 + (1.0 - r0) * (1.0 - cosine).powi(5)
}

fn glossy(direction: V3, normal: V3, spread: f32, rng: &mut Rng) -> V3 {
    let jitter = V3::new(rng.f32() - 0.5, rng.f32() - 0.5, rng.f32() - 0.5);
    (direction.reflect(normal) + jitter * spread).norm()
}

pub(crate) fn path_trace(primary: &Ray, rng: &mut Rng) -> (V3, u32) {
    let mut ray = Ray {
        o: primary.o,
        d: primary.d,
    };
    let mut throughput = V3::splat(1.0);
    let mut radiance = V3::splat(0.0);
    let mut rays = 0;
    let mut specular = false;

    for bounce in 0..MAX_BOUNCE {
        rays += 1;
        let hit = match trace_scene(&ray) {
            Some(h) => h,
            None => {
                radiance = radiance
                    + throughput * (hoop(&ray, f32::INFINITY) + environment(&ray, specular));
                break;
            }
        };
        radiance = radiance + throughput * hoop(&ray, hit.t);
        let p = ray.o + ray.d * hit.t;
        let n = hit.normal;
        let cosine = (-ray.d).dot(n).clamp(0.0, 1.0);
        ray.o = p + n * EPS;
        specular = true;
        if let Some(sphere) = hit.sphere {
            let [r, g, b] = sphere.color;
            let tint = V3::new(r, g, b);
            match sphere.kind {
                DIFFUSE => {
                    throughput = throughput * tint;
                    radiance = radiance + throughput * direct(p, n, rng);
                    ray.d = rng.cos_hemisphere(n);
                    specular = false;
                }
                METAL => {
                    ray.d = glossy(ray.d, n, sphere.param, rng);
                    if ray.d.dot(n) <= 0.0 {
                        break;
                    }
                    throughput =
                        throughput * (tint + (V3::splat(1.0) - tint) * (1.0 - cosine).powi(5));
                }
                GLASS => {
                    // Beer-Lambert absorption applies only to the distance travelled inside.
                    if !hit.front {
                        throughput = throughput
                            * V3::new((-r * hit.t).exp(), (-g * hit.t).exp(), (-b * hit.t).exp());
                    }
                    let ratio = if hit.front {
                        1.0 / sphere.param
                    } else {
                        sphere.param
                    };
                    if ratio * ratio * (1.0 - cosine * cosine) > 1.0
                        || schlick(cosine, ratio) > rng.f32()
                    {
                        ray.d = ray.d.reflect(n);
                    } else {
                        ray.d = ray.d.refract(n, ratio).norm();
                        ray.o = p - n * EPS;
                    }
                }
                _ => break,
            }
        } else {
            // Directly light the slate base and continue through the glossy top coat.
            let coat = 0.14 + 0.86 * (1.0 - cosine).powi(5);
            radiance = radiance + throughput * floor_color(p) * direct(p, n, rng) * (1.0 - coat);
            throughput = throughput * coat;
            ray.d = glossy(ray.d, n, 0.028, rng);
            ray.d.y = ray.d.y.abs();
        }
        if bounce > 4 {
            let probability = throughput.max_comp().clamp(0.05, 1.0);
            if rng.f32() > probability {
                break;
            }
            throughput = throughput / probability;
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

#[cfg(test)]
mod tests {
    use super::{MAX_BOUNCE, path_trace, tonemap};
    use crate::camera::{build_camera, make_ray};
    use crate::rng::Rng;

    #[test]
    fn orbit_views_render_finite_radiance_and_contrast() {
        let mut rng = Rng(42);
        for (yaw, pitch) in [
            (0.5, 0.19),
            (std::f32::consts::FRAC_PI_2, 1.3),
            (std::f32::consts::PI, 0.0),
            (-1.5, 0.5),
        ] {
            let camera = build_camera(64, 36, yaw, pitch);
            let mut dark = 1.0_f32;
            let mut bright = 0.0_f32;
            for y in 0..36 {
                for x in 0..64 {
                    let ray = make_ray(x, y, &camera, &mut rng);
                    let (color, rays) = path_trace(&ray, &mut rng);
                    assert!((1..=MAX_BOUNCE).contains(&rays));
                    for channel in [color.x, color.y, color.z] {
                        assert!(channel.is_finite() && channel >= 0.0);
                    }
                    let level = tonemap(color).max_comp();
                    dark = dark.min(level);
                    bright = bright.max(level);
                }
            }
            assert!(bright - dark > 0.5);
        }
    }
}
