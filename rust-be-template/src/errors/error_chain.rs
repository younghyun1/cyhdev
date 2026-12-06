//! Bounded rendering of an error together with its causes, for logs.

use std::{
    error::Error,
    fmt::{self, Write},
};

/// Causes rendered after the error itself before the chain is cut.
pub const MAX_ERROR_CHAIN_DEPTH: usize = 8;
/// Upper bound of the rendered chain in bytes, cut on a character boundary.
pub const MAX_ERROR_CHAIN_BYTES: usize = 1024;

const SEPARATOR: &str = ": ";

/// Joins an error and every `source()` below it with `": "`.
///
/// `thiserror` variants that carry their cause as `#[source]` print only their own message, so
/// logging such an error by `Display` drops the database, pool, or library message that explains
/// the failure. The result is for logs only: it must never be serialized into a response.
/// Depth and length are bounded so a cyclic or verbose chain cannot grow a log line.
pub fn error_chain(error: &(dyn Error + 'static)) -> String {
    let mut rendered = BoundedText::new(MAX_ERROR_CHAIN_BYTES);
    let mut cause: Option<&(dyn Error + 'static)> = Some(error);
    let mut depth = 0_usize;
    while let Some(current) = cause {
        if depth > MAX_ERROR_CHAIN_DEPTH || rendered.is_full() {
            break;
        }
        let mut segment = BoundedText::new(rendered.room());
        // A formatting error here means the segment hit its bound; what fit is kept.
        let _ = write!(segment, "{current}");
        // Some errors already print their cause; repeating it would only spend the budget.
        if !rendered.text.ends_with(segment.text.as_str()) {
            if depth > 0 {
                let _ = rendered.write_str(SEPARATOR);
            }
            let _ = rendered.write_str(&segment.text);
        }
        depth += 1;
        cause = current.source();
    }
    rendered.text
}

/// A `String` that stops accepting text at a byte limit instead of growing.
struct BoundedText {
    text: String,
    limit: usize,
}

impl BoundedText {
    fn new(limit: usize) -> Self {
        Self {
            text: String::new(),
            limit,
        }
    }

    fn room(&self) -> usize {
        self.limit.saturating_sub(self.text.len())
    }

    fn is_full(&self) -> bool {
        self.room() == 0
    }
}

impl Write for BoundedText {
    fn write_str(&mut self, part: &str) -> fmt::Result {
        let room = self.room();
        if part.len() <= room {
            self.text.push_str(part);
            return Ok(());
        }
        let mut end = room;
        while end > 0 && !part.is_char_boundary(end) {
            end -= 1;
        }
        self.text.push_str(&part[..end]);
        // Refusing the rest stops the formatter instead of letting it build text to discard.
        self.limit = self.text.len();
        Err(fmt::Error)
    }
}

#[cfg(test)]
mod tests {
    use std::{error::Error, fmt};

    use super::{MAX_ERROR_CHAIN_BYTES, MAX_ERROR_CHAIN_DEPTH, error_chain};

    #[derive(Debug)]
    struct Layer {
        message: String,
        source: Option<Box<Layer>>,
    }

    impl Layer {
        fn chain(messages: &[&str]) -> Option<Box<Layer>> {
            let (first, rest) = messages.split_first()?;
            Some(Box::new(Layer {
                message: (*first).to_owned(),
                source: Layer::chain(rest),
            }))
        }
    }

    impl fmt::Display for Layer {
        fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str(&self.message)
        }
    }

    impl Error for Layer {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            self.source
                .as_deref()
                .map(|source| source as &(dyn Error + 'static))
        }
    }

    fn rendered(messages: &[&str]) -> String {
        match Layer::chain(messages) {
            Some(error) => error_chain(error.as_ref()),
            None => String::new(),
        }
    }

    #[test]
    fn renders_the_error_and_each_cause() {
        assert_eq!(rendered(&["query failed"]), "query failed");
        assert_eq!(
            rendered(&["query failed", "connection reset", "broken pipe"]),
            "query failed: connection reset: broken pipe"
        );
    }

    #[test]
    fn a_cause_the_parent_already_printed_is_not_repeated() {
        assert_eq!(
            rendered(&["write failed: disk full", "disk full"]),
            "write failed: disk full"
        );
    }

    #[test]
    fn depth_is_bounded() {
        let messages: Vec<String> = (0..MAX_ERROR_CHAIN_DEPTH + 5)
            .map(|layer| format!("layer-{layer:02}"))
            .collect();
        let borrowed: Vec<&str> = messages.iter().map(String::as_str).collect();
        let rendered = rendered(&borrowed);
        // The error itself and then the bounded number of causes.
        assert_eq!(
            rendered.matches("layer-").count(),
            MAX_ERROR_CHAIN_DEPTH + 1
        );
        assert!(rendered.ends_with(&format!("layer-{MAX_ERROR_CHAIN_DEPTH:02}")));
    }

    #[test]
    fn length_is_bounded_on_a_character_boundary() {
        let long = "가".repeat(MAX_ERROR_CHAIN_BYTES);
        let rendered = rendered(&["head", &long, "tail"]);
        assert!(rendered.len() <= MAX_ERROR_CHAIN_BYTES);
        assert!(rendered.starts_with("head: 가"));
        assert!(!rendered.contains("tail"));
    }
}
