//! Bounded JSON bodies for photograph comment and vote writes.

use crate::{
    features::photography::domain::social::MAX_PHOTOGRAPH_COMMENT_CHARS,
    util::extract::bounded_json::{BoundedJson, JSON_ENVELOPE_BYTES, json_text_max_bytes},
};

/// Byte ceiling for comment and vote bodies: the longest comment in its longest
/// JSON form plus the remaining fields, about 48 KiB. The router default is sized
/// for uploads.
const PHOTOGRAPH_SOCIAL_JSON_BODY_MAX_BYTES: usize =
    json_text_max_bytes(MAX_PHOTOGRAPH_COMMENT_CHARS) + JSON_ENVELOPE_BYTES;

pub(super) type SocialJson<T> = BoundedJson<T, PHOTOGRAPH_SOCIAL_JSON_BODY_MAX_BYTES>;

#[cfg(test)]
mod tests {
    use axum::{
        body::Body,
        extract::FromRequest,
        http::{HeaderValue, Request, StatusCode, header::CONTENT_TYPE},
    };

    use super::{PHOTOGRAPH_SOCIAL_JSON_BODY_MAX_BYTES, SocialJson};
    use crate::{
        dto::requests::photography::submit_photograph_comment_request::SubmitPhotographCommentRequest,
        features::photography::domain::social::MAX_PHOTOGRAPH_COMMENT_CHARS,
        util::extract::bounded_json::{BoundedJson, fully_escaped_json_string},
    };

    fn comment_request(content: &str, length: usize) -> Result<Request<Body>, String> {
        let body = format!(r#"{{"parent_comment_id":null,"comment_content":{content}}}"#);
        let padding = length
            .checked_sub(body.len())
            .ok_or_else(|| format!("the body is already {} bytes", body.len()))?;
        let open = body
            .strip_suffix('}')
            .ok_or_else(|| "the body is not an object".to_owned())?;
        let padded = format!("{open}{}}}", " ".repeat(padding));
        let mut request = Request::new(Body::from(padded));
        request
            .headers_mut()
            .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        Ok(request)
    }

    #[tokio::test]
    async fn the_longest_encoding_of_the_largest_comment_fits_and_one_more_byte_is_refused()
    -> Result<(), String> {
        let content = fully_escaped_json_string(&"\u{1F980}".repeat(MAX_PHOTOGRAPH_COMMENT_CHARS));
        let accepted = SocialJson::<SubmitPhotographCommentRequest>::from_request(
            comment_request(&content, PHOTOGRAPH_SOCIAL_JSON_BODY_MAX_BYTES)?,
            &(),
        )
        .await;
        match accepted {
            Ok(BoundedJson(comment)) => assert_eq!(
                comment.comment_content.chars().count(),
                MAX_PHOTOGRAPH_COMMENT_CHARS
            ),
            Err(error) => return Err(format!("the largest valid comment was refused: {error}")),
        }

        let refused = SocialJson::<SubmitPhotographCommentRequest>::from_request(
            comment_request(&content, PHOTOGRAPH_SOCIAL_JSON_BODY_MAX_BYTES + 1)?,
            &(),
        )
        .await;
        assert!(matches!(
            refused,
            Err(error) if error.http_status_code == StatusCode::PAYLOAD_TOO_LARGE
        ));
        Ok(())
    }
}
