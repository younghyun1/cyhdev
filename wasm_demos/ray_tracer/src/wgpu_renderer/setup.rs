//! Device, surface and resource creation for the GPU renderer. Any failure
//! is returned so the caller can fall back to the CPU renderer.

use web_sys::{HtmlCanvasElement, Window};

use super::pipelines::Pipelines;
use super::state::{
    GpuState, INITIAL_TRACE_PASSES_PER_FRAME, MAX_TRACE_PASSES_PER_FRAME, Stats, Uniforms,
};
use crate::browser;
use crate::orbit::OrbitDrag;
use crate::pass_budget::PassBudget;
use crate::view::{self, CameraInvalidation};

impl GpuState {
    pub(super) async fn new(
        window: Window,
        canvas: HtmlCanvasElement,
        hud: crate::hud::Hud,
        compute: bool,
    ) -> Result<Self, String> {
        let perf = browser::performance(&window)?;
        let (css_width, css_height) = browser::viewport_css_size(&window)
            .ok_or_else(|| "viewport size unavailable".to_string())?;
        let (width, height) = view::render_size(css_width, css_height, window.device_pixel_ratio());
        canvas.set_width(width);
        canvas.set_height(height);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: if compute {
                wgpu::Backends::BROWSER_WEBGPU
            } else {
                wgpu::Backends::GL
            },
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });

        let surface = instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas.clone()))
            .map_err(|e| format!("create_surface failed: {e}"))?;

        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await
            .map_err(|e| format!("request_adapter failed: {e}"))?;

        let limits = if compute {
            wgpu::Limits::default()
        } else {
            wgpu::Limits::downlevel_webgl2_defaults()
        }
        .using_resolution(adapter.limits());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_features: wgpu::Features::empty(),
                required_limits: limits,
                memory_hints: wgpu::MemoryHints::Performance,
                label: Some("ray-tracer-device"),
                ..Default::default()
            })
            .await
            .map_err(|e| format!("request_device failed: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        // A surface the adapter cannot present to reports empty lists.
        let surface_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.has_srgb_suffix())
            .or_else(|| caps.formats.first().copied())
            .ok_or_else(|| "surface reports no texture formats".to_string())?;

        let present_mode = if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
            wgpu::PresentMode::Fifo
        } else {
            caps.present_modes
                .first()
                .copied()
                .ok_or_else(|| "surface reports no present modes".to_string())?
        };

        let alpha_mode = caps
            .alpha_modes
            .iter()
            .copied()
            .find(|m| *m == wgpu::CompositeAlphaMode::Opaque)
            .or_else(|| caps.alpha_modes.first().copied())
            .ok_or_else(|| "surface reports no alpha modes".to_string())?;

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: surface_format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        surface.configure(&device, &surface_config);

        let uniform_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("trace uniforms"),
            size: std::mem::size_of::<Uniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let Pipelines {
            trace_pipeline,
            surfaces,
            present_pipeline,
            trace_bind_group_layout,
            present_bind_group_layout,
            sampler,
        } = Pipelines::new(&device, &queue, surface_config.format, compute);

        let (accum_targets, trace_bind_groups, present_bind_groups) = Self::create_accum_resources(
            &device,
            (width, height),
            &trace_bind_group_layout,
            &present_bind_group_layout,
            &sampler,
            &uniform_buffer,
            compute,
        );
        if let Some(error) = validation.pop().await {
            return Err(format!("renderer setup: {error}"));
        }

        let mut state = Self {
            window,
            perf,
            canvas,
            hud,
            surface,
            device,
            queue,
            surface_config,
            trace_pipeline,
            surfaces,
            present_pipeline,
            uniform_buffer,
            trace_bind_group_layout,
            present_bind_group_layout,
            sampler,
            accum_targets,
            trace_bind_groups,
            present_bind_groups,
            read_idx: 0,
            write_idx: 1,
            iteration: 0,
            seed_salt: 0xA53B_1F27,
            orbit: OrbitDrag::initial(),
            camera_moved: CameraInvalidation::default(),
            last_frame_start: 0.0,
            pass_budget: PassBudget::new(
                INITIAL_TRACE_PASSES_PER_FRAME,
                MAX_TRACE_PASSES_PER_FRAME,
            ),
            stats: Stats::default(),
        };

        state.clear_accumulation();
        state.update_hud();

        Ok(state)
    }
}
