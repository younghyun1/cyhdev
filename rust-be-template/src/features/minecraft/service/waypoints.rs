//! Database-current administrator authority for public marker mutations, and a bounded
//! public read.

use crate::features::{
    accounts::service::account_service::AccountService,
    minecraft::{
        domain::{
            map_query::identifier,
            waypoint::{Waypoint, WaypointInput},
        },
        error::MapError,
        repository::waypoints::WaypointRepository,
    },
};
use std::sync::Arc;
use tokio::sync::{Semaphore, SemaphorePermit};
use uuid::Uuid;

/// Public list reads that may hold or wait for a pooled connection at the same time.
/// One read is a single indexed query of at most 256 rows, so four in flight serve far
/// more visitors than the map has while leaving the pool to the rest of the site.
const PUBLIC_READS: usize = 4;

pub struct WaypointService {
    repository: WaypointRepository,
    accounts: Arc<AccountService>,
    /// The Minecraft routes skip the per-client request budget so that tile fan-out is
    /// not charged to it. The list is the only one of those routes that reaches
    /// PostgreSQL without a login, so it carries this bound of its own.
    public_reads: Semaphore,
}

/// Refuse instead of queueing: waiting readers would hold their requests open against
/// the connection pool that every other feature shares.
fn admit(reads: &Semaphore) -> Result<SemaphorePermit<'_>, MapError> {
    match reads.try_acquire() {
        Ok(permit) => Ok(permit),
        Err(_) => Err(MapError::Busy),
    }
}

impl WaypointService {
    pub fn new(repository: WaypointRepository, accounts: Arc<AccountService>) -> Self {
        Self {
            repository,
            accounts,
            public_reads: Semaphore::new(PUBLIC_READS),
        }
    }

    pub async fn list(&self, world: &str) -> Result<Vec<Waypoint>, MapError> {
        if !identifier(world) {
            return Err(MapError::Invalid);
        }
        let _admitted = admit(&self.public_reads)?;
        self.repository.list(world).await
    }

    pub async fn save(
        &self,
        actor: Uuid,
        id: Option<Uuid>,
        input: WaypointInput,
    ) -> Result<Waypoint, MapError> {
        if !input.valid() || id.is_some_and(|id| id.is_nil()) {
            return Err(MapError::Invalid);
        }
        let _authority = self
            .accounts
            .acquire_current_younghyun_authority(actor)
            .await?;
        self.repository.save(id, input).await
    }

    pub async fn delete(&self, actor: Uuid, id: Uuid) -> Result<(), MapError> {
        if id.is_nil() {
            return Err(MapError::Invalid);
        }
        let _authority = self
            .accounts
            .acquire_current_younghyun_authority(actor)
            .await?;
        self.repository.delete(id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_reads_are_refused_beyond_the_bound_and_admitted_again_after_release()
    -> Result<(), MapError> {
        let reads = Semaphore::new(PUBLIC_READS);
        let mut held = Vec::new();
        for _ in 0..PUBLIC_READS {
            held.push(admit(&reads)?);
        }
        assert!(matches!(admit(&reads), Err(MapError::Busy)));
        held.pop();
        assert!(admit(&reads).is_ok());
        Ok(())
    }
}
