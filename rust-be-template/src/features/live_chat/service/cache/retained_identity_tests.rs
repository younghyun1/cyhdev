use std::net::{IpAddr, Ipv4Addr};

use jiff::{SignedDuration, Timestamp};
use uuid::Uuid;

use super::ConnectionAdmission;
use super::{
    CachedChatMessage, ChatActor, ChatActorKey, ChatConnectionState, LiveChatCache,
    LiveChatServerEvent, TypingState,
};
use crate::{
    features::accounts::domain::account::DELETED_USER_DISPLAY_NAME,
    features::live_chat::domain::{
        ip_prefix::LiveChatIpPrefix,
        message::LIVE_CHAT_SENDER_KIND_USER,
        rtc::{RtcPeerPhase, RtcServerSignal},
    },
};

#[tokio::test]
async fn deletion_rewrites_bounded_messages_actors_and_rtc_events() {
    let cache = LiveChatCache::new(1024 * 1024);
    let user_id = Uuid::now_v7();
    let connection_id = Uuid::now_v7();
    let second_connection_id = Uuid::now_v7();
    let actor = ChatActor::user(
        user_id,
        "Original name".to_owned(),
        Some("country".to_owned()),
        Some("https://example.invalid/profile".to_owned()),
    );
    let (disconnect_tx, mut disconnect_rx) = tokio::sync::watch::channel(false);
    let (second_disconnect_tx, mut second_disconnect_rx) = tokio::sync::watch::channel(false);
    assert_eq!(
        cache
            .register_connection(
                connection_id,
                ChatConnectionState {
                    actor: actor.clone(),
                    authority_user_id: Some(user_id),
                    client_prefix: LiveChatIpPrefix::of(IpAddr::V4(Ipv4Addr::LOCALHOST)),
                    disconnect_tx,
                    room_key: "main".to_owned(),
                    connected_at: Timestamp::now(),
                },
            )
            .await,
        ConnectionAdmission::Admitted
    );
    assert_eq!(
        cache
            .register_connection(
                second_connection_id,
                ChatConnectionState {
                    actor: actor.clone(),
                    authority_user_id: Some(user_id),
                    client_prefix: LiveChatIpPrefix::of(IpAddr::V4(Ipv4Addr::LOCALHOST)),
                    disconnect_tx: second_disconnect_tx,
                    room_key: "main".to_owned(),
                    connected_at: Timestamp::now(),
                },
            )
            .await,
        ConnectionAdmission::Admitted
    );
    assert!(
        cache
            .set_typing(TypingState {
                actor: actor.clone(),
                room_key: "main".to_owned(),
                expires_at: Timestamp::now() + SignedDuration::from_secs(5),
            })
            .await
    );

    let message_id = Uuid::now_v7();
    cache
        .append_persisted_chat_message(CachedChatMessage {
            live_chat_message_id: message_id,
            room_key: "main".to_owned(),
            user_id: Some(user_id),
            guest_ip: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            sender_kind: LIVE_CHAT_SENDER_KIND_USER,
            sender_display_name: "Original name".to_owned(),
            sender_country_flag: Some("country".to_owned()),
            user_profile_picture_url: Some("https://example.invalid/profile".to_owned()),
            message_body: "Retained message".to_owned(),
            message_created_at: Timestamp::now(),
            message_edited_at: None,
            message_deleted_at: None,
        })
        .await;

    cache.anonymize_deleted_user(user_id).await;

    assert!(cache.is_connected_user_disabled(user_id));
    assert!(disconnect_rx.changed().await.is_ok());
    assert!(*disconnect_rx.borrow_and_update());
    assert!(second_disconnect_rx.changed().await.is_ok());
    assert!(*second_disconnect_rx.borrow_and_update());
    let messages = cache.get_recent_chat_messages(1).await;
    assert_eq!(messages.len(), 1);
    let message = match messages.first() {
        Some(message) => message,
        None => return,
    };
    assert_eq!(message.live_chat_message_id, message_id);
    assert!(message.user_id.is_none());
    assert!(message.guest_ip.is_none());
    assert_eq!(message.sender_display_name, DELETED_USER_DISPLAY_NAME);
    assert!(message.sender_country_flag.is_none());
    assert!(message.user_profile_picture_url.is_none());
    assert_eq!(message.message_body, "Retained message");
    let stats = cache.stats().await;
    assert_eq!(stats.used_bytes, message.estimated_bytes());

    let typing = cache.active_typing_actors(Timestamp::now(), 16).await;
    assert_eq!(typing.len(), 1);
    let typing_actor = match typing.first() {
        Some(actor) => actor,
        None => return,
    };
    assert_eq!(typing_actor.actor_key, ChatActorKey::User(Uuid::nil()));
    assert!(typing_actor.user_id.is_none());
    assert_eq!(typing_actor.display_name, DELETED_USER_DISPLAY_NAME);
    assert!(typing_actor.country_flag.is_none());
    assert!(typing_actor.user_profile_picture_url.is_none());

    let mut event = LiveChatServerEvent::Rtc(RtcServerSignal::PeerState {
        actor,
        phase: RtcPeerPhase::Joined,
        mic_on: true,
        cam_on: false,
    });
    cache.anonymize_event_for_public(&mut event);
    let LiveChatServerEvent::Rtc(RtcServerSignal::PeerState { actor, .. }) = event else {
        return;
    };
    assert!(actor.user_id.is_none());
    assert_eq!(actor.display_name, DELETED_USER_DISPLAY_NAME);

    cache.unregister_connection(connection_id).await;
    assert!(cache.is_connected_user_disabled(user_id));
    cache.unregister_connection(second_connection_id).await;
    assert!(!cache.is_connected_user_disabled(user_id));
}

fn retained_message(user_id: Option<Uuid>, body: &str) -> CachedChatMessage {
    CachedChatMessage {
        live_chat_message_id: Uuid::now_v7(),
        room_key: "main".to_owned(),
        user_id,
        guest_ip: None,
        sender_kind: LIVE_CHAT_SENDER_KIND_USER,
        sender_display_name: "Original name".to_owned(),
        sender_country_flag: Some("country".to_owned()),
        user_profile_picture_url: Some("https://example.invalid/profile".to_owned()),
        message_body: body.to_owned(),
        message_created_at: Timestamp::now(),
        message_edited_at: None,
        message_deleted_at: None,
    }
}

/// Eviction skips a queue entry whose recorded size no longer matches its
/// message, so a rewrite that missed an entry would pin that message in the
/// cache forever. Every message of the deleted account must still evict.
#[tokio::test]
async fn every_anonymized_message_stays_evictable() {
    const USER_MESSAGES: usize = 40;
    let user_id = Uuid::now_v7();
    let sample = retained_message(Some(user_id), "Retained message");
    // Room for the account's messages before the rewrite and nothing more.
    let cache = LiveChatCache::new(sample.estimated_bytes() * USER_MESSAGES);
    let mut user_message_ids = Vec::with_capacity(USER_MESSAGES);
    for _ in 0..USER_MESSAGES {
        let message = retained_message(Some(user_id), "Retained message");
        user_message_ids.push(message.live_chat_message_id);
        cache.append_persisted_chat_message(message).await;
    }
    assert_eq!(cache.stats().await.message_count, USER_MESSAGES);

    cache.anonymize_deleted_user(user_id).await;

    let anonymized = cache.get_recent_chat_messages(USER_MESSAGES).await;
    assert_eq!(anonymized.len(), USER_MESSAGES);
    assert!(anonymized.iter().all(|message| message.user_id.is_none()));
    let stats = cache.stats().await;
    assert_eq!(
        stats.used_bytes,
        anonymized
            .iter()
            .map(CachedChatMessage::estimated_bytes)
            .sum::<usize>()
    );

    // Newer messages from someone else push every anonymized message out.
    for _ in 0..USER_MESSAGES {
        cache
            .append_persisted_chat_message(retained_message(None, "Retained message"))
            .await;
    }
    let remaining = cache.get_recent_chat_messages(USER_MESSAGES * 2).await;
    assert!(
        remaining
            .iter()
            .all(|message| !user_message_ids.contains(&message.live_chat_message_id)),
        "an anonymized message survived eviction"
    );
    let stats = cache.stats().await;
    assert!(stats.used_bytes <= stats.max_bytes);
    assert_eq!(stats.message_count, remaining.len());
}
