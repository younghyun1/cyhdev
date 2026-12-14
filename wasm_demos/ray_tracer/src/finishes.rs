//! Four tileable Poly Haven luminance masks packed as RGBA, sampled at texel
//! centres on both backends. See assets/README.md for sources and packing.

use crate::vec3::V3;

pub(crate) const SIDE: usize = 256;
pub(crate) static MAPS: &[u8; SIDE * SIDE * 4] = include_bytes!("../assets/surfaces.rgba");
pub(crate) const FILM: u32 = 1;
pub(crate) const MALACHITE: u32 = 2;
pub(crate) const MARBLE: u32 = 3;

// Filament metal swatches converted from sRGB to linear RGB.
pub(crate) const GOLD: [f32; 3] = [1.0, 0.6867, 0.2831];
pub(crate) const COPPER: [f32; 3] = [0.9301, 0.5029, 0.3419];
pub(crate) const SILVER: [f32; 3] = [0.9301, 0.9047, 0.807];

fn sample(u: f32, v: f32, channel: usize) -> f32 {
    let x = u * SIDE as f32 - 0.5;
    let y = v * SIDE as f32 - 0.5;
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (dx, dy) = (x - x.floor(), y - y.floor());
    let texel = |x: i32, y: i32| {
        let index =
            (y.rem_euclid(SIDE as i32) as usize * SIDE + x.rem_euclid(SIDE as i32) as usize) * 4;
        f32::from(MAPS[index + channel]) / 255.0
    };
    let row = |y| texel(i, y) * (1.0 - dx) + texel(i + 1, y) * dx;
    row(j) * (1.0 - dy) + row(j + 1) * dy
}

fn mix(a: V3, b: V3, t: f32) -> V3 {
    a + (b - a) * t
}

pub(crate) fn sphere(finish: u32, n: V3, cosine: f32, base: V3) -> V3 {
    match finish {
        FILM => {
            // A stylized interference ramp. Vary the optical thickness in
            // object space so the bands flow over the reflection as it turns.
            let curl = (n.x * 4.0 + (n.y * 5.0 + n.z * 3.0).sin() * 1.7).sin();
            let phase = 9.0 * cosine + 1.9 * curl + 2.4 * n.y + 0.4 * n.z;
            let wave = V3::new(phase.cos(), (phase + 2.1).cos(), (phase + 4.2).cos());
            V3::splat(0.52) + wave * 0.46
        }
        MALACHITE => {
            let band = (25.0 * n.y + 8.0 * n.z + 4.0 * (n.x * 5.0 + n.y * 2.0).sin()).sin();
            let vein = (0.5 + 0.5 * band).powi(3);
            mix(
                V3::new(0.005, 0.060, 0.057),
                V3::new(0.14, 0.92, 0.52),
                vein,
            )
        }
        MARBLE => {
            let grain = sample(n.x * 0.34 + n.z * 0.18, n.y * 0.38 + 0.5, 3);
            mix(V3::new(0.030, 0.009, 0.067), base, grain)
        }
        _ => base,
    }
}

pub(crate) fn column(p: V3, n: V3, height: f32) -> V3 {
    let rim = (height - p.y).min(p.y);
    if rim < 0.044 || (rim - 0.10).abs() < 0.009 {
        return V3::new(0.9473, 0.7835, 0.305);
    }
    let u = n.z.atan2(n.x) / std::f32::consts::TAU;
    if p.x < -2.0 {
        let grain = sample(u, p.y * 0.36, 1);
        mix(
            V3::new(0.10, 0.013, 0.040),
            V3::new(0.86, 0.26, 0.092),
            grain * grain,
        )
    } else {
        let patina = sample(u, p.y * 0.48, 2);
        mix(
            V3::new(0.012, 0.085, 0.164),
            V3::new(0.084, 0.68, 0.54),
            patina,
        )
    }
}

pub(crate) fn tile(p: V3) -> V3 {
    let stone = sample(p.x * 0.24, p.z * 0.24, 0);
    mix(
        V3::new(0.009, 0.008, 0.029),
        V3::new(0.10, 0.061, 0.18),
        stone,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_wrap_and_interpolate_across_the_repeat_seam() {
        for channel in 0..4 {
            let value = sample(-0.3125, 0.25, channel);
            assert_eq!(value, sample(0.6875, -0.75, channel));
            let left = sample(-0.5 / SIDE as f32, 0.25, channel);
            let right = sample(0.5 / SIDE as f32, 0.25, channel);
            assert!((sample(0.0, 0.25, channel) - 0.5 * (left + right)).abs() < 1e-6);
        }
    }

    #[test]
    fn iridescence_changes_with_incidence_and_stays_bounded() {
        let colour = |cos| sphere(FILM, V3::new(0.0, 1.0, 0.0), cos, V3::splat(1.0));
        assert!((colour(0.1) - colour(0.9)).len() > 0.2);
        for step in 0..=20 {
            let c = colour(step as f32 / 20.0);
            assert!((c - c.clamp01()).len() < 1e-6);
        }
    }
}
