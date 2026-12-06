//! Transactional WebAssembly writes and durable cleanup enqueueing.

use diesel::{OptionalExtension, QueryDsl, SelectableHelper};
use diesel_async::{AsyncConnection, AsyncPgConnection, RunQueryDsl};
use uuid::Uuid;

use crate::{
    persistence::{
        active_user::{ActiveUserWriteError, lock_verified_user_role},
        media_cleanup::{enqueue_media_cleanup, settle_pending_uploads},
    },
    schema::wasm_module,
    util::media::{
        cleanup::{
            EnqueuedMediaCleanup, MediaCleanupRequest, REASON_DELETED_WASM_THUMBNAIL,
            REASON_SUPERSEDED_WASM_THUMBNAIL,
        },
        pending_uploads::PendingUploads,
    },
};

use super::super::{
    domain::module::{NewWasmModule, WasmAssetUpdate, WasmMetadataUpdate, WasmModuleMetadata},
    error::WasmError,
};
use super::{
    records::{
        NewWasmModuleRecord, WasmAssetChangeset, WasmMetadataChangeset, WasmModuleMetadataRecord,
    },
    wasm_repository::WasmRepository,
};

impl WasmRepository {
    /// Commits a new module and settles its thumbnail's pending-upload row.
    pub async fn insert_authorized(
        &self,
        actor_user_id: Uuid,
        module: NewWasmModule,
        uploads: &PendingUploads,
    ) -> Result<WasmModuleMetadata, WasmError> {
        let mut connection = self.connection().await?;
        connection
            .transaction::<WasmModuleMetadata, WasmError, _>(async move |connection| {
                lock_active_superuser(connection, actor_user_id).await?;
                let inserted = diesel::insert_into(wasm_module::table)
                    .values(NewWasmModuleRecord::from(&module))
                    .returning(WasmModuleMetadataRecord::as_returning())
                    .get_result::<WasmModuleMetadataRecord>(&mut *connection)
                    .await
                    .map(WasmModuleMetadata::from)
                    .map_err(WasmError::Database)?;
                settle_pending_uploads(connection, uploads).await?;
                Ok(inserted)
            })
            .await
    }

    pub async fn update_metadata_authorized(
        &self,
        actor_user_id: Uuid,
        module_id: Uuid,
        update: WasmMetadataUpdate,
    ) -> Result<WasmModuleMetadata, WasmError> {
        let mut connection = self.connection().await?;
        connection
            .transaction::<WasmModuleMetadata, WasmError, _>(async move |connection| {
                lock_active_superuser(connection, actor_user_id).await?;
                diesel::update(wasm_module::table.find(module_id))
                    .set(WasmMetadataChangeset::from(update))
                    .returning(WasmModuleMetadataRecord::as_returning())
                    .get_result::<WasmModuleMetadataRecord>(&mut *connection)
                    .await
                    .optional()?
                    .map(WasmModuleMetadata::from)
                    .ok_or(WasmError::NotFound)
            })
            .await
    }

    /// Commits new assets, enqueues the superseded thumbnail, and settles the new
    /// thumbnail's pending-upload row.
    pub async fn update_assets_authorized(
        &self,
        actor_user_id: Uuid,
        module_id: Uuid,
        update: WasmAssetUpdate,
        thumbnail_changed: bool,
        uploads: &PendingUploads,
    ) -> Result<(WasmModuleMetadata, EnqueuedMediaCleanup), WasmError> {
        let mut connection = self.connection().await?;
        connection
            .transaction::<(WasmModuleMetadata, EnqueuedMediaCleanup), WasmError, _>(
                async move |connection| {
                    lock_active_superuser(connection, actor_user_id).await?;
                    let old_thumbnail = wasm_module::table
                        .find(module_id)
                        .select(wasm_module::wasm_module_thumbnail_link)
                        .for_update()
                        .first::<String>(&mut *connection)
                        .await
                        .optional()?
                        .ok_or(WasmError::NotFound)?;
                    let cleanup = if thumbnail_changed {
                        enqueue_media_cleanup(
                            connection,
                            vec![MediaCleanupRequest {
                                original_url: old_thumbnail,
                                reason: REASON_SUPERSEDED_WASM_THUMBNAIL,
                                source_id: module_id,
                            }],
                        )
                        .await?
                    } else {
                        EnqueuedMediaCleanup {
                            resolved: Vec::new(),
                            unresolved_count: 0,
                        }
                    };
                    let updated = diesel::update(wasm_module::table.find(module_id))
                        .set(WasmAssetChangeset::from(&update))
                        .returning(WasmModuleMetadataRecord::as_returning())
                        .get_result::<WasmModuleMetadataRecord>(&mut *connection)
                        .await
                        .optional()?
                        .map(WasmModuleMetadata::from)
                        .ok_or(WasmError::NotFound)?;
                    settle_pending_uploads(connection, uploads).await?;
                    Ok((updated, cleanup))
                },
            )
            .await
    }

    pub async fn delete_authorized(
        &self,
        actor_user_id: Uuid,
        module_id: Uuid,
    ) -> Result<EnqueuedMediaCleanup, WasmError> {
        let mut connection = self.connection().await?;
        connection
            .transaction::<EnqueuedMediaCleanup, WasmError, _>(async move |connection| {
                lock_active_superuser(connection, actor_user_id).await?;
                let thumbnail_url = wasm_module::table
                    .find(module_id)
                    .select(wasm_module::wasm_module_thumbnail_link)
                    .for_update()
                    .first::<String>(&mut *connection)
                    .await
                    .optional()?
                    .ok_or(WasmError::NotFound)?;
                let cleanup = enqueue_media_cleanup(
                    connection,
                    vec![MediaCleanupRequest {
                        original_url: thumbnail_url,
                        reason: REASON_DELETED_WASM_THUMBNAIL,
                        source_id: module_id,
                    }],
                )
                .await?;
                let deleted = diesel::delete(wasm_module::table.find(module_id))
                    .execute(&mut *connection)
                    .await?;
                if deleted == 1 {
                    Ok(cleanup)
                } else {
                    Err(WasmError::NotFound)
                }
            })
            .await
    }
}

/// Asserts the actor is an active, verified, non-system superuser before a
/// module mutation; any other account is `Unauthorized`.
///
/// The shared lock takes `FOR SHARE` on the user and role rows. That is
/// enough: soft deletion locks the user row `FOR UPDATE` and role assignment
/// updates the role row, and both conflict with a share lock, so neither can
/// commit mid-mutation.
async fn lock_active_superuser(
    connection: &mut AsyncPgConnection,
    user_id: Uuid,
) -> Result<(), WasmError> {
    match lock_verified_user_role(connection, user_id).await {
        Ok(role) if role.is_superuser() => Ok(()),
        Ok(_) => Err(WasmError::Unauthorized),
        Err(ActiveUserWriteError::Database(error)) => Err(WasmError::Database(error)),
        Err(ActiveUserWriteError::Inactive | ActiveUserWriteError::Denied) => {
            Err(WasmError::Unauthorized)
        }
    }
}
