//! Compact progress readout with the full performance counters on demand.

use web_sys::{Document, Element};

pub(crate) struct Hud {
    details: Element,
    summary: Element,
    counters: Element,
}

impl Hud {
    pub(crate) fn new(document: &Document) -> Result<Self, String> {
        let create = |tag: &str| {
            document
                .create_element(tag)
                .map_err(|_| format!("failed to create {tag}"))
        };
        let details = create("details")?;
        let summary = create("summary")?;
        let counters = create("div")?;
        details
            .set_attribute(
                "style",
                concat!(
                    "position:fixed;bottom:12px;left:12px;padding:7px 10px;border-radius:8px;",
                    "background:rgba(8,15,24,.74);color:#e3eef5;border:1px solid #ffffff24;",
                    "font:12px/1.5 ui-monospace,monospace;white-space:pre;user-select:none;",
                    "max-width:calc(100vw - 46px);max-height:80vh;overflow:auto"
                ),
            )
            .map_err(|_| "failed to style statistics")?;
        summary
            .set_attribute("style", "cursor:pointer")
            .map_err(|_| "failed to style summary")?;
        for element in [&summary, &counters] {
            details
                .append_child(element)
                .map_err(|_| "failed to attach statistics")?;
        }
        document
            .body()
            .ok_or("document.body missing")?
            .append_child(&details)
            .map_err(|_| "failed to attach readout")?;
        Ok(Self {
            details,
            summary,
            counters,
        })
    }

    pub(crate) fn update(&self, backend: &str, samples: u32, counters: impl FnOnce() -> String) {
        self.summary
            .set_text_content(Some(&format!("{backend} · {samples} spp · Drag to orbit")));
        if self.details.has_attribute("open") {
            self.counters.set_text_content(Some(&counters()));
        }
    }
}
