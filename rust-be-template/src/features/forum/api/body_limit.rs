//! Request body ceiling for the forum routes.

use crate::{
    features::forum::domain::validation::{
        FORUM_BODY_MAX_BYTES, FORUM_BODY_MAX_CHARS, FORUM_TITLE_MAX_BYTES, FORUM_TITLE_MAX_CHARS,
    },
    util::extract::bounded_json::{JSON_ENVELOPE_BYTES, json_text_max_bytes_within},
};

/// Byte ceiling for every forum request body, sized by the largest one: a topic
/// update with the longest title and body the domain accepts, each character in
/// its longest JSON form. A client that escapes non-ASCII text writes an emoji in
/// twelve bytes, so a valid body can exceed 200 KB; the ceiling is about 237 KiB.
/// Moderation reasons and replies are smaller.
pub const FORUM_JSON_BODY_MAX_BYTES: usize =
    json_text_max_bytes_within(FORUM_TITLE_MAX_CHARS, FORUM_TITLE_MAX_BYTES)
        + json_text_max_bytes_within(FORUM_BODY_MAX_CHARS, FORUM_BODY_MAX_BYTES)
        + JSON_ENVELOPE_BYTES;

#[cfg(test)]
mod tests {
    use super::FORUM_JSON_BODY_MAX_BYTES;
    use crate::{
        dto::requests::forum::topics::UpdateForumTopicRequest,
        features::forum::domain::validation::{
            FORUM_BODY_MAX_BYTES, FORUM_BODY_MAX_CHARS, FORUM_TITLE_MAX_BYTES,
            FORUM_TITLE_MAX_CHARS, ForumBody, ForumTitle,
        },
        util::extract::bounded_json::fully_escaped_json_string,
    };

    /// The text with the longest JSON form within both limits: as many four-byte
    /// characters as the byte limit allows once every character slot is used,
    /// the rest ASCII.
    fn longest_text(max_chars: usize, max_bytes: usize) -> String {
        let wide = (max_bytes - max_chars) / 3;
        format!(
            "{}{}",
            "\u{1F980}".repeat(wide),
            "a".repeat(max_chars - wide)
        )
    }

    #[test]
    fn the_longest_encoding_of_the_largest_topic_update_fits() -> Result<(), String> {
        let title = longest_text(FORUM_TITLE_MAX_CHARS, FORUM_TITLE_MAX_BYTES);
        let body = longest_text(FORUM_BODY_MAX_CHARS, FORUM_BODY_MAX_BYTES);
        ForumTitle::try_new(title.clone()).map_err(|error| format!("title: {error}"))?;
        ForumBody::try_new(body.clone()).map_err(|error| format!("body: {error}"))?;

        let json = format!(
            r#"{{"title":{},"body":{},"expected_revision":2147483647}}"#,
            fully_escaped_json_string(&title),
            fully_escaped_json_string(&body),
        );
        // Past the former 128 KiB ceiling, within the new one.
        assert!(json.len() > 128 * 1024);
        assert!(json.len() <= FORUM_JSON_BODY_MAX_BYTES);
        let parsed: UpdateForumTopicRequest =
            serde_json::from_str(&json).map_err(|error| error.to_string())?;
        assert_eq!(parsed.body, body);
        assert_eq!(parsed.title, title);
        Ok(())
    }
}
