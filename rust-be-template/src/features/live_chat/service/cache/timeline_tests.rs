//! History pages served from the message cache instead of PostgreSQL.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::{CachedChatMessage, LiveChatCache};
use crate::features::live_chat::domain::message::LIVE_CHAT_SENDER_KIND_GUEST;

/// A guest message whose id and creation time both follow `index`.
fn message(index: u32, created_at: Timestamp) -> CachedChatMessage {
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
async fn append_in_order(cache: &LiveChatCache, start: Timestamp, order: &[u32]) {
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

fn id(index: u32) -> Uuid {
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

/// Index of a message built by [`message`], read back from its id.
fn index_of(message: &CachedChatMessage) -> Option<u32> {
    let offset = message
        .live_chat_message_id
        .as_u128()
        .checked_sub(id(0).as_u128())?;
    u32::try_from(offset).ok()
}

/// Position in the append order of message `index` when each pair is appended
/// newer first: 1, 0, 3, 2, 5, 4, ...
fn append_position(index: u32) -> usize {
    let position = if index % 2 == 1 { index - 1 } else { index + 1 };
    position as usize
}

/// Evictions race history reads here. Each pair commits newer first, so the
/// byte budget keeps evicting a message whose older neighbour stays cached.
/// A page may decline, but a page it serves must not skip a message that was
/// cached before the read began: the client would never page that one in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pages_served_while_messages_are_evicted_skip_nothing() -> Result<(), String> {
    const WINDOW: usize = 6;
    const MESSAGES: u32 = 60_000;
    let size = message(0, Timestamp::now()).estimated_bytes();
    let cache = Arc::new(LiveChatCache::new(size * WINDOW));
    let appended = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let start = Timestamp::now();

    let mut readers = Vec::new();
    for _ in 0..3 {
        let cache = Arc::clone(&cache);
        let appended = Arc::clone(&appended);
        let done = Arc::clone(&done);
        readers.push(tokio::spawn(async move {
            let mut skipped = Vec::new();
            while !done.load(Ordering::SeqCst) && skipped.is_empty() {
                let before_read = appended.load(Ordering::SeqCst);
                for cursor in cache.get_recent_chat_messages(WINDOW).await {
                    let Some(cursor_index) = index_of(&cursor) else {
                        continue;
                    };
                    let Some(page) = cache
                        .cached_page_before(cursor.live_chat_message_id, 2)
                        .await
                    else {
                        continue;
                    };
                    let served: Vec<u32> = page.iter().filter_map(index_of).collect();
                    let Some(oldest) = served.first().copied() else {
                        continue;
                    };
                    let missing = (oldest..cursor_index).find(|index| {
                        !served.contains(index) && append_position(*index) < before_read
                    });
                    if let Some(missing) = missing {
                        skipped.push((cursor_index, served, missing));
                    }
                }
                tokio::task::yield_now().await;
            }
            skipped
        }));
    }

    let writer = {
        let cache = Arc::clone(&cache);
        let appended = Arc::clone(&appended);
        tokio::spawn(async move {
            for pair in 0..MESSAGES / 2 {
                for index in [2 * pair + 1, 2 * pair] {
                    let created_at = start + SignedDuration::from_millis(i64::from(index));
                    cache
                        .append_persisted_chat_message(message(index, created_at))
                        .await;
                    appended.fetch_add(1, Ordering::SeqCst);
                }
            }
        })
    };
    let wrote = tokio::time::timeout(Duration::from_secs(30), writer).await;
    done.store(true, Ordering::SeqCst);
    if !matches!(wrote, Ok(Ok(()))) {
        return Err("the writer did not finish".to_owned());
    }
    for reader in readers {
        let skipped = match reader.await {
            Ok(skipped) => skipped,
            Err(error) => return Err(format!("reader failed: {error}")),
        };
        if !skipped.is_empty() {
            return Err(format!("pages skipped a cached message: {skipped:?}"));
        }
    }
    Ok(())
}
