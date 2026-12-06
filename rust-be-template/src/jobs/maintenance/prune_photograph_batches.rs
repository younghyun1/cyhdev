//! Periodic eviction of terminal/stuck photograph batch sessions.
//!
//! The photography service evicts terminal or stuck sessions and their temporary
//! directories; this job only supplies the current time and logs the count.

use std::sync::Arc;

use jiff::Timestamp;

use crate::init::state::ServerState;

pub async fn prune_photograph_batches(state: Arc<ServerState>) {
    let now = Timestamp::now();
    let evicted = state.photography_service().prune_batches(now).await;
    if evicted > 0 {
        tracing::info!(
            evicted_batches = evicted,
            "Pruned terminal/stuck photograph batch sessions"
        );
    }
}
