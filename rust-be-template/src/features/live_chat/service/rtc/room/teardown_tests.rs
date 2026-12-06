use std::{sync::Arc, time::Duration};

use tokio::sync::{broadcast, mpsc};
use uuid::Uuid;

use crate::features::live_chat::{
    domain::actor::ChatActor,
    service::rtc::{
        peer::{RtcPeer, RtcPeerEventHandler, RtcPeerIdentity},
        room::RtcRoom,
        test_engine::loopback_engine,
    },
};

/// Whether the actor could join now; gives back what the probe took.
fn rejoin_admitted(room: &RtcRoom, actor: &ChatActor) -> bool {
    if !room.try_reserve() {
        return false;
    }
    let admitted = room.try_reserve_actor(&actor.actor_key);
    if admitted {
        room.release_participant(&actor.actor_key);
    } else {
        room.release_slot();
    }
    admitted
}

/// The SFU drops a peer on its own task while the client leaves and joins
/// again on the same connection. That leave must not return until the
/// dropped peer's actor key is free, or the rejoin is refused as a second tab.
#[tokio::test]
async fn a_leave_during_another_teardown_returns_once_the_key_is_free() -> anyhow::Result<()> {
    let engine = loopback_engine().await?;
    let (broadcast_tx, _) = broadcast::channel(4);
    let room = RtcRoom::new("main".to_owned(), Uuid::now_v7(), broadcast_tx, 2);
    let actor = ChatActor::user(Uuid::now_v7(), "caller".to_owned(), None, None);
    anyhow::ensure!(room.try_reserve() && room.try_reserve_actor(&actor.actor_key));
    let connection = engine
        .new_peer_connection(RtcPeerEventHandler::new())
        .await?;
    let (signal_tx, _signal_rx) = mpsc::channel(4);
    let peer = RtcPeer::new(
        RtcPeerIdentity {
            connection_id: Uuid::now_v7(),
            actor: actor.clone(),
            participant_id: Uuid::now_v7(),
        },
        connection,
        signal_tx,
        engine.candidate_policy(),
        false,
        false,
    );
    room.register_peer(Arc::clone(&peer)).await;

    // The SFU's own teardown starts and stops inside `close`.
    let paused = peer.hold_close().await;
    let dropped = {
        let room = Arc::clone(&room);
        let connection_id = peer.connection_id;
        tokio::spawn(async move { room.teardown_peer(connection_id).await })
    };
    for _ in 0..100 {
        if peer.is_torn_down() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    anyhow::ensure!(peer.is_torn_down(), "the concurrent teardown never started");

    let mut leave = {
        let room = Arc::clone(&room);
        let peer = Arc::clone(&peer);
        tokio::spawn(async move { room.leave_peer(&peer, None).await })
    };
    anyhow::ensure!(
        tokio::time::timeout(Duration::from_millis(100), &mut leave)
            .await
            .is_err(),
        "the leave returned while the other teardown still held the key"
    );
    anyhow::ensure!(!rejoin_admitted(&room, &actor));

    drop(paused);
    tokio::time::timeout(Duration::from_secs(5), leave).await??;
    // The rejoin that follows the leave on the same connection is admitted.
    anyhow::ensure!(rejoin_admitted(&room, &actor));
    tokio::time::timeout(Duration::from_secs(5), dropped).await??;
    Ok(())
}
