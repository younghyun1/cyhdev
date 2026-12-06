//! Orbit camera basis for the GPU renderer's uniforms.

const FOV_DEG: f32 = 62.0;
const CAMERA_DIST: f32 = 9.5;

pub(super) struct Camera {
    pub(super) eye: [f32; 3],
    pub(super) forward: [f32; 3],
    pub(super) right: [f32; 3],
    pub(super) up: [f32; 3],
    pub(super) tan_half_fov_x: f32,
    pub(super) tan_half_fov_y: f32,
    pub(super) focus_dist: f32,
}

fn vec3_sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn vec3_add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn vec3_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn vec3_len(v: [f32; 3]) -> f32 {
    vec3_dot(v, v).sqrt()
}

fn vec3_norm(v: [f32; 3]) -> [f32; 3] {
    let l = vec3_len(v);
    if l <= 1e-8 {
        v
    } else {
        [v[0] / l, v[1] / l, v[2] / l]
    }
}

fn vec3_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn build_camera(w: u32, h: u32, yaw: f32, pitch: f32) -> Camera {
    let aspect = w as f32 / h as f32;
    let tan_half_fov_y = (FOV_DEG.to_radians() * 0.5).tan();
    let tan_half_fov_x = tan_half_fov_y * aspect;

    let target = [0.0, 2.0, 0.0];
    let eye = vec3_add(
        target,
        [
            CAMERA_DIST * pitch.cos() * yaw.sin(),
            CAMERA_DIST * pitch.sin(),
            CAMERA_DIST * pitch.cos() * yaw.cos(),
        ],
    );

    let forward = vec3_norm(vec3_sub(target, eye));
    let right = vec3_norm(vec3_cross(forward, [0.0, 1.0, 0.0]));
    let up = vec3_cross(right, forward);
    let focus_dist = vec3_len(vec3_sub(target, eye));

    Camera {
        eye,
        forward,
        right,
        up,
        tan_half_fov_x,
        tan_half_fov_y,
        focus_dist,
    }
}
