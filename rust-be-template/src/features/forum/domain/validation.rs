//! Strict forum input and pagination bounds.

use nutype::nutype;

pub const DEFAULT_TOPIC_PAGE_SIZE: u16 = 25;
pub const DEFAULT_REPLY_PAGE_SIZE: u16 = 50;
pub const DEFAULT_NOTIFICATION_PAGE_SIZE: u16 = 50;
pub const DEFAULT_AUDIT_PAGE_SIZE: u16 = 50;

pub const FORUM_TITLE_MAX_CHARS: usize = 160;
pub const FORUM_TITLE_MAX_BYTES: usize = 512;
pub const FORUM_BODY_MAX_CHARS: usize = 20_000;
pub const FORUM_BODY_MAX_BYTES: usize = 65_536;
pub const FORUM_REASON_MAX_CHARS: usize = 500;
pub const FORUM_REASON_MAX_BYTES: usize = 2_000;

#[nutype(
    sanitize(trim),
    validate(
        len_char_min = 3,
        len_char_max = FORUM_TITLE_MAX_CHARS,
        predicate = title_fits_bytes
    ),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Display, TryFrom, FromStr)
)]
pub struct ForumTitle(String);

#[nutype(
    sanitize(trim),
    validate(
        len_char_min = 1,
        len_char_max = FORUM_BODY_MAX_CHARS,
        predicate = body_fits_bytes
    ),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Display, TryFrom, FromStr)
)]
pub struct ForumBody(String);

#[nutype(
    sanitize(trim),
    validate(
        len_char_min = 8,
        len_char_max = FORUM_REASON_MAX_CHARS,
        predicate = reason_fits_bytes
    ),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Display, TryFrom, FromStr)
)]
pub struct ForumModerationReason(String);

#[nutype(
    sanitize(trim),
    validate(
        len_char_min = 1,
        len_char_max = 128,
        predicate = valid_search
    ),
    derive(Debug, Clone, PartialEq, Eq, AsRef, Display, TryFrom, FromStr)
)]
pub struct ForumSearch(String);

#[nutype(
    validate(greater_or_equal = 1, less_or_equal = 100),
    derive(Debug, Clone, Copy, PartialEq, Eq, Into, TryFrom)
)]
pub struct ForumPageSize(u16);

fn title_fits_bytes(value: &str) -> bool {
    value.len() <= FORUM_TITLE_MAX_BYTES && text_is_postgres_safe(value)
}

fn body_fits_bytes(value: &str) -> bool {
    value.len() <= FORUM_BODY_MAX_BYTES && text_is_postgres_safe(value)
}

fn reason_fits_bytes(value: &str) -> bool {
    value.len() <= FORUM_REASON_MAX_BYTES && text_is_postgres_safe(value)
}

fn valid_search(value: &str) -> bool {
    value.len() <= 512
        && text_is_postgres_safe(value)
        && value.split_whitespace().take(17).count() <= 16
}

fn text_is_postgres_safe(value: &str) -> bool {
    // PostgreSQL text rejects NUL at the protocol boundary. Reject it as a
    // client error instead of surfacing an avoidable database failure.
    !value.contains('\0')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_parsing_preserves_forum_sanitization_and_rejections() {
        assert!(
            matches!("  valid title  ".parse::<ForumTitle>(), Ok(value) if value.as_ref() == "valid title")
        );
        assert!(
            matches!("  valid body  ".parse::<ForumBody>(), Ok(value) if value.as_ref() == "valid body")
        );
        assert!(
            matches!("  valid reason  ".parse::<ForumModerationReason>(), Ok(value) if value.as_ref() == "valid reason")
        );
        assert!(
            matches!("  valid query  ".parse::<ForumSearch>(), Ok(value) if value.as_ref() == "valid query")
        );
        for value in ["   ", "invalid\0text"] {
            assert!(value.parse::<ForumTitle>().is_err());
            assert!(value.parse::<ForumBody>().is_err());
            assert!(value.parse::<ForumModerationReason>().is_err());
            assert!(value.parse::<ForumSearch>().is_err());
        }
        assert!("short".parse::<ForumModerationReason>().is_err());
    }

    #[test]
    fn character_and_byte_limits_agree_with_database_checks() {
        assert!(ForumTitle::try_new("가".repeat(160)).is_ok());
        assert!(ForumTitle::try_new("🙂".repeat(160)).is_err());
        assert!(ForumBody::try_new("a".repeat(20_000)).is_ok());
        assert!(ForumBody::try_new("a".repeat(20_001)).is_err());
        assert!(ForumBody::try_new("🙂".repeat(16_384)).is_ok());
        assert!(ForumBody::try_new("🙂".repeat(16_385)).is_err());
        assert!(ForumModerationReason::try_new("short").is_err());
        assert!(ForumTitle::try_new("valid\0title").is_err());
        assert!(ForumBody::try_new("valid\0body").is_err());
        assert!(ForumModerationReason::try_new("valid reason\0text").is_err());
    }

    #[test]
    fn search_work_is_token_bounded() {
        assert!(ForumSearch::try_new("one two three").is_ok());
        assert!(
            ForumSearch::try_new((0..17).map(|_| "term").collect::<Vec<_>>().join(" ")).is_err()
        );
        assert!(ForumSearch::try_new("valid\0query").is_err());
    }
}
