//! History pages served from the message cache instead of PostgreSQL.

use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::{CachedChatMessage, LiveChatCache};
use crate::features::live_chat::domain::message::LIVE_CHAT_SENDER_KIND_GUEST;

/// A guest message whose id and creation time both follow `index`.
fn message(index: u8, created_at: Timestamp) -> CachedChatMessage {
    CachedChatMessage {
        live_chat_message_id: Uuid::from_u128(
            0x0190_0000_0000_7000_8000_0000_0000_0000 + u128::from(index),
        ),
        room_key: "main".to_owned(),
        user_id: None,
        guest_ip: None,
        sender_kind: LIVE_CHAT_SENDER_KIND_GUEST,
        sender_display_name: "Guest".to_owned(),
        sender_country_flag: None,
        user_profile_picture_url: None,
        message_body: "history".to_owned(),
        message_created_at: created_at,
        message_edited_at: None,
        message_deleted_at: None,
    }
}

/// Messages one second apart, oldest first, appended in the given order.
async fn append_in_order(cache: &LiveChatCache, start: Timestamp, order: &[u8]) {
    for index in order {
        let created_at = start + SignedDuration::from_secs(i64::from(*index));
        cache
            .append_persisted_chat_message(message(*index, created_at))
            .await;
    }
}

fn ids(page: Option<Vec<CachedChatMessage>>) -> Option<Vec<Uuid>> {
    page.map(|messages| {
        messages
            .iter()
            .map(|message| message.live_chat_message_id)
            .collect()
    })
}

fn id(index: u8) -> Uuid {
    message(index, Timestamp::UNIX_EPOCH).live_chat_message_id
}

#[tokio::test]
async fn a_page_inside_the_cache_is_the_slice_before_the_cursor() {
    let cache = LiveChatCache::new(1024 * 1024);
    append_in_order(&cache, Timestamp::now(), &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9]).await;

    assert_eq!(
        ids(cache.cached_page_before(id(7), 3).await),
        Some(vec![id(4), id(5), id(6)])
    );
    // Exactly `limit` older messages are cached: still a complete page.
    assert_eq!(
        ids(cache.cached_page_before(id(3), 3).await),
        Some(vec![id(0), id(1), id(2)])
    );
}

#[tokio::test]
async fn tied_timestamps_page_in_id_order() {
    let cache = LiveChatCache::new(1024 * 1024);
    let tied_at = Timestamp::now();
    for index in 0..5 {
        cache
            .append_persisted_chat_message(message(index, tied_at))
            .await;
    }

    assert_eq!(
        ids(cache.cached_page_before(id(4), 2).await),
        Some(vec![id(2), id(3)])
    );
    assert_eq!(
        ids(cache.cached_page_before(id(2), 2).await),
        Some(vec![id(0), id(1)])
    );
}

#[tokio::test]
async fn a_page_the_cache_cannot_complete_falls_back() {
    let cache = LiveChatCache::new(1024 * 1024);
    append_in_order(&cache, Timestamp::now(), &[0, 1, 2, 3, 4, 5, 6, 7]).await;

    // Fewer than `limit` older messages: older rows may exist only in the database.
    assert_eq!(ids(cache.cached_page_before(id(2), 3).await), None);
    // A cursor the cache does not hold, such as an evicted message.
    assert_eq!(ids(cache.cached_page_before(Uuid::now_v7(), 3).await), None);

    // A moderated message is gone from the cache: it cannot be a cursor, and
    // pages skip it exactly as the database query skips its tombstone.
    cache.remove_message(id(5)).await;
    assert_eq!(ids(cache.cached_page_before(id(5), 2).await), None);
    assert_eq!(
        ids(cache.cached_page_before(id(7), 3).await),
        Some(vec![id(3), id(4), id(6)])
    );
}

#[tokio::test]
async fn pages_reaching_evicted_history_fall_back() {
    let size = message(0, Timestamp::now()).estimated_bytes();
    let cache = LiveChatCache::new(size * 5);
    // Message 1 was cached before the older message 0, as when two sends
    // commit close together. The sixth append evicts message 1 first, leaving
    // a gap between the cached messages 0 and 2.
    append_in_order(&cache, Timestamp::now(), &[1, 0, 2, 3, 4, 5]).await;
    assert_eq!(cache.stats().await.message_count, 5);

    assert_eq!(ids(cache.cached_page_before(id(5), 4).await), None);
    assert_eq!(
        ids(cache.cached_page_before(id(5), 3).await),
        Some(vec![id(2), id(3), id(4)])
    );

    // A reload forgets the eviction point along with the messages.
    cache.clear_messages().await;
    append_in_order(&cache, Timestamp::now(), &[0, 1, 2, 3]).await;
    assert_eq!(
        ids(cache.cached_page_before(id(3), 3).await),
        Some(vec![id(0), id(1), id(2)])
    );
}
