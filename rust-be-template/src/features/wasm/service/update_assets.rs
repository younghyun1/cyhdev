//! WebAssembly asset replacement with compensation and durable cleanup.

use jiff::Timestamp;
use std::sync::Arc;

use tracing::warn;
use uuid::Uuid;

use crate::util::media::persistence::{MediaWriteError, PersistedMedia, persist_media_objects};

use super::super::{
    domain::{
        metadata::ModuleTextField,
        module::{WasmAssetUpdate, WasmModuleMetadata},
    },
    error::WasmError,
};
use super::{
    asset_inputs::StagedWasmAssets,
    assets::{prepare_bundle, prepare_thumbnail},
    wasm_service::WasmService,
};

impl WasmService {
    pub async fn update_assets(
        &self,
        actor_user_id: Uuid,
        module_id: Uuid,
        assets: StagedWasmAssets,
    ) -> Result<WasmModuleMetadata, WasmError> {
        let title = ModuleTextField::Title.replacement(sent(assets.title))?;
        let description = ModuleTextField::Description.replacement(sent(assets.description))?;
        let normalized = match assets.bundle {
            Some(bundle) => Some(prepare_bundle(bundle).await?),
            None => None,
        };
        let bundle_changed = normalized.is_some();
        // Shared with the cache entry published after the commit.
        let new_bundle = normalized
            .as_ref()
            .map(|bundle| Arc::clone(&bundle.gz_bytes));
        let prepared_thumbnail = match assets.thumbnail {
            Some(thumbnail) => Some(
                prepare_thumbnail(module_id, thumbnail, self.object_store_region.as_ref()).await?,
            ),
            None => None,
        };
        let pending = prepared_thumbnail
            .as_ref()
            .map(|thumbnail| vec![thumbnail.pending.clone()])
            .unwrap_or_default();
        let thumbnail_changed = prepared_thumbnail.is_some();
        let new_thumbnail_url = prepared_thumbnail
            .as_ref()
            .map(|thumbnail| thumbnail.url.clone());
        let repository = self.repository.clone();
        let cache = self.cache.clone();
        let coordination = Arc::clone(&self.coordination);
        let register = async {
            self.accounts
                .register_pending_uploads(module_id, &pending)
                .await
                .map_err(WasmError::CleanupLedger)
        };
        let result = persist_media_objects(
            self.object_store.as_ref(),
            &pending,
            register,
            move |uploads| async move {
                let publication = coordination.write_module(module_id).await;
                if bundle_changed {
                    // Invalidate before the commit await. Cancellation can then leave
                    // only a miss, which reads whichever version PostgreSQL committed.
                    let _ = cache.invalidate(&module_id).await;
                }
                let (updated, cleanup) = repository
                    .update_assets_authorized(
                        actor_user_id,
                        module_id,
                        WasmAssetUpdate {
                            wasm_module_title: title,
                            wasm_module_description: description,
                            wasm_module_thumbnail_link: new_thumbnail_url,
                            wasm_module_bundle_gz: new_bundle,
                            wasm_module_updated_at: Timestamp::now(),
                        },
                        thumbnail_changed,
                        &uploads,
                    )
                    .await?;
                // Durable cleanup is settled after cache publication so object-store
                // latency never extends the module's publication critical section.
                Ok(PersistedMedia::new(
                    (updated, cleanup, publication),
                    Vec::new(),
                ))
            },
        )
        .await;
        drop(prepared_thumbnail);

        let (updated, cleanup, publication) = match result {
            Ok(success) => {
                if success.value.1.unresolved_count > 0 {
                    warn!(
                        wasm_module_id = %module_id,
                        unresolved = success.value.1.unresolved_count,
                        "Superseded WebAssembly thumbnail requires administrative resolution"
                    );
                }
                self.record_unregistered_cleanup_failures(module_id, &success.cleanup_failures)
                    .await;
                success.value
            }
            Err(MediaWriteError::Upload {
                source,
                compensation_failures,
            }) => {
                self.record_unregistered_cleanup_failures(module_id, &compensation_failures)
                    .await;
                return Err(WasmError::ObjectStore(source));
            }
            Err(MediaWriteError::Persistence {
                source,
                compensation_failures,
            }) => {
                self.record_unregistered_cleanup_failures(module_id, &compensation_failures)
                    .await;
                return Err(source);
            }
        };
        if let Some(bundle) = normalized {
            self.cache_bundle(module_id, bundle.gz_bytes, bundle.kind)
                .await;
        }
        drop(publication);
        if !cleanup.resolved.is_empty() || cleanup.unresolved_count > 0 {
            let _ = self.settle_cleanup(module_id, cleanup).await;
        }
        Ok(updated)
    }
}

/// The edit form posts both text fields every time; one left empty was not
/// filled in, so it counts as not sent and the stored text is kept.
fn sent(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}
