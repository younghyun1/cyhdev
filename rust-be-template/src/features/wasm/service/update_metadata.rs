//! WebAssembly metadata update use case.

use jiff::Timestamp;
use tracing::info;
use uuid::Uuid;

use super::super::{
    domain::{
        metadata::ModuleTextField,
        module::{WasmMetadataUpdate, WasmModuleMetadata},
    },
    error::WasmError,
};
use super::wasm_service::WasmService;

impl WasmService {
    pub async fn update_metadata(
        &self,
        actor_user_id: Uuid,
        module_id: Uuid,
        title: Option<String>,
        description: Option<String>,
    ) -> Result<WasmModuleMetadata, WasmError> {
        let title = ModuleTextField::Title.replacement(title)?;
        let description = ModuleTextField::Description.replacement(description)?;
        let updated = self
            .repository
            .update_metadata_authorized(
                actor_user_id,
                module_id,
                WasmMetadataUpdate {
                    wasm_module_title: title,
                    wasm_module_description: description,
                    wasm_module_updated_at: Timestamp::now(),
                },
            )
            .await?;
        info!(
            wasm_module_id = %module_id,
            user_id = %actor_user_id,
            "WebAssembly module metadata updated"
        );
        Ok(updated)
    }
}
