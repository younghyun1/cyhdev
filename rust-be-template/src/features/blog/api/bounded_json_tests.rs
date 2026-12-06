use axum::{
    body::Body,
    extract::FromRequest,
    http::{HeaderValue, Request, StatusCode, header::CONTENT_TYPE},
};

use super::{BLOG_JSON_BODY_MAX_BYTES, BLOG_SOCIAL_JSON_BODY_MAX_BYTES, BlogJson, BlogSocialJson};
use crate::{
    dto::requests::blog::{
        submit_comment::SubmitCommentRequest, submit_post_request::SubmitPostRequest,
    },
    features::blog::domain::{
        comment::MAX_BLOG_COMMENT_CHARS,
        post::{
            MAX_BLOG_POST_MARKDOWN_CHARS, MAX_BLOG_POST_TAG_CHARS, MAX_BLOG_POST_TAGS,
            MAX_BLOG_POST_TITLE_CHARS,
        },
    },
    util::extract::bounded_json::{BoundedJson, fully_escaped_json_string},
};

const CRAB: &str = "\u{1F980}";

fn json_request(body: String) -> Request<Body> {
    let mut request = Request::new(Body::from(body));
    request
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    request
}

/// The longest post the domain accepts, written by `encode` for every text field.
fn largest_post(character: &str, encode: fn(&str) -> String) -> String {
    let tag = encode(&character.repeat(MAX_BLOG_POST_TAG_CHARS));
    let tags = vec![tag; MAX_BLOG_POST_TAGS].join(",");
    format!(
        r#"{{"post_title":{},"post_content":{},"post_tags":[{tags}],"post_is_published":true}}"#,
        encode(&character.repeat(MAX_BLOG_POST_TITLE_CHARS)),
        encode(&character.repeat(MAX_BLOG_POST_MARKDOWN_CHARS)),
    )
}

fn raw_json_string(text: &str) -> String {
    format!("\"{text}\"")
}

/// Pads a JSON object with spaces before its closing brace to exactly `length` bytes.
fn padded_to(body: &str, length: usize) -> Result<String, String> {
    let open = body
        .strip_suffix('}')
        .ok_or_else(|| "the body is not an object".to_owned())?;
    let padding = length
        .checked_sub(body.len())
        .ok_or_else(|| format!("the body is already {} bytes", body.len()))?;
    Ok(format!("{open}{}}}", " ".repeat(padding)))
}

async fn parse_post(body: String) -> Result<SubmitPostRequest, StatusCode> {
    BlogJson::<SubmitPostRequest>::from_request(json_request(body), &())
        .await
        .map(|BoundedJson(post)| post)
        .map_err(|error| error.http_status_code)
}

#[tokio::test]
async fn a_post_of_the_largest_length_in_hangul_or_han_is_accepted() -> Result<(), String> {
    for character in ["한", "界"] {
        let body = largest_post(character, raw_json_string);
        // Raw UTF-8 alone is past the old 1 MiB ceiling.
        assert!(body.len() > 1024 * 1024);
        let post = parse_post(body)
            .await
            .map_err(|status| format!("a valid {character} post was refused with {status}"))?;
        assert_eq!(
            post.post_content.chars().count(),
            MAX_BLOG_POST_MARKDOWN_CHARS
        );
        assert_eq!(post.post_tags.len(), MAX_BLOG_POST_TAGS);
    }
    Ok(())
}

#[tokio::test]
async fn the_longest_encoding_of_the_largest_post_fits_and_one_more_byte_is_refused()
-> Result<(), String> {
    let body = largest_post(CRAB, fully_escaped_json_string);
    let post = parse_post(padded_to(&body, BLOG_JSON_BODY_MAX_BYTES)?)
        .await
        .map_err(|status| format!("the largest valid post was refused with {status}"))?;
    assert_eq!(post.post_title.chars().count(), MAX_BLOG_POST_TITLE_CHARS);
    assert_eq!(
        post.post_content.chars().count(),
        MAX_BLOG_POST_MARKDOWN_CHARS
    );

    let refused = parse_post(padded_to(&body, BLOG_JSON_BODY_MAX_BYTES + 1)?).await;
    assert_eq!(refused.err(), Some(StatusCode::PAYLOAD_TOO_LARGE));
    Ok(())
}

#[tokio::test]
async fn the_longest_encoding_of_the_largest_comment_fits_and_one_more_byte_is_refused()
-> Result<(), String> {
    let content = fully_escaped_json_string(&CRAB.repeat(MAX_BLOG_COMMENT_CHARS));
    let body = format!(
        r#"{{"is_guest":false,"parent_comment_id":"00000000-0000-7000-8000-000000000000","comment_content":{content}}}"#
    );
    let accepted = BlogSocialJson::<SubmitCommentRequest>::from_request(
        json_request(padded_to(&body, BLOG_SOCIAL_JSON_BODY_MAX_BYTES)?),
        &(),
    )
    .await;
    match accepted {
        Ok(BoundedJson(comment)) => {
            assert_eq!(
                comment.comment_content.chars().count(),
                MAX_BLOG_COMMENT_CHARS
            );
        }
        Err(error) => return Err(format!("the largest valid comment was refused: {error}")),
    }

    let refused = BlogSocialJson::<SubmitCommentRequest>::from_request(
        json_request(padded_to(&body, BLOG_SOCIAL_JSON_BODY_MAX_BYTES + 1)?),
        &(),
    )
    .await;
    assert!(matches!(
        refused,
        Err(error) if error.http_status_code == StatusCode::PAYLOAD_TOO_LARGE
    ));
    Ok(())
}
