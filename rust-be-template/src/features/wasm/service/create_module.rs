//! WebAssembly module creation with ordered object-store compensation.

use std::sync::Arc;

use jiff::Timestamp;
use tracing::info;
use uuid::Uuid;

use crate::util::media::persistence::{MediaWriteError, PersistedMedia, persist_media_objects};

use super::super::{
    domain::{
        metadata::ModuleTextField,
        module::{NewWasmModule, WasmModuleMetadata},
    },
    error::WasmError,
};
use super::{
    asset_inputs::StagedWasmAssets,
    assets::{prepare_bundle, prepare_thumbnail},
    wasm_service::WasmService,
};

impl WasmService {
    pub async fn create_module(
        &self,
        actor_user_id: Uuid,
        assets: StagedWasmAssets,
    ) -> Result<WasmModuleMetadata, WasmError> {
        let bundle = match assets.bundle {
            Some(bundle) => bundle,
            None => return Err(invalid_upload("Missing bundle file")),
        };
        let thumbnail = match assets.thumbnail {
            Some(thumbnail) => thumbnail,
            None => return Err(invalid_upload("Missing thumbnail image")),
        };
        let title = ModuleTextField::Title.required(assets.title)?;
        let description = ModuleTextField::Description.required(assets.description)?;
        let normalized = prepare_bundle(bundle).await?;
        // The repository borrows these bytes for the insert and the cache
        // keeps them afterwards, so the bundle is never copied or read back.
        let stored_bundle = Arc::clone(&normalized.gz_bytes);
        let module_id = Uuid::now_v7();
        let prepared_thumbnail =
            prepare_thumbnail(module_id, thumbnail, self.object_store_region.as_ref()).await?;
        let pending = [prepared_thumbnail.pending.clone()];
        let thumbnail_url = prepared_thumbnail.url.clone();
        let repository = self.repository.clone();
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
                let now = Timestamp::now();
                let module = repository
                    .insert_authorized(
                        actor_user_id,
                        NewWasmModule {
                            wasm_module_id: module_id,
                            user_id: actor_user_id,
                            wasm_module_link: format!("/api/wasm-modules/{module_id}/wasm"),
                            wasm_module_description: description,
                            wasm_module_created_at: now,
                            wasm_module_updated_at: now,
                            wasm_module_thumbnail_link: thumbnail_url,
                            wasm_module_title: title,
                            wasm_module_bundle_gz: stored_bundle,
                        },
                        &uploads,
                    )
                    .await?;
                Ok(PersistedMedia::new(module, Vec::new()))
            },
        )
        .await;
        drop(prepared_thumbnail);

        let module = match result {
            Ok(success) => {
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
        self.cache_bundle(module_id, normalized.gz_bytes, normalized.kind)
            .await;
        info!(wasm_module_id = %module_id, user_id = %actor_user_id, "WebAssembly module uploaded");
        Ok(module)
    }
}

fn invalid_upload(message: &'static str) -> WasmError {
    WasmError::Bundle(anyhow::anyhow!(message))
}
