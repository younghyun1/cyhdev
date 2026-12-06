//! JSON extraction with a per-route byte ceiling.
//!
//! The router's default body limit is sized for media uploads. Small JSON write
//! endpoints use this extractor so a client cannot make the server buffer a
//! body far larger than any valid request before deserialization rejects it.
//! The body is read with its own limit, so the outer default limit never
//! applies to these routes.

use axum::{
    body::to_bytes,
    extract::{FromRequest, Request},
    http::{HeaderValue, header::CONTENT_TYPE},
};
use serde::de::DeserializeOwned;

use crate::errors::code_error::{CodeError, CodeErrorResp, code_err};

/// Longest JSON form of one character of text. A character outside the Basic
/// Multilingual Plane, such as an emoji, is four bytes of raw UTF-8 but twelve
/// when a client escapes non-ASCII text, as Python's default encoder does: two
/// `\uXXXX` escapes for its UTF-16 surrogate pair. Every other character takes
/// at most six bytes (`\u0001`, or `\uAC00` for a Hangul syllable).
pub const MAX_JSON_BYTES_PER_CHAR: usize = 12;

/// Longest JSON form of one byte of text: an ASCII character written as an escape
/// such as `\u0001`. A multi-byte character costs at most three bytes per byte.
pub const MAX_JSON_BYTES_PER_BYTE: usize = 6;

/// Field names, separators, numbers, booleans and identifiers of a small
/// request object, with room for whitespace.
pub const JSON_ENVELOPE_BYTES: usize = 1024;

/// Longest JSON string, quotes included, for text of at most `max_chars`
/// characters. Ceilings are sized from the domain limits with this rule so that
/// no valid value is refused however the client encodes it.
pub const fn json_text_max_bytes(max_chars: usize) -> usize {
    MAX_JSON_BYTES_PER_CHAR * max_chars + 2
}

/// Longest JSON string, quotes included, for text bounded both by characters and
/// by UTF-8 bytes; whichever bound is tighter decides.
pub const fn json_text_max_bytes_within(max_chars: usize, max_bytes: usize) -> usize {
    let by_chars = MAX_JSON_BYTES_PER_CHAR * max_chars;
    let by_bytes = MAX_JSON_BYTES_PER_BYTE * max_bytes;
    (if by_chars < by_bytes {
        by_chars
    } else {
        by_bytes
    }) + 2
}

/// Writes `text` as a JSON string with every character escaped, the longest
/// form a client can send, for tests of the ceilings above.
#[cfg(test)]
pub(crate) fn fully_escaped_json_string(text: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(text.len() * MAX_JSON_BYTES_PER_BYTE + 2);
    out.push('"');
    for unit in text.encode_utf16() {
        // Writing to a String cannot fail.
        let _ = write!(out, "\\u{unit:04x}");
    }
    out.push('"');
    out
}

/// Deserializes a JSON body of at most `MAX_BYTES` bytes.
pub struct BoundedJson<T, const MAX_BYTES: usize>(pub T);

impl<S, T, const MAX_BYTES: usize> FromRequest<S> for BoundedJson<T, MAX_BYTES>
where
    S: Send + Sync,
    T: DeserializeOwned + Send,
{
    type Rejection = CodeErrorResp;

    async fn from_request(request: Request, _state: &S) -> Result<Self, Self::Rejection> {
        if !is_json_content_type(request.headers().get(CONTENT_TYPE)) {
            return Err(code_err(
                CodeError::INVALID_REQUEST,
                "Content-Type must be application/json",
            ));
        }
        let bytes = to_bytes(request.into_body(), MAX_BYTES)
            .await
            .map_err(|error| code_err(CodeError::REQUEST_BODY_TOO_LARGE, error))?;
        serde_json::from_slice(&bytes)
            .map(Self)
            .map_err(|error| code_err(CodeError::INVALID_REQUEST, error))
    }
}

fn is_json_content_type(value: Option<&HeaderValue>) -> bool {
    let Some(value) = value.and_then(|value| value.to_str().ok()) else {
        return false;
    };
    let media_type = value.split(';').next().map(str::trim).unwrap_or_default();
    media_type == "application/json" || media_type.ends_with("+json")
}

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        extract::FromRequest,
        http::{HeaderValue, Request, StatusCode, header::CONTENT_TYPE},
    };
    use serde_derive::Deserialize;

    use super::{
        BoundedJson, MAX_JSON_BYTES_PER_BYTE, fully_escaped_json_string, is_json_content_type,
        json_text_max_bytes, json_text_max_bytes_within,
    };
    use crate::errors::code_error::CodeError;

    #[derive(Deserialize)]
    struct Probe {
        value: String,
    }

    fn json_request(body: String) -> Request<Body> {
        let mut request = Request::new(Body::from(body));
        request
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        request
    }

    #[test]
    fn json_content_type_accepts_parameters_and_suffixes() {
        assert!(is_json_content_type(Some(&HeaderValue::from_static(
            "application/json; charset=utf-8"
        ))));
        assert!(is_json_content_type(Some(&HeaderValue::from_static(
            "application/problem+json"
        ))));
        assert!(!is_json_content_type(Some(&HeaderValue::from_static(
            "text/plain"
        ))));
    }

    #[tokio::test]
    async fn body_at_the_limit_is_accepted_and_one_byte_more_is_rejected() {
        let envelope = r#"{"value":""}"#.len();
        let fits = format!(r#"{{"value":"{}"}}"#, "x".repeat(64 - envelope));
        let accepted = BoundedJson::<Probe, 64>::from_request(json_request(fits), &()).await;
        assert!(matches!(accepted, Ok(BoundedJson(probe)) if probe.value.len() == 64 - envelope));

        let overflow = format!(r#"{{"value":"{}"}}"#, "x".repeat(65 - envelope));
        let rejected = BoundedJson::<Probe, 64>::from_request(json_request(overflow), &()).await;
        assert!(matches!(
            rejected,
            Err(error) if error.http_status_code == StatusCode::PAYLOAD_TOO_LARGE
                && error.error_code == CodeError::REQUEST_BODY_TOO_LARGE.error_code
        ));
    }

    #[test]
    fn escaped_text_reaches_the_per_character_and_per_byte_bounds() {
        // An astral character is the longest per character, ASCII per byte.
        let emoji = "\u{1F980}".repeat(10);
        assert_eq!(
            fully_escaped_json_string(&emoji).len(),
            json_text_max_bytes(10)
        );
        let ascii = "a".repeat(10);
        assert_eq!(
            fully_escaped_json_string(&ascii).len(),
            MAX_JSON_BYTES_PER_BYTE * 10 + 2
        );
        assert_eq!(
            json_text_max_bytes_within(10, 10),
            MAX_JSON_BYTES_PER_BYTE * 10 + 2
        );
        assert_eq!(json_text_max_bytes_within(10, 40), json_text_max_bytes(10));
        // The escaped form decodes back to the same text.
        assert_eq!(
            serde_json::from_str::<String>(&fully_escaped_json_string(&emoji)).ok(),
            Some(emoji)
        );
    }
}
