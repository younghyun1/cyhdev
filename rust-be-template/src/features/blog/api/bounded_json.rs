//! Bounded JSON extraction for blog write endpoints.

use crate::{
    features::blog::domain::{
        comment::MAX_BLOG_COMMENT_CHARS,
        post::{
            MAX_BLOG_POST_MARKDOWN_CHARS, MAX_BLOG_POST_TAG_CHARS, MAX_BLOG_POST_TAGS,
            MAX_BLOG_POST_TITLE_CHARS,
        },
    },
    util::extract::bounded_json::{BoundedJson, JSON_ENVELOPE_BYTES, json_text_max_bytes},
};

/// Byte ceiling for a post create or update: the longest title, Markdown body and
/// tag list the domain accepts, each character written in its longest JSON form,
/// plus the separators and the remaining fields. A post of 500,000 Korean or
/// Chinese characters is 1.5 MB of raw UTF-8, so a ceiling below that refused
/// valid posts; this one is about 5.75 MiB. Only superusers reach these routes,
/// and the session check runs before the body is read.
pub const BLOG_JSON_BODY_MAX_BYTES: usize = json_text_max_bytes(MAX_BLOG_POST_TITLE_CHARS)
    + json_text_max_bytes(MAX_BLOG_POST_MARKDOWN_CHARS)
    + MAX_BLOG_POST_TAGS * (json_text_max_bytes(MAX_BLOG_POST_TAG_CHARS) + 1)
    + JSON_ENVELOPE_BYTES;

/// Byte ceiling for comment and vote bodies: the longest comment in its longest
/// JSON form plus the remaining fields, about 48 KiB.
pub const BLOG_SOCIAL_JSON_BODY_MAX_BYTES: usize =
    json_text_max_bytes(MAX_BLOG_COMMENT_CHARS) + JSON_ENVELOPE_BYTES;

/// Post create and update bodies.
pub type BlogJson<T> = BoundedJson<T, BLOG_JSON_BODY_MAX_BYTES>;

/// Comment and vote bodies, which never need the post-sized allowance.
pub type BlogSocialJson<T> = BoundedJson<T, BLOG_SOCIAL_JSON_BODY_MAX_BYTES>;

#[cfg(test)]
#[path = "bounded_json_tests.rs"]
mod tests;
