use std::net::IpAddr;

use tracing::{error, info};
use uuid::Uuid;

use super::{
    super::domain::{
        ban::LIVE_CHAT_ABUSE_BAN_DURATION, ip_prefix::LiveChatIpPrefix,
        message::DEFAULT_LIVE_CHAT_ROOM,
    },
    super::error::LiveChatError,
    cache::{
        BanCacheLookup, CachedChatMessage, CachedLiveChatBan, ChatActor,
        LIVE_CHAT_BAN_INDEX_MAX_ENTRIES,
    },
    live_chat_service::LiveChatService,
};

/// Startup cache input bound; the 128 MiB byte budget still applies after load.
const LIVE_CHAT_STARTUP_MESSAGE_LIMIT: i64 = 50_000;

impl LiveChatService {
    pub async fn prune_runtime(&self, now: jiff::Timestamp) {
        self.cache.clear_expired_rate_windows(now).await;
        self.cache.clear_expired_typing(now).await;
    }

    /// Drop rate windows that can no longer affect the one-second limit, so
    /// the bounded table only holds senders active in the last two seconds.
    pub async fn prune_stale_rate_windows(&self, now: jiff::Timestamp) {
        self.cache.clear_stale_rate_windows(now).await;
    }

    pub async fn enrich_messages(
        &self,
        messages: &mut [CachedChatMessage],
    ) -> Result<(), LiveChatError> {
        let user_ids = messages
            .iter()
            .filter_map(|message| message.user_id)
            .collect::<Vec<_>>();
        let presentation = self.repository.user_presentation(&user_ids).await?;
        let country_codes = presentation
            .country_codes
            .values()
            .copied()
            .collect::<Vec<_>>();
        let flags = self.country_flags.country_flags(&country_codes).await;
        for message in messages {
            if let Some(user_id) = message.user_id
                && presentation.deleted_user_ids.contains(&user_id)
            {
                let _ = message.anonymize_deleted_user(user_id);
                continue;
            }
            if message.sender_country_flag.is_none() {
                message.sender_country_flag = match message.user_id {
                    Some(user_id) => match presentation.country_codes.get(&user_id) {
                        Some(code) => flags.get(code).cloned(),
                        None => None,
                    },
                    None => match message
                        .guest_ip
                        .and_then(|ip| self.geo_ip.country_alpha2(ip))
                    {
                        Some(code) => self.alpha2_flags.flag(&code).await,
                        None => None,
                    },
                };
            }
            if message.user_profile_picture_url.is_none()
                && let Some(user_id) = message.user_id
                && let Some(url) = presentation.profile_urls.get(&user_id)
            {
                message.user_profile_picture_url = Some(url.clone());
            }
        }
        Ok(())
    }

    /// One page of room history, oldest first: the newest messages, or the
    /// messages immediately older than `before`.
    ///
    /// Pages are served from the message cache whenever it holds them. Cached
    /// messages already carry the sender's flag and profile picture from when
    /// they were cached and are rewritten when an account is deleted, so such
    /// a page needs no database round trip. Only a cursor page the cache
    /// cannot prove complete reads PostgreSQL and is enriched there.
    pub async fn page_messages(
        &self,
        before: Option<Uuid>,
        limit: usize,
    ) -> Result<Vec<CachedChatMessage>, LiveChatError> {
        let limit = limit.clamp(1, 100);
        let Some(before) = before else {
            let mut messages = self.cache.get_recent_chat_messages(limit).await;
            self.cache.anonymize_messages_for_public(&mut messages);
            return Ok(messages);
        };
        if let Some(mut messages) = self.cache.cached_page_before(before, limit).await {
            self.cache.anonymize_messages_for_public(&mut messages);
            return Ok(messages);
        }
        let mut messages = self
            .repository
            .messages_before(before, limit)
            .await?
            .into_iter()
            .map(|message| CachedChatMessage::from_persisted(message, &self.guest_identity))
            .collect::<Vec<_>>();
        self.enrich_messages(&mut messages).await?;
        Ok(messages)
    }

    /// Startup synchronization of live-chat state with PostgreSQL.
    ///
    /// No SFU room survives a restart, so call rows the previous process left
    /// open are closed first. The message cache is then rebuilt from the one
    /// room the service serves, newest first through the room keyset index.
    pub async fn synchronize_messages(&self) -> Result<usize, LiveChatError> {
        self.close_open_calls().await?;
        let rows = self
            .repository
            .recent_messages(DEFAULT_LIVE_CHAT_ROOM, LIVE_CHAT_STARTUP_MESSAGE_LIMIT)
            .await?;
        self.cache.clear_messages().await;
        let count = rows.len();
        let mut messages = rows
            .into_iter()
            .map(|message| CachedChatMessage::from_persisted(message, &self.guest_identity))
            .collect::<Vec<_>>();
        self.enrich_messages(&mut messages).await?;
        for message in messages {
            self.cache.append_persisted_chat_message(message).await;
        }
        info!(rows_synchronized = count, "Synchronized live chat cache");
        Ok(count)
    }

    pub async fn synchronize_bans(&self) -> Result<usize, LiveChatError> {
        let mut bans = self
            .repository
            .active_bans((LIVE_CHAT_BAN_INDEX_MAX_ENTRIES + 1) as i64)
            .await?;
        let source_complete = bans.len() <= LIVE_CHAT_BAN_INDEX_MAX_ENTRIES;
        if !source_complete {
            bans.truncate(LIVE_CHAT_BAN_INDEX_MAX_ENTRIES);
        }
        let count = bans.len();
        self.cache.sync_bans(bans, source_complete).await;
        let stats = self.cache.ban_stats();
        info!(
            user_entries = stats.user_entries,
            ip_entries = stats.ip_entries,
            max_entries_per_index = stats.max_entries_per_index,
            complete = stats.complete,
            hits = stats.hits,
            misses = stats.misses,
            database_read_throughs = stats.database_read_throughs,
            rejected_admissions = stats.rejected_admissions,
            "Synchronized live chat ban indexes"
        );
        Ok(count)
    }

    pub async fn is_actor_banned(&self, user_id: Option<Uuid>, ip: IpAddr) -> bool {
        match self.cache.lookup_ban(user_id, ip).await {
            BanCacheLookup::Banned => return true,
            BanCacheLookup::NotBanned => return false,
            BanCacheLookup::DatabaseReadThroughRequired => {}
        }
        self.cache.record_ban_database_read_through();
        match self.repository.active_ban_for(user_id, ip).await {
            Ok(Some(ban)) => {
                let _ = self.cache.cache_ban(CachedLiveChatBan::from(ban)).await;
                true
            }
            Ok(None) => false,
            Err(error_value) => {
                error!(error = %error_value, user_id = ?user_id, client_ip = %ip, "Live chat ban read-through failed closed");
                true
            }
        }
    }

    pub async fn persist_message(
        &self,
        actor: &ChatActor,
        body: String,
    ) -> Option<CachedChatMessage> {
        match self.repository.insert_message(actor, body).await {
            Ok(message) => {
                let mut cached = CachedChatMessage::from_persisted(message, &self.guest_identity);
                cached.sender_country_flag = actor.country_flag.clone();
                cached.user_profile_picture_url = actor.user_profile_picture_url.clone();
                if let Some(user_id) = cached.user_id
                    && self.cache.is_connected_user_disabled(user_id)
                {
                    let _ = cached.anonymize_deleted_user(user_id);
                }
                Some(cached)
            }
            Err(error_value) => {
                error!(error = %error_value, user_id = ?actor.user_id, "Failed to persist live chat message");
                None
            }
        }
    }

    /// Persist a 24-hour abuse ban for the sender's address group (IPv4 exact,
    /// IPv6 /64) and account.
    pub async fn persist_abuse_ban(
        &self,
        actor: &ChatActor,
        ip: IpAddr,
    ) -> Option<CachedLiveChatBan> {
        let network = LiveChatIpPrefix::of(ip).network();
        let expires_at = jiff::Timestamp::now() + LIVE_CHAT_ABUSE_BAN_DURATION;
        match self
            .repository
            .insert_abuse_ban(actor, network, expires_at)
            .await
        {
            Ok(ban) => Some(CachedLiveChatBan::from(ban)),
            Err(error_value) => {
                error!(error = %error_value, user_id = ?actor.user_id, client_ip = %ip, "Failed to persist live chat ban");
                None
            }
        }
    }
}
