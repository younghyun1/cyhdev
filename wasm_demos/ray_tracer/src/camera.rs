//! One orbit camera for CPU rays and GPU uniforms.

use crate::rng::Rng;
use crate::scene::Ray;
use crate::vec3::V3;

pub(crate) struct Camera {
    pub(crate) eye: V3,
    pub(crate) right: V3,
    pub(crate) up: V3,
    pub(crate) forward: V3,
    pub(crate) half_width: f32,
    pub(crate) half_height: f32,
    step_x: f32,
    step_y: f32,
}

pub(crate) const DISTANCE: f32 = 8.6;
pub(crate) const APERTURE: f32 = 0.028;

pub(crate) fn build_camera(w: u32, h: u32, yaw: f32, pitch: f32) -> Camera {
    // Fit the group horizontally on narrow displays and keep headroom on ultrawide ones.
    let aspect = w as f32 / h as f32;
    let half_height = (0.43 / aspect).max(0.28);
    let half_width = aspect * half_height;
    let target = V3::new(0.0, 1.18, 0.0);
    let eye = target
        + V3::new(
            pitch.cos() * yaw.sin(),
            pitch.sin(),
            pitch.cos() * yaw.cos(),
        ) * DISTANCE;
    let forward = (target - eye).norm();
    let right = forward.cross(V3::new(0.0, 1.0, 0.0)).norm();
    let up = right.cross(forward);
    Camera {
        eye,
        right,
        up,
        forward,
        half_width,
        half_height,
        step_x: 2.0 * half_width / w as f32,
        step_y: 2.0 * half_height / h as f32,
    }
}

pub(crate) fn make_ray(px: u32, py: u32, camera: &Camera, rng: &mut Rng) -> Ray {
    let fx = (px as f32 + rng.f32()) * camera.step_x - camera.half_width;
    let fy = camera.half_height - (py as f32 + rng.f32()) * camera.step_y;
    // The unnormalized ray has unit forward projection, so the focal plane is flat.
    let focus = (camera.forward + camera.right * fx + camera.up * fy) * DISTANCE;
    let (dx, dy) = rng.unit_disk();
    let offset = (camera.right * dx + camera.up * dy) * APERTURE;
    Ray {
        o: camera.eye + offset,
        d: (focus - offset).norm(),
    }
}

#[cfg(test)]
mod tests {
    use super::{APERTURE, build_camera};
    use crate::orbit::OrbitDrag;
    use crate::scene::SPHERES;

    #[test]
    fn opening_view_keeps_every_sphere_in_the_frame() {
        let orbit = OrbitDrag::initial();
        for (w, h) in [(390, 844), (640, 480), (1280, 720), (2560, 1080)] {
            let cam = build_camera(w, h, orbit.yaw(), orbit.pitch());
            for sphere in SPHERES {
                let offset = sphere.position() - cam.eye;
                let depth = offset.dot(cam.forward);
                for (axis, extent) in [(cam.right, cam.half_width), (cam.up, cam.half_height)] {
                    // Signed distances to the two frustum planes, allowing for lens jitter.
                    let margin = depth * extent - offset.dot(axis).abs();
                    assert!(margin > sphere.radius * (1.0 + extent * extent).sqrt() + APERTURE);
                }
            }
        }
    }

    #[test]
    fn dragging_to_the_lower_limit_keeps_the_lens_above_the_floor() {
        let mut orbit = OrbitDrag::initial();
        orbit.press(0.0, 0.0);
        orbit.moved(0.0, -5000.0, 1);
        let cam = build_camera(1280, 720, orbit.yaw(), orbit.pitch());
        assert!(cam.eye.y > APERTURE);
    }
}
