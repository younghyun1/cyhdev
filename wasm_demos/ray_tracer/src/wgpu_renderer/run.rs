//! Start-up of the GPU renderer: the canvas, the orbit drag listeners and
//! the animation loop.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{EventTarget, MouseEvent};

use super::dom::create_canvas_and_hud;
use super::state::GpuState;
use crate::browser;

type SharedState = Rc<RefCell<GpuState>>;

/// The drag starts on the canvas. Moves and the release are heard on the
/// window, so a drag that leaves the canvas keeps turning the camera and one
/// released outside it still ends. The closures are leaked on purpose: the
/// listeners live as long as the page.
fn install_input_handlers(
    canvas: &EventTarget,
    window: &EventTarget,
    state: &SharedState,
) -> Result<(), String> {
    let listen = |target: &EventTarget, event: &str, callback: Closure<dyn FnMut(MouseEvent)>| {
        let added =
            target.add_event_listener_with_callback(event, callback.as_ref().unchecked_ref());
        callback.forget();
        added.map_err(|_| format!("failed to add {event} listener"))
    };

    let pressed = Rc::downgrade(state);
    listen(
        canvas,
        "mousedown",
        Closure::new(move |event: MouseEvent| {
            if event.button() == 0
                && let Some(pressed) = pressed.upgrade()
            {
                pressed
                    .borrow_mut()
                    .orbit
                    .press(event.client_x(), event.client_y());
            }
        }),
    )?;

    let released = Rc::downgrade(state);
    listen(
        window,
        "mouseup",
        Closure::new(move |_: MouseEvent| {
            if let Some(state) = released.upgrade() {
                state.borrow_mut().orbit.release();
            }
        }),
    )?;

    let moved = Rc::downgrade(state);
    listen(
        window,
        "mousemove",
        Closure::new(move |event: MouseEvent| {
            let Some(moved) = moved.upgrade() else {
                return;
            };
            let mut state = moved.borrow_mut();
            if state
                .orbit
                .moved(event.client_x(), event.client_y(), event.buttons())
            {
                // A fast mouse sends several moves per frame; clearing the
                // accumulation costs a GPU submit, so it happens once in
                // `draw_frame`.
                state.camera_moved.mark();
            }
        }),
    )?;
    Ok(())
}

pub(crate) async fn start() -> Result<(), String> {
    start_gpu(wgpu::util::is_browser_webgpu_supported().await).await
}

async fn start_gpu(try_compute: bool) -> Result<(), String> {
    let window = browser::window()?;
    let document = browser::document(&window)?;
    // A canvas cannot switch context types. Recreate it if WebGPU setup fails
    // after obtaining a context, before installing any input listeners.
    let start_backend = async |compute| {
        let (canvas, hud) = create_canvas_and_hud(&document)?;
        GpuState::new(window.clone(), canvas, hud, compute).await
    };
    let renderer = if try_compute {
        match start_backend(true).await {
            Ok(state) => state,
            Err(error) => {
                browser::log(&format!("WebGPU unavailable, trying WebGL2: {error}"));
                start_backend(false).await?
            }
        }
    } else {
        start_backend(false).await?
    };
    let lost = Arc::new(AtomicBool::new(false));
    let signal = lost.clone();
    let compute = matches!(
        renderer.trace_pipeline,
        super::pipelines::TracePipeline::Compute(_)
    );
    if compute {
        renderer.device.set_device_lost_callback(move |_, message| {
            browser::log(&format!("WebGPU device lost: {message}"));
            signal.store(true, Ordering::Relaxed);
        });
    }
    let canvas = renderer.canvas.clone();
    let backend = renderer.trace_pipeline.name();
    let state = Rc::new(RefCell::new(renderer));
    install_input_handlers(&canvas, &window, &state)?;

    let (width, height) = {
        let state = state.borrow();
        (state.surface_config.width, state.surface_config.height)
    };
    browser::run_animation_loop(&window, move |frame_time_ms| {
        if lost.load(Ordering::Relaxed) {
            wasm_bindgen_futures::spawn_local(recover_webgl());
            return false;
        }
        state.borrow_mut().draw_frame(frame_time_ms);
        true
    })?;

    browser::log(&format!(
        "[ray-tracer/{backend}] running at full resolution {width}x{height}"
    ));
    Ok(())
}

// A browser can lose a WebGPU device on first presentation even after a
// successful adapter probe. Downgrade once, without retrying the lost backend.
async fn recover_webgl() {
    if let Err(error) = start_gpu(false).await {
        browser::log(&format!("WebGL2 recovery failed: {error}"));
        crate::start_cpu();
    }
}
