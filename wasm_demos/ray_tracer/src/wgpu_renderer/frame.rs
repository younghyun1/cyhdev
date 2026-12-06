//! One animation frame of the GPU renderer: trace passes into the
//! accumulation targets, present, and the statistics shown above the image.

use super::camera::build_camera;
use super::state::{CAMERA_LENS_RADIUS, GpuState, MAX_BOUNCE, Uniforms};

impl GpuState {
    fn update_stats(&mut self, pass_ms: f64) {
        self.stats.last_pass_ms = pass_ms;
        self.stats.window_passes = self.stats.window_passes.wrapping_add(1);

        let samples = self.surface_config.width as u64 * self.surface_config.height as u64;
        let rays_est = samples * MAX_BOUNCE as u64;

        self.stats.rays_per_pass_est = rays_est;
        self.stats.total_samples = self.stats.total_samples.wrapping_add(samples);
        self.stats.total_rays_est = self.stats.total_rays_est.wrapping_add(rays_est);

        self.stats.window_samples = self.stats.window_samples.wrapping_add(samples);
        self.stats.window_rays_est = self.stats.window_rays_est.wrapping_add(rays_est);

        let now = self.perf.now();
        let elapsed_ms = now - self.stats.window_start;
        if elapsed_ms >= 1000.0 {
            let sec = elapsed_ms / 1000.0;
            self.stats.passes_per_sec = self.stats.window_passes as f64 / sec;
            self.stats.samples_per_sec = self.stats.window_samples as f64 / sec;
            self.stats.rays_per_sec_est = self.stats.window_rays_est as f64 / sec;
            self.stats.window_start = now;
            self.stats.window_passes = 0;
            self.stats.window_samples = 0;
            self.stats.window_rays_est = 0;
            web_sys::console::log_1(
                &format!(
                    "[ray-tracer/wgpu-webgl2] pass {:.2}ms | passes/s {:.2} | samples/s {:.2}M | rays/s(est) {:.2}M",
                    self.stats.last_pass_ms,
                    self.stats.passes_per_sec,
                    self.stats.samples_per_sec / 1_000_000.0,
                    self.stats.rays_per_sec_est / 1_000_000.0
                )
                .into(),
            );
        }
    }

    pub(super) fn update_hud(&self) {
        self.hud.set_text_content(Some(&format!(
            "backend: wgpu(webgl2)\nresolution: {}x{}\niteration: {}\npass ms: {:.2}\npasses/frame: {}\nframe ms: {:.2}\npasses/s: {:.2}\nsamples/s: {:.2}M\nrays/s (est): {:.2}M\nrays/pass (est): {}\ntotal rays (est): {}\ndrag: orbit camera",
            self.surface_config.width,
            self.surface_config.height,
            self.iteration,
            self.stats.last_pass_ms,
            self.stats.last_frame_passes,
            self.stats.last_frame_ms,
            self.stats.passes_per_sec,
            self.stats.samples_per_sec / 1_000_000.0,
            self.stats.rays_per_sec_est / 1_000_000.0,
            self.stats.rays_per_pass_est,
            self.stats.total_rays_est,
        )));
    }

    fn write_uniforms(&mut self) {
        let w = self.surface_config.width;
        let h = self.surface_config.height;
        let cam = build_camera(w, h, self.orbit.yaw(), self.orbit.pitch());

        let uniforms = Uniforms {
            resolution: [w as f32, h as f32, 0.0, 0.0],
            seed_data: [self.seed_salt, self.iteration, self.frame, 0],
            cam_eye: [cam.eye[0], cam.eye[1], cam.eye[2], 0.0],
            cam_forward: [cam.forward[0], cam.forward[1], cam.forward[2], 0.0],
            cam_right: [cam.right[0], cam.right[1], cam.right[2], 0.0],
            cam_up: [cam.up[0], cam.up[1], cam.up[2], 0.0],
            cam_params: [
                cam.tan_half_fov_x,
                cam.tan_half_fov_y,
                cam.focus_dist,
                CAMERA_LENS_RADIUS,
            ],
        };
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
    }

    fn trace_one_pass(&mut self) -> f64 {
        self.write_uniforms();
        let pass_start = self.perf.now();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("trace encoder"),
            });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("trace pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.accum_targets[self.write_idx].view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.trace_pipeline);
            pass.set_bind_group(0, &self.trace_bind_groups[self.read_idx], &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit(Some(encoder.finish()));
        std::mem::swap(&mut self.read_idx, &mut self.write_idx);
        self.iteration = self.iteration.wrapping_add(1);
        self.frame = self.frame.wrapping_add(1);
        self.perf.now() - pass_start
    }

    fn present_current_surface(&mut self) {
        let surface_tex = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame)
            | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.surface_config);
                match self.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(frame)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
                    wgpu::CurrentSurfaceTexture::Timeout
                    | wgpu::CurrentSurfaceTexture::Occluded
                    | wgpu::CurrentSurfaceTexture::Outdated
                    | wgpu::CurrentSurfaceTexture::Lost
                    | wgpu::CurrentSurfaceTexture::Validation => return,
                }
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Lost
            | wgpu::CurrentSurfaceTexture::Validation => return,
        };
        let surface_view = surface_tex
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("present encoder"),
            });

        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("present pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &surface_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.present_pipeline);
            pass.set_bind_group(0, &self.present_bind_groups[self.read_idx], &[]);
            pass.draw(0..3, 0..1);
        }

        self.queue.submit(Some(encoder.finish()));
        self.queue.present(surface_tex);
    }

    /// Draws one frame. `frame_time_ms` is the timestamp the browser gave the
    /// animation frame callback.
    pub(super) fn draw_frame(&mut self, frame_time_ms: f64) {
        self.resize_if_needed();
        // Pointer events only mark the camera as moved; however many arrived
        // since the last frame, the samples are discarded once, here.
        if self.camera_moved.take() {
            self.clear_accumulation();
        }

        // The first frame has no previous one; a gap of zero is ignored.
        let frame_delta = if self.last_frame_start > 0.0 {
            frame_time_ms - self.last_frame_start
        } else {
            0.0
        };
        self.last_frame_start = frame_time_ms;

        // GPU work is async on WebGL2, so per-pass CPU timing is meaningless;
        // the budget adapts to the gap between frames instead. One pass per
        // frame while dragging keeps camera latency low, and those light
        // frames say nothing about how many passes fit, so they are not fed
        // to the budget.
        let target_passes = if self.orbit.is_dragging() {
            1
        } else {
            self.pass_budget.next(frame_delta)
        };

        let frame_start = self.perf.now();
        let mut passes_this_frame = 0u32;
        while passes_this_frame < target_passes {
            let pass_ms = self.trace_one_pass();
            passes_this_frame = passes_this_frame.wrapping_add(1);
            self.update_stats(pass_ms);
        }

        self.present_current_surface();
        self.stats.last_frame_passes = passes_this_frame;
        self.stats.last_frame_ms = self.perf.now() - frame_start;
        self.update_hud();
    }
}
