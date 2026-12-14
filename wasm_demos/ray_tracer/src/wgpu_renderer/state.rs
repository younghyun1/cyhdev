//! State of the GPU renderer and the uniform block its shaders read.

use bytemuck::{Pod, Zeroable};
use web_sys::{HtmlCanvasElement, Performance, Window};

use crate::orbit::OrbitDrag;
use crate::pass_budget::PassBudget;
use crate::view::CameraInvalidation;

/// Matches `MAX_BOUNCE` in the trace shader; used to estimate rays per pass.
pub(super) const MAX_BOUNCE: u32 = 10;
/// Passes traced per frame before the budget adapts, and its ceiling.
pub(super) const INITIAL_TRACE_PASSES_PER_FRAME: u32 = 4;
pub(super) const MAX_TRACE_PASSES_PER_FRAME: u32 = 24;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Uniforms {
    pub(super) resolution: [f32; 4],
    pub(super) seed_data: [u32; 4],
    pub(super) cam_eye: [f32; 4],
    pub(super) cam_forward: [f32; 4],
    pub(super) cam_right: [f32; 4],
    pub(super) cam_up: [f32; 4],
    pub(super) cam_params: [f32; 4],
    pub(super) spheres: [crate::scene::Sphere; crate::scene::SPHERES.len()],
    pub(super) columns: [[f32; 4]; crate::columns::COLUMNS.len()],
}

pub(super) struct AccumTarget {
    pub(super) _texture: wgpu::Texture,
    pub(super) view: wgpu::TextureView,
}

#[derive(Default)]
pub(super) struct Stats {
    pub(super) last_pass_ms: f64,
    pub(super) last_frame_ms: f64,
    pub(super) last_frame_passes: u32,
    pub(super) passes_per_sec: f64,
    pub(super) samples_per_sec: f64,
    pub(super) rays_per_sec_est: f64,
    pub(super) rays_per_pass_est: u64,
    pub(super) total_rays_est: u64,
    pub(super) total_samples: u64,
    pub(super) window_start: f64,
    pub(super) window_passes: u32,
    pub(super) window_samples: u64,
    pub(super) window_rays_est: u64,
}

pub(super) struct GpuState {
    pub(super) window: Window,
    pub(super) perf: Performance,
    pub(super) canvas: HtmlCanvasElement,
    pub(super) hud: crate::hud::Hud,

    pub(super) surface: wgpu::Surface<'static>,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) surface_config: wgpu::SurfaceConfiguration,

    pub(super) trace_pipeline: super::pipelines::TracePipeline,
    pub(super) surfaces: wgpu::BindGroup,
    pub(super) present_pipeline: wgpu::RenderPipeline,
    pub(super) uniform_buffer: wgpu::Buffer,

    pub(super) trace_bind_group_layout: wgpu::BindGroupLayout,
    pub(super) present_bind_group_layout: wgpu::BindGroupLayout,
    pub(super) sampler: wgpu::Sampler,

    pub(super) accum_targets: [AccumTarget; 2],
    pub(super) trace_bind_groups: [wgpu::BindGroup; 2],
    pub(super) present_bind_groups: [wgpu::BindGroup; 2],

    pub(super) read_idx: usize,
    pub(super) write_idx: usize,
    pub(super) iteration: u32,
    pub(super) seed_salt: u32,

    /// Camera angles and the drag that changes them.
    pub(super) orbit: OrbitDrag,
    /// Set by pointer events, consumed once per frame.
    pub(super) camera_moved: CameraInvalidation,

    pub(super) last_frame_start: f64,
    pub(super) pass_budget: PassBudget,

    pub(super) stats: Stats,
}
