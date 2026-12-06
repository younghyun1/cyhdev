//! The canvas the GPU renderer draws to and the statistics overlay above it.

use wasm_bindgen::JsCast;
use web_sys::{Document, HtmlCanvasElement, HtmlElement};

pub(super) fn create_canvas_and_hud(
    doc: &Document,
) -> Result<(HtmlCanvasElement, HtmlElement), String> {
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

    let hud: HtmlElement = doc
        .create_element("pre")
        .map_err(|_| "failed to create hud".to_string())?
        .unchecked_into();
    hud.style()
        .set_property("position", "fixed")
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property("top", "0")
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property("left", "0")
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property("margin", "0")
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property("padding", "10px 12px")
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property("color", "rgba(245, 245, 245, 0.95)")
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property("background", "rgba(0, 0, 0, 0.55)")
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property(
            "font",
            "12px/1.35 ui-monospace, SFMono-Regular, Menlo, Consolas, monospace",
        )
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property("pointer-events", "none")
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property("user-select", "none")
        .map_err(|_| "failed to style hud".to_string())?;
    hud.style()
        .set_property("z-index", "10")
        .map_err(|_| "failed to style hud".to_string())?;
    body.append_child(&hud)
        .map_err(|_| "failed to append hud".to_string())?;

    Ok((canvas, hud))
}
