//! Buffers and progress of the CPU fallback renderer.

use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, Performance, Window};

use crate::browser;
use crate::camera::{Camera, make_ray};
use crate::hud::Hud;
use crate::orbit::OrbitDrag;
use crate::path_trace::{path_trace, tonemap};
use crate::rng::Rng;
use crate::vec3::V3;
use crate::view::{self, CameraInvalidation};

/// Radiance above this is clamped per sample so one bright path does not
/// leave a speckle that takes thousands of samples to average out.
const FIREFLY_CLAMP: f32 = 16.0;
const INITIAL_SEED_SALT: u32 = 0xA53B_1F27;

pub(crate) struct State {
    pub(crate) window: Window,
    pub(crate) perf: Performance,
    pub(crate) canvas: HtmlCanvasElement,
    pub(crate) ctx: CanvasRenderingContext2d,
    pub(crate) hud: Hud,
    pub(crate) render_w: u32,
    pub(crate) render_h: u32,
    pub(crate) accum: Vec<f32>,
    pub(crate) pixels: Vec<u8>,
    pub(crate) sample_counts: Vec<u32>,
    pub(crate) rng_states: Vec<u32>,
    pub(crate) iteration: u32,
    pub(crate) next_pixel: usize,
    pub(crate) frame: u32,
    pub(crate) last_pass_ms: f64,
    pub(crate) last_pass_rays: u64,
    pub(crate) last_pass_samples: u64,
    pub(crate) pass_start_time: f64,
    pub(crate) pass_rays_accum: u64,
    pub(crate) pass_samples_accum: u64,

    pub(crate) stats_window_start: f64,
    pub(crate) window_passes: u32,
    pub(crate) window_samples: u64,
    pub(crate) window_rays: u64,
    pub(crate) passes_per_sec: f64,
    pub(crate) samples_per_sec: f64,
    pub(crate) rays_per_sec: f64,

    pub(crate) orbit: OrbitDrag,
    pub(crate) camera_moved: CameraInvalidation,
    pub(crate) last_time: f64,
}

impl State {
    /// Allocates the buffers for a `render_w` by `render_h` backing store and
    /// seeds one random stream per pixel.
    pub(crate) fn new(
        window: Window,
        perf: Performance,
        canvas: HtmlCanvasElement,
        ctx: CanvasRenderingContext2d,
        hud: Hud,
        (render_w, render_h): (u32, u32),
    ) -> Self {
        let n = (render_w * render_h) as usize;
        let now = perf.now();
        let mut state = Self {
            window,
            perf,
            canvas,
            ctx,
            hud,
            render_w,
            render_h,
            accum: vec![0.0; n * 3],
            pixels: vec![0; n * 4],
            sample_counts: vec![0; n],
            rng_states: vec![0; n],
            iteration: 0,
            next_pixel: 0,
            frame: 0,
            last_pass_ms: 0.0,
            last_pass_rays: 0,
            last_pass_samples: 0,
            pass_start_time: now,
            pass_rays_accum: 0,
            pass_samples_accum: 0,
            stats_window_start: now,
            window_passes: 0,
            window_samples: 0,
            window_rays: 0,
            passes_per_sec: 0.0,
            samples_per_sec: 0.0,
            rays_per_sec: 0.0,
            orbit: OrbitDrag::initial(),
            camera_moved: CameraInvalidation::default(),
            last_time: now,
        };
        state.reseed_rng_states(INITIAL_SEED_SALT);
        state
    }

    fn seed_for_pixel(idx: u32, salt: u32) -> u32 {
        idx.wrapping_mul(747796405)
            .wrapping_add(2891336453)
            .wrapping_add(salt.rotate_left(7))
    }

    pub(crate) fn reset_accumulation(&mut self) {
        self.accum.fill(0.0);
        self.pixels.fill(0);
        self.sample_counts.fill(0);
        self.iteration = 0;
        self.next_pixel = 0;
        self.pass_start_time = self.perf.now();
        self.pass_rays_accum = 0;
        self.pass_samples_accum = 0;
        self.last_pass_ms = 0.0;
        self.last_pass_rays = 0;
        self.last_pass_samples = 0;
    }

    pub(crate) fn reseed_rng_states(&mut self, salt: u32) {
        for (i, state) in self.rng_states.iter_mut().enumerate() {
            *state = Self::seed_for_pixel(i as u32, salt);
        }
    }

    /// Reallocates buffers and the canvas backing store only when the scaled
    /// viewport size changes. Writing the canvas size every frame would clear
    /// it and reset the 2D context even when nothing changed.
    pub(crate) fn resize(&mut self) {
        let Some((ww, wh)) = browser::viewport_css_size(&self.window) else {
            return;
        };
        let dpr = self.window.device_pixel_ratio();
        if let Some((rw, rh)) = view::resized((self.render_w, self.render_h), ww, wh, dpr) {
            self.canvas.set_width(rw);
            self.canvas.set_height(rh);
            self.render_w = rw;
            self.render_h = rh;
            let n = (rw * rh) as usize;
            self.accum = vec![0.0; n * 3];
            self.pixels = vec![0; n * 4];
            self.sample_counts = vec![0; n];
            self.rng_states = vec![0; n];
            self.reseed_rng_states(self.frame.wrapping_mul(977));
            self.iteration = 0;
            self.next_pixel = 0;
            self.pass_start_time = self.perf.now();
            self.pass_rays_accum = 0;
            self.pass_samples_accum = 0;
        }
    }

    pub(crate) fn trace_pixel(&mut self, idx: usize, camera: &Camera) -> u32 {
        let mut rng = Rng(self.rng_states[idx]);
        let x = (idx as u32) % self.render_w;
        let y = (idx as u32) / self.render_w;
        let ray = make_ray(x, y, camera, &mut rng);
        let (color, rays) = path_trace(&ray, &mut rng);
        let color = V3::new(
            color.x.min(FIREFLY_CLAMP),
            color.y.min(FIREFLY_CLAMP),
            color.z.min(FIREFLY_CLAMP),
        );
        self.rng_states[idx] = rng.0;

        let spp = self.sample_counts[idx] + 1;
        self.sample_counts[idx] = spp;
        let inv_spp = 1.0 / spp as f32;

        let ai = idx * 3;
        self.accum[ai] += (color.x - self.accum[ai]) * inv_spp;
        self.accum[ai + 1] += (color.y - self.accum[ai + 1]) * inv_spp;
        self.accum[ai + 2] += (color.z - self.accum[ai + 2]) * inv_spp;

        let c = tonemap(V3::new(
            self.accum[ai],
            self.accum[ai + 1],
            self.accum[ai + 2],
        ));
        let pi = idx * 4;
        self.pixels[pi] = (c.x * 255.0) as u8;
        self.pixels[pi + 1] = (c.y * 255.0) as u8;
        self.pixels[pi + 2] = (c.z * 255.0) as u8;
        self.pixels[pi + 3] = 255;
        rays
    }
}
