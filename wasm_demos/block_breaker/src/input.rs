//! Window event listeners. Each closure is leaked on purpose: the listeners
//! live as long as the page does.

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use web_sys::{KeyboardEvent, MouseEvent, TouchEvent, Window};

use crate::game::Game;

type SharedGame = Rc<RefCell<Game>>;

pub(crate) fn install(window: &Window, game: &SharedGame) -> Result<(), JsValue> {
    {
        let game = game.clone();
        let closure = Closure::wrap(Box::new(move || {
            game.borrow_mut().resize();
        }) as Box<dyn FnMut()>);
        window.add_event_listener_with_callback("resize", closure.as_ref().unchecked_ref())?;
        closure.forget();
    }

    {
        let game = game.clone();
        let closure = Closure::wrap(Box::new(move |event: MouseEvent| {
            let mut game = game.borrow_mut();
            game.pointer_active = true;
            game.paddle_target_x = event.client_x() - game.paddle_w * 0.5;
        }) as Box<dyn FnMut(MouseEvent)>);
        window.add_event_listener_with_callback("mousemove", closure.as_ref().unchecked_ref())?;
        closure.forget();
    }

    {
        let game = game.clone();
        let closure = Closure::wrap(Box::new(move |event: TouchEvent| {
            if let Some(touch) = event.touches().item(0) {
                let mut game = game.borrow_mut();
                game.pointer_active = true;
                game.paddle_target_x = touch.client_x() as f64 - game.paddle_w * 0.5;
            }
        }) as Box<dyn FnMut(TouchEvent)>);
        window.add_event_listener_with_callback("touchmove", closure.as_ref().unchecked_ref())?;
        window.add_event_listener_with_callback("touchstart", closure.as_ref().unchecked_ref())?;
        closure.forget();
    }

    {
        let game = game.clone();
        let closure = Closure::wrap(Box::new(move |event: KeyboardEvent| {
            let mut game = game.borrow_mut();
            match event.key().as_str() {
                "ArrowLeft" | "a" | "A" => {
                    game.input_left = true;
                    game.pointer_active = false;
                }
                "ArrowRight" | "d" | "D" => {
                    game.input_right = true;
                    game.pointer_active = false;
                }
                " " => game.launch_ball(),
                _ => {}
            }
        }) as Box<dyn FnMut(KeyboardEvent)>);
        window.add_event_listener_with_callback("keydown", closure.as_ref().unchecked_ref())?;
        closure.forget();
    }

    {
        let game = game.clone();
        let closure = Closure::wrap(Box::new(move |event: KeyboardEvent| {
            let mut game = game.borrow_mut();
            match event.key().as_str() {
                "ArrowLeft" | "a" | "A" => game.input_left = false,
                "ArrowRight" | "d" | "D" => game.input_right = false,
                _ => {}
            }
        }) as Box<dyn FnMut(KeyboardEvent)>);
        window.add_event_listener_with_callback("keyup", closure.as_ref().unchecked_ref())?;
        closure.forget();
    }

    {
        let game = game.clone();
        let closure = Closure::wrap(Box::new(move |_event: MouseEvent| {
            game.borrow_mut().launch_ball();
        }) as Box<dyn FnMut(MouseEvent)>);
        window.add_event_listener_with_callback("mousedown", closure.as_ref().unchecked_ref())?;
        closure.forget();
    }

    Ok(())
}
