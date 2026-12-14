//! One animation frame of the CPU fallback renderer.

use wasm_bindgen::Clamped;
use web_sys::ImageData;

use crate::browser;
use crate::camera::build_camera;
use crate::cpu_state::State;

/// Tracing time per frame; the rest of a 60 Hz frame is left to the browser.
const FRAME_BUDGET_MS: f64 = 12.0;
/// Pixels traced between checks of the clock.
const PIXEL_BATCH: usize = 256;

impl State {
    fn draw_hud(&self) {
        let total_pixels = (self.render_w * self.render_h) as usize;
        let progress = if total_pixels == 0 {
            0.0
        } else {
            self.next_pixel as f64 / total_pixels as f64
        };
        self.hud.update("CPU", self.iteration, || format!(
            "resolution: {}x{}\npass: {:.1}%\npass ms: {:.2}\npasses/s: {:.2}\nsamples/s: {:.2}M\nrays/s: {:.2}M\nrays/pass: {}",
            self.render_w, self.render_h, progress * 100.0, self.last_pass_ms, self.passes_per_sec,
            self.samples_per_sec / 1_000_000.0, self.rays_per_sec / 1_000_000.0, self.last_pass_rays
        ));
    }

    /// Traces as many pixels as fit in the frame budget and shows the result.
    pub(crate) fn frame(&mut self) {
        let now = self.perf.now();
        self.last_time = now;
        self.frame = self.frame.wrapping_add(1);
        self.resize();
        if self.camera_moved.take() {
            self.reset_accumulation();
            let salt = self.frame.wrapping_mul(3907).wrapping_add(11);
            self.reseed_rng_states(salt);
        }

        let w = self.render_w;
        let h = self.render_h;
        if w == 0 || h == 0 {
            return;
        }

        let camera = build_camera(w, h, self.orbit.yaw(), self.orbit.pitch());
        let total_pixels = (w * h) as usize;
        let min_pixels = (total_pixels / 192).clamp(1024, 16384);
        let start = self.perf.now();

        let mut traced = 0usize;
        let mut rays_this_frame = 0u64;
        while traced < min_pixels || self.perf.now() - start < FRAME_BUDGET_MS {
            let remain = total_pixels - self.next_pixel;
            let batch = remain.min(PIXEL_BATCH);
            for _ in 0..batch {
                rays_this_frame += self.trace_pixel(self.next_pixel, &camera) as u64;
                self.next_pixel += 1;
                self.pass_samples_accum += 1;
            }
            traced += batch;
            self.pass_rays_accum += rays_this_frame;
            self.window_samples += batch as u64;
            self.window_rays += rays_this_frame;
            rays_this_frame = 0;

            if self.next_pixel >= total_pixels {
                let now = self.perf.now();
                self.next_pixel = 0;
                self.iteration = self.iteration.wrapping_add(1);
                self.last_pass_ms = now - self.pass_start_time;
                self.last_pass_rays = self.pass_rays_accum;
                self.last_pass_samples = self.pass_samples_accum;
                self.pass_start_time = now;
                self.pass_rays_accum = 0;
                self.pass_samples_accum = 0;
                self.window_passes = self.window_passes.wrapping_add(1);
            }

            if traced >= total_pixels {
                break;
            }
        }

        let now = self.perf.now();
        let elapsed = now - self.stats_window_start;
        if elapsed >= 1000.0 {
            let sec = elapsed / 1000.0;
            self.passes_per_sec = self.window_passes as f64 / sec;
            self.samples_per_sec = self.window_samples as f64 / sec;
            self.rays_per_sec = self.window_rays as f64 / sec;
            self.stats_window_start = now;
            self.window_passes = 0;
            self.window_samples = 0;
            self.window_rays = 0;
        }

        let data = match ImageData::new_with_u8_clamped_array_and_sh(Clamped(&self.pixels), w, h) {
            Ok(data) => data,
            Err(error) => {
                browser::log(&format!("Could not prepare the rendered frame: {error:?}"));
                return;
            }
        };
        match self.ctx.put_image_data(&data, 0, 0) {
            Ok(()) => {}
            Err(error) => browser::log(&format!("Could not draw the rendered frame: {error:?}")),
        }
        self.draw_hud();
    }
}
