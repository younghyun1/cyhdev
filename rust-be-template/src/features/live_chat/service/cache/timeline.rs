//! Byte-bounded message timeline: admission, FIFO eviction, and range reads.

use std::{
    collections::VecDeque,
    sync::{Arc, atomic::Ordering},
};

use scc::Guard;
use uuid::Uuid;

use super::{CachedChatMessage, ChatTimelineKey, LiveChatCache, message::ChatEvictionKey};

impl LiveChatCache {
    pub async fn clear_messages(&self) {
        let mut eviction_queue = self.eviction_queue.lock().await;
        self.messages_by_id.clear_async().await;
        self.timeline.clear();
        eviction_queue.clear();
        self.evicted_through_micros
            .store(i64::MIN, Ordering::SeqCst);
        self.total_bytes.store(0, Ordering::SeqCst);
        self.message_count.store(0, Ordering::SeqCst);
    }

    pub async fn append_persisted_chat_message(&self, message: CachedChatMessage) {
        let mut eviction_queue = self.eviction_queue.lock().await;
        let estimated_bytes = message.estimated_bytes();
        let timeline_key = ChatTimelineKey::from_message(&message);
        let message_id = message.live_chat_message_id;
        let message = Arc::new(message);

        if let Some(previous) = self.messages_by_id.upsert_async(message_id, message).await {
            let previous_timeline_key = ChatTimelineKey::from_message(&previous);
            let _ = self.timeline.remove_async(&previous_timeline_key).await;
            eviction_queue.retain(|entry| entry.live_chat_message_id != message_id);
            self.total_bytes
                .fetch_sub(previous.estimated_bytes(), Ordering::SeqCst);
            self.message_count.fetch_sub(1, Ordering::SeqCst);
        }

        let _ = self
            .timeline
            .insert_async(timeline_key.clone(), message_id)
            .await;
        eviction_queue.push_back(ChatEvictionKey {
            live_chat_message_id: message_id,
            timeline_key,
            estimated_bytes,
        });
        self.total_bytes
            .fetch_add(estimated_bytes, Ordering::SeqCst);
        self.message_count.fetch_add(1, Ordering::SeqCst);
        self.evict_over_budget(&mut eviction_queue).await;
    }

    pub(super) async fn evict_over_budget(&self, eviction_queue: &mut VecDeque<ChatEvictionKey>) {
        while self.total_bytes.load(Ordering::SeqCst) > self.max_bytes {
            let eviction_key = match eviction_queue.pop_front() {
                Some(entry) => entry,
                None => return,
            };
            if let Some((_, removed)) = self
                .messages_by_id
                .remove_if_async(&eviction_key.live_chat_message_id, |message| {
                    ChatTimelineKey::from_message(message) == eviction_key.timeline_key
                        && message.estimated_bytes() == eviction_key.estimated_bytes
                })
                .await
            {
                // The mark rises before the index entry goes. A history read that
                // scans past the missing entry then loads the raised mark and
                // declines its page; in the other order it could load the old mark
                // and serve a page with this message silently left out.
                self.evicted_through_micros.fetch_max(
                    eviction_key.timeline_key.message_created_at_micros,
                    Ordering::SeqCst,
                );
                let _ = self.timeline.remove_async(&eviction_key.timeline_key).await;
                self.total_bytes
                    .fetch_sub(removed.estimated_bytes(), Ordering::SeqCst);
                self.message_count.fetch_sub(1, Ordering::SeqCst);
            }
        }
    }

    pub async fn get_recent_chat_messages(&self, limit: usize) -> Vec<CachedChatMessage> {
        let ids = {
            let guard = Guard::new();
            let mut ids = Vec::with_capacity(limit);
            let mut iter = self.timeline.iter(&guard);
            while ids.len() < limit {
                match iter.next_back() {
                    Some((_, message_id)) => ids.push(*message_id),
                    None => break,
                }
            }
            ids.reverse();
            ids
        };
        self.messages_for_ids(ids).await
    }

    /// The page of `limit` messages immediately older than the cached message
    /// `before`, oldest first, or `None` when the cache cannot prove that page
    /// is complete and the caller must read PostgreSQL instead.
    ///
    /// The cache holds the newest visible messages of the room, so a page
    /// taken from inside it equals the database page. It declines when the
    /// cursor is not cached (evicted, or a moderation tombstone), when fewer
    /// than `limit` older messages are cached (the page would cross the
    /// cache's oldest edge), and when the page reaches back to a point where
    /// the byte budget has evicted messages.
    pub async fn cached_page_before(
        &self,
        before: Uuid,
        limit: usize,
    ) -> Option<Vec<CachedChatMessage>> {
        let cursor = self.timeline_key_for_message(before).await?;
        let ids = {
            let guard = Guard::new();
            let mut ids = Vec::with_capacity(limit);
            let mut oldest_micros = None;
            let mut range = self.timeline.range(..cursor.clone(), &guard);
            while ids.len() < limit {
                match range.next_back() {
                    Some((key, message_id)) if key.room_key == cursor.room_key => {
                        ids.push(*message_id);
                        oldest_micros = Some(key.message_created_at_micros);
                    }
                    _ => break,
                }
            }
            let evicted_through = self.evicted_through_micros.load(Ordering::SeqCst);
            let complete =
                ids.len() == limit && oldest_micros.is_some_and(|oldest| oldest > evicted_through);
            if !complete {
                return None;
            }
            ids.reverse();
            ids
        };
        let page = self.messages_for_ids(ids).await;
        // A message evicted or moderated between the index scan and the read
        // leaves the page short; the database page is then the exact answer.
        (page.len() == limit).then_some(page)
    }

    async fn messages_for_ids(&self, ids: Vec<Uuid>) -> Vec<CachedChatMessage> {
        let mut messages = Vec::with_capacity(ids.len());
        for message_id in ids {
            if let Some(message) = self
                .messages_by_id
                .read_async(&message_id, |_, message| (**message).clone())
                .await
            {
                messages.push(message);
            }
        }
        messages
    }

    async fn timeline_key_for_message(&self, message_id: Uuid) -> Option<ChatTimelineKey> {
        self.messages_by_id
            .read_async(&message_id, |_, message| {
                ChatTimelineKey::from_message(message)
            })
            .await
    }
}
