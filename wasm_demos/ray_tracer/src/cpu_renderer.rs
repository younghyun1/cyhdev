//! Start-up of the CPU fallback renderer: the canvas, the orbit drag
//! listeners and the animation loop. It runs after GPU initialisation has
//! already failed, so every failure here is returned and logged instead of
//! panicking into a blank page.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{CanvasRenderingContext2d, EventTarget, HtmlCanvasElement, MouseEvent};

use crate::browser;
use crate::cpu_state::State;
use crate::view;

type SharedState = Rc<RefCell<State>>;

pub(crate) fn start() -> Result<(), String> {
    let window = browser::window()?;
    let document = browser::document(&window)?;
    let body = document
        .body()
        .ok_or_else(|| "document.body missing".to_string())?;

    let canvas: HtmlCanvasElement = document
        .create_element("canvas")
        .map_err(|_| "failed to create canvas".to_string())?
        .dyn_into()
        .map_err(|_| "created element is not a canvas".to_string())?;
    for (property, value) in [
        ("position", "fixed"),
        ("top", "0"),
        ("left", "0"),
        ("width", "100%"),
        ("height", "100%"),
        ("image-rendering", "auto"),
    ] {
        canvas
            .style()
            .set_property(property, value)
            .map_err(|_| format!("failed to set canvas {property}"))?;
    }
    body.set_inner_html("");
    for (property, value) in [("margin", "0"), ("overflow", "hidden")] {
        body.style()
            .set_property(property, value)
            .map_err(|_| format!("failed to set body {property}"))?;
    }
    body.append_child(&canvas)
        .map_err(|_| "failed to append canvas".to_string())?;

    let (css_width, css_height) = browser::viewport_css_size(&window)
        .ok_or_else(|| "viewport size unavailable".to_string())?;
    let size = view::render_size(css_width, css_height, window.device_pixel_ratio());
    canvas.set_width(size.0);
    canvas.set_height(size.1);

    let ctx: CanvasRenderingContext2d = canvas
        .get_context("2d")
        .map_err(|_| "2d canvas context failed".to_string())?
        .ok_or_else(|| "2d canvas context unavailable".to_string())?
        .dyn_into()
        .map_err(|_| "2d canvas context has an unexpected type".to_string())?;

    let perf = browser::performance(&window)?;
    let state = Rc::new(RefCell::new(State::new(
        window.clone(),
        perf,
        canvas.clone(),
        ctx,
        crate::hud::Hud::new(&document)?,
        size,
    )));

    install_orbit_drag(&canvas, &window, &state)?;
    browser::run_animation_loop(&window, move |_| {
        state.borrow_mut().frame();
        true
    })?;

    browser::log(&format!(
        "CPU ray tracer running at {}x{}; drag to orbit the camera",
        size.0, size.1
    ));
    Ok(())
}

/// The drag starts on the canvas. Moves and the release are heard on the
/// window, so a drag that leaves the canvas keeps turning the camera and one
/// released outside it still ends. The closures are leaked on purpose: the
/// listeners live as long as the page.
fn install_orbit_drag(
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
                // Drags fire many events per frame; reset once in `frame`.
                state.camera_moved.mark();
            }
        }),
    )?;
    Ok(())
}
