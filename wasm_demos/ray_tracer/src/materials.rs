//! Surface materials of the CPU path tracer's scene, looked up by the
//! material id a hit carries.

use crate::vec3::V3;

// 0=diffuse, 1=metal, 2=dielectric, 3=emissive
pub(crate) struct Mat {
    pub(crate) kind: u8,
    pub(crate) albedo: V3,
    pub(crate) param: f32,
}

pub(crate) fn get_mat(id: u8) -> Mat {
    match id {
        0 => Mat {
            kind: 0,
            albedo: V3::new(0.73, 0.73, 0.73),
            param: 0.0,
        },
        1 => Mat {
            kind: 0,
            albedo: V3::new(0.63, 0.26, 0.30),
            param: 0.0,
        },
        2 => Mat {
            kind: 0,
            albedo: V3::new(0.20, 0.52, 0.50),
            param: 0.0,
        },
        3 => Mat {
            kind: 3,
            albedo: V3::new(1.0, 0.9, 0.7),
            param: 18.0,
        },
        4 => Mat {
            kind: 1,
            albedo: V3::new(0.95, 0.78, 0.45),
            param: 0.02,
        },
        5 => Mat {
            kind: 2,
            albedo: V3::splat(1.0),
            param: 1.5,
        },
        6 => Mat {
            kind: 0,
            albedo: V3::new(0.16, 0.28, 0.72),
            param: 0.0,
        },
        7 => Mat {
            kind: 0,
            albedo: V3::new(0.72, 0.55, 0.22),
            param: 0.0,
        },
        8 => Mat {
            kind: 1,
            albedo: V3::new(0.86, 0.88, 0.95),
            param: 0.14,
        },
        9 => Mat {
            kind: 0,
            albedo: V3::splat(0.5),
            param: 0.0,
        },
        10 => Mat {
            kind: 0,
            albedo: V3::new(0.78, 0.78, 0.80),
            param: 0.0,
        },
        11 => Mat {
            kind: 0,
            albedo: V3::new(0.70, 0.72, 0.75),
            param: 0.0,
        },
        12 => Mat {
            kind: 0,
            albedo: V3::new(0.74, 0.34, 0.62),
            param: 0.0,
        },
        13 => Mat {
            kind: 0,
            albedo: V3::new(0.80, 0.71, 0.28),
            param: 0.0,
        },
        14 => Mat {
            kind: 1,
            albedo: V3::new(0.80, 0.84, 0.92),
            param: 0.04,
        },
        15 => Mat {
            kind: 0,
            albedo: V3::new(0.80, 0.45, 0.20),
            param: 0.0,
        },
        16 => Mat {
            kind: 3,
            albedo: V3::new(1.0, 0.55, 0.22),
            param: 6.0,
        },
        _ => Mat {
            kind: 0,
            albedo: V3::splat(0.5),
            param: 0.0,
        },
    }
}
