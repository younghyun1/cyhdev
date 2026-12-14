//! Progressive path tracer for the browser. The GPU renderer draws through
//! WebGPU or WebGL2; when it cannot start, the CPU renderer takes over on a 2D canvas.

use wasm_bindgen::prelude::*;
#[cfg(target_arch = "wasm32")]
use wasm_bindgen_futures::spawn_local;

mod browser;
mod camera;
mod columns;
mod cpu_frame;
mod cpu_renderer;
mod cpu_state;
mod finishes;
mod hud;
mod microfacet;
mod orbit;
// Only the GPU renderer budgets passes; host builds keep it for its tests.
#[cfg(any(target_arch = "wasm32", test))]
mod pass_budget;
mod path_trace;
mod portal;
mod rng;
mod scene;
mod studio;
mod vec3;
mod view;
// wgpu's canvas surface exists only on wasm32; host builds keep the CPU path
// so the pure rendering logic can run under `cargo test`.
#[cfg(target_arch = "wasm32")]
mod wgpu_renderer;

fn start_cpu() {
    if let Err(error) = cpu_renderer::start() {
        browser::log(&format!("CPU ray tracer could not start: {error}"));
    }
}

#[wasm_bindgen(start)]
pub fn start() {
    std::panic::set_hook(Box::new(|info| {
        browser::log(&format!("PANIC: {}", info));
    }));

    #[cfg(target_arch = "wasm32")]
    spawn_local(async move {
        if let Err(e) = wgpu_renderer::run::start().await {
            browser::log(&format!(
                "GPU init failed, falling back to CPU renderer: {}",
                e
            ));
            start_cpu();
        }
    });
    #[cfg(not(target_arch = "wasm32"))]
    start_cpu();
}
