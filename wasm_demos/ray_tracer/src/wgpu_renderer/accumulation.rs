//! The two accumulation targets the trace pass alternates between, and
//! their reset and resize.

use super::state::{AccumTarget, GpuState};
use crate::browser;
use crate::view;

impl GpuState {
    fn create_accum_texture(
        device: &wgpu::Device,
        width: u32,
        height: u32,
        compute: bool,
    ) -> AccumTarget {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("accum texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: if compute {
                wgpu::TextureFormat::Rgba32Float
            } else {
                wgpu::TextureFormat::Rgba16Float
            },
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | if compute {
                    wgpu::TextureUsages::STORAGE_BINDING
                } else {
                    wgpu::TextureUsages::RENDER_ATTACHMENT
                },
            view_formats: &[],
            // WebGL2 cannot bind a view whose dimension differs from the one
            // fixed at creation; both shaders sample this texture as
            // texture_2d, so that dimension is stated rather than inferred.
            texture_binding_view_dimension: Some(wgpu::TextureViewDimension::D2),
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        AccumTarget {
            _texture: texture,
            view,
        }
    }

    pub(super) fn create_accum_resources(
        device: &wgpu::Device,
        (width, height): (u32, u32),
        trace_layout: &wgpu::BindGroupLayout,
        present_layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        uniform_buffer: &wgpu::Buffer,
        compute: bool,
    ) -> ([AccumTarget; 2], [wgpu::BindGroup; 2], [wgpu::BindGroup; 2]) {
        let targets = [
            Self::create_accum_texture(device, width, height, compute),
            Self::create_accum_texture(device, width, height, compute),
        ];

        let trace_groups = std::array::from_fn(|i| {
            let mut entries = vec![
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&targets[i].view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform_buffer.as_entire_binding(),
                },
            ];
            if compute {
                entries.push(wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&targets[1 - i].view),
                });
            }
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("trace group"),
                layout: trace_layout,
                entries: &entries,
            })
        });
        let present_groups = std::array::from_fn(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("present group"),
                layout: present_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&targets[i].view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(sampler),
                    },
                ],
            })
        });
        (targets, trace_groups, present_groups)
    }

    /// Discards every accumulated sample and restarts the statistics window.
    pub(super) fn clear_accumulation(&mut self) {
        self.iteration = 0;
        self.read_idx = 0;
        self.write_idx = 1;
        self.seed_salt = self.seed_salt.wrapping_add(0x9E37_79B9);

        self.stats.last_pass_ms = 0.0;
        self.stats.last_frame_ms = 0.0;
        self.stats.last_frame_passes = 0;
        self.stats.rays_per_pass_est = 0;
        self.stats.total_rays_est = 0;
        self.stats.total_samples = 0;
        self.stats.window_start = self.perf.now();
        self.stats.window_passes = 0;
        self.stats.window_samples = 0;
        self.stats.window_rays_est = 0;
        self.stats.passes_per_sec = 0.0;
        self.stats.samples_per_sec = 0.0;
        self.stats.rays_per_sec_est = 0.0;

        // The first pass overwrites every pixel without reading the old image.
    }

    /// Reconfigures the surface and reallocates both accumulation targets
    /// when the scaled viewport size changed.
    pub(super) fn resize_if_needed(&mut self) {
        let Some((css_width, css_height)) = browser::viewport_css_size(&self.window) else {
            return;
        };
        let current = (self.surface_config.width, self.surface_config.height);
        let Some((new_w, new_h)) = view::resized(
            current,
            css_width,
            css_height,
            self.window.device_pixel_ratio(),
        ) else {
            return;
        };

        self.canvas.set_width(new_w);
        self.canvas.set_height(new_h);
        self.surface_config.width = new_w;
        self.surface_config.height = new_h;
        self.surface.configure(&self.device, &self.surface_config);

        let (targets, trace_bgs, present_bgs) = Self::create_accum_resources(
            &self.device,
            (new_w, new_h),
            &self.trace_bind_group_layout,
            &self.present_bind_group_layout,
            &self.sampler,
            &self.uniform_buffer,
            matches!(
                self.trace_pipeline,
                super::pipelines::TracePipeline::Compute(_)
            ),
        );
        self.accum_targets = targets;
        self.trace_bind_groups = trace_bgs;
        self.present_bind_groups = present_bgs;
        self.clear_accumulation();
    }
}
