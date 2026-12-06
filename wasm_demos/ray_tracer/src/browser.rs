//! Fallible access to the browser objects both renderers need. A missing
//! object is reported to the caller, never unwrapped: a panic here leaves a
//! blank page.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{Document, Performance, Window};

type AnimationFrameCallback = Closure<dyn FnMut(f64)>;

pub(crate) fn window() -> Result<Window, String> {
    web_sys::window().ok_or_else(|| "window() unavailable".to_string())
}

pub(crate) fn document(window: &Window) -> Result<Document, String> {
    window
        .document()
        .ok_or_else(|| "document() unavailable".to_string())
}

pub(crate) fn performance(window: &Window) -> Result<Performance, String> {
    window
        .performance()
        .ok_or_else(|| "performance unavailable".to_string())
}

/// Viewport size in CSS pixels, or `None` if the browser does not report it.
pub(crate) fn viewport_css_size(window: &Window) -> Option<(f64, f64)> {
    let width = window.inner_width().ok()?.as_f64()?;
    let height = window.inner_height().ok()?.as_f64()?;
    Some((width, height))
}

pub(crate) fn log(message: &str) {
    web_sys::console::log_1(&JsValue::from_str(message));
}

fn request_animation_frame(
    window: &Window,
    callback: &AnimationFrameCallback,
) -> Result<(), String> {
    match window.request_animation_frame(callback.as_ref().unchecked_ref()) {
        Ok(_) => Ok(()),
        Err(_) => Err("requestAnimationFrame failed".to_string()),
    }
}

/// Calls `frame` on every animation frame for the life of the page, with the
/// frame's timestamp in milliseconds. That timestamp is the same for every
/// callback of one frame and advances by whole display refreshes, so its
/// differences measure missed refreshes without the jitter of when a callback
/// happens to run.
///
/// The callback holds the slot that owns it, so it is never freed; that is
/// intended, since nothing stops the renderer before the page goes away. If
/// the browser refuses a later request the loop ends with a console message
/// and the last frame stays on screen.
pub(crate) fn run_animation_loop(
    window: &Window,
    mut frame: impl FnMut(f64) + 'static,
) -> Result<(), String> {
    let slot: Rc<RefCell<Option<AnimationFrameCallback>>> = Rc::new(RefCell::new(None));
    let next = slot.clone();
    let loop_window = window.clone();
    let callback: AnimationFrameCallback = Closure::new(move |timestamp_ms: f64| {
        frame(timestamp_ms);
        if let Some(callback) = next.borrow().as_ref()
            && let Err(error) = request_animation_frame(&loop_window, callback)
        {
            log(&format!("ray tracer stopped: {error}"));
        }
    });
    request_animation_frame(window, &callback)?;
    *slot.borrow_mut() = Some(callback);
    Ok(())
}
