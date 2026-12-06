//! Orbit camera of the CPU path tracer and the primary rays it casts.

use crate::rng::Rng;
use crate::scene::Ray;
use crate::vec3::V3;

pub(crate) struct Camera {
    eye: V3,
    right: V3,
    up: V3,
    forward: V3,
    ndc_bias_x: f32,
    ndc_bias_y: f32,
    ndc_scale_x: f32,
    ndc_scale_y: f32,
    focus_dist: f32,
    aperture: f32,
}

pub(crate) fn build_camera(w: u32, h: u32, yaw: f32, pitch: f32) -> Camera {
    let aspect = w as f32 / h as f32;
    let fov_scale = (62.0_f32.to_radians() * 0.5).tan();
    let target = V3::new(0.0, 2.0, 0.0);
    let dist = 9.5;
    let eye = target
        + V3::new(
            dist * pitch.cos() * yaw.sin(),
            dist * pitch.sin(),
            dist * pitch.cos() * yaw.cos(),
        );
    let forward = (target - eye).norm();
    let right = forward.cross(V3::new(0.0, 1.0, 0.0)).norm();
    let up = right.cross(forward);
    let focus_dist = (target - eye).len();
    let ndc_x_extent = aspect * fov_scale;

    Camera {
        eye,
        right,
        up,
        forward,
        ndc_bias_x: -ndc_x_extent,
        ndc_bias_y: fov_scale,
        ndc_scale_x: (2.0 * ndc_x_extent) / w as f32,
        ndc_scale_y: (2.0 * fov_scale) / h as f32,
        focus_dist,
        aperture: 0.035,
    }
}

pub(crate) fn make_ray(px: u32, py: u32, camera: &Camera, rng: &mut Rng) -> Ray {
    let fx = (px as f32 + rng.f32()) * camera.ndc_scale_x + camera.ndc_bias_x;
    let fy = camera.ndc_bias_y - (py as f32 + rng.f32()) * camera.ndc_scale_y;
    let dir = (camera.forward + camera.right * fx + camera.up * fy).norm();

    // Thin-lens depth of field
    let focus_point = camera.eye + dir * camera.focus_dist;
    let (dx, dy) = rng.unit_disk();
    let origin =
        camera.eye + camera.right * (dx * camera.aperture) + camera.up * (dy * camera.aperture);
    let dir = (focus_point - origin).norm();

    Ray { o: origin, d: dir }
}
