//! The canvas the GPU renderer draws to and the statistics overlay above it.

use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlCanvasElement};

pub(super) fn create_canvas_and_hud(
    doc: &Document,
) -> Result<(HtmlCanvasElement, crate::hud::Hud), String> {
    let body = doc
        .body()
        .ok_or_else(|| "document.body missing".to_string())?;

    body.set_inner_html("");
    body.style()
        .set_property("margin", "0")
        .map_err(|_| "failed to set body margin".to_string())?;
    body.style()
        .set_property("overflow", "hidden")
        .map_err(|_| "failed to set body overflow".to_string())?;
    body.style()
        .set_property("background", "#000")
        .map_err(|_| "failed to set body background".to_string())?;

    let canvas: HtmlCanvasElement = doc
        .create_element("canvas")
        .map_err(|_| "failed to create canvas".to_string())?
        .unchecked_into();
    canvas
        .style()
        .set_property("position", "fixed")
        .map_err(|_| "failed to style canvas".to_string())?;
    canvas
        .style()
        .set_property("top", "0")
        .map_err(|_| "failed to style canvas".to_string())?;
    canvas
        .style()
        .set_property("left", "0")
        .map_err(|_| "failed to style canvas".to_string())?;
    canvas
        .style()
        .set_property("width", "100%")
        .map_err(|_| "failed to style canvas".to_string())?;
    canvas
        .style()
        .set_property("height", "100%")
        .map_err(|_| "failed to style canvas".to_string())?;
    body.append_child(&canvas)
        .map_err(|_| "failed to append canvas".to_string())?;

    Ok((canvas, crate::hud::Hud::new(doc)?))
}
