//! Block breaker for the browser: a canvas, a paddle, a ball and sixty bricks.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement, Window};

mod ball;
mod brick_layer;
mod bricks;
mod collisions;
mod effects;
mod game;
mod input;
mod render;

use brick_layer::BrickLayer;
use game::Game;

type AnimationFrameLoop = Rc<RefCell<Option<Closure<dyn FnMut()>>>>;

/// Asks for the next frame. If the browser refuses, the loop ends and the
/// last frame stays on screen; there is nothing to retry with.
fn request_animation_frame(window: &Window, f: &Closure<dyn FnMut()>) {
    let _ = window.request_animation_frame(f.as_ref().unchecked_ref());
}

#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("no window"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("no document"))?;
    let body = document
        .body()
        .ok_or_else(|| JsValue::from_str("no body"))?;

    body.style().set_property("margin", "0")?;
    body.style().set_property("overflow", "hidden")?;
    body.style().set_property("background", "#0b1026")?;

    let canvas = document
        .create_element("canvas")?
        .dyn_into::<HtmlCanvasElement>()?;
    canvas.style().set_property("display", "block")?;
    body.append_child(&canvas)?;

    let ctx = canvas
        .get_context("2d")?
        .ok_or_else(|| JsValue::from_str("no context"))?
        .dyn_into::<CanvasRenderingContext2d>()?;

    let brick_layer = BrickLayer::new(&document)?;
    let game = Rc::new(RefCell::new(Game::new(
        window.clone(),
        canvas,
        ctx,
        brick_layer,
    )));

    game.borrow_mut().resize();
    input::install(&window, &game)?;

    let perf = window
        .performance()
        .ok_or_else(|| JsValue::from_str("no performance"))?;

    let f: AnimationFrameLoop = Rc::new(RefCell::new(None));
    let g = f.clone();
    let frame_window = window.clone();

    *g.borrow_mut() = Some(Closure::wrap(Box::new(move || {
        game.borrow_mut().tick(perf.now());
        if let Some(cb) = f.borrow().as_ref() {
            request_animation_frame(&frame_window, cb);
        }
    }) as Box<dyn FnMut()>));

    if let Some(cb) = g.borrow().as_ref() {
        request_animation_frame(&window, cb);
    }

    Ok(())
}
