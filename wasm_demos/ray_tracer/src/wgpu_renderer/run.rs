//! Start-up of the GPU renderer: the canvas, the orbit drag listeners and
//! the animation loop.

use std::cell::RefCell;
use std::rc::Rc;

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

    let pressed = state.clone();
    listen(
        canvas,
        "mousedown",
        Closure::new(move |event: MouseEvent| {
            if event.button() == 0 {
                pressed
                    .borrow_mut()
                    .orbit
                    .press(event.client_x(), event.client_y());
            }
        }),
    )?;

    let released = state.clone();
    listen(
        window,
        "mouseup",
        Closure::new(move |_: MouseEvent| released.borrow_mut().orbit.release()),
    )?;

    let moved = state.clone();
    listen(
        window,
        "mousemove",
        Closure::new(move |event: MouseEvent| {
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
    let window = browser::window()?;
    let document = browser::document(&window)?;
    let (canvas, hud) = create_canvas_and_hud(&document)?;
    let state = Rc::new(RefCell::new(
        GpuState::new(window.clone(), canvas.clone(), hud).await?,
    ));

    install_input_handlers(&canvas, &window, &state)?;

    let (width, height) = {
        let state = state.borrow();
        (state.surface_config.width, state.surface_config.height)
    };
    browser::run_animation_loop(&window, move |frame_time_ms| {
        state.borrow_mut().draw_frame(frame_time_ms);
    })?;

    browser::log(&format!(
        "[ray-tracer/wgpu-webgl2] running at full resolution {width}x{height}"
    ));
    Ok(())
}
