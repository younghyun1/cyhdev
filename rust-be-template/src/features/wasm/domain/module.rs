//! WebAssembly module domain records and commands.

use std::sync::Arc;

use jiff::Timestamp;
use uuid::Uuid;

#[derive(Clone)]
pub struct WasmModuleMetadata {
    pub wasm_module_id: Uuid,
    pub user_id: Uuid,
    pub wasm_module_link: String,
    pub wasm_module_description: String,
    pub wasm_module_created_at: Timestamp,
    pub wasm_module_updated_at: Timestamp,
    pub wasm_module_thumbnail_link: String,
    pub wasm_module_title: String,
}

pub struct NewWasmModule {
    pub wasm_module_id: Uuid,
    pub user_id: Uuid,
    pub wasm_module_link: String,
    pub wasm_module_description: String,
    pub wasm_module_created_at: Timestamp,
    pub wasm_module_updated_at: Timestamp,
    pub wasm_module_thumbnail_link: String,
    pub wasm_module_title: String,
    /// Shared with the cache, which keeps the same allocation after commit.
    pub wasm_module_bundle_gz: Arc<[u8]>,
}

pub struct WasmMetadataUpdate {
    pub wasm_module_title: Option<String>,
    pub wasm_module_description: Option<String>,
    pub wasm_module_updated_at: Timestamp,
}

pub struct WasmAssetUpdate {
    pub wasm_module_title: Option<String>,
    pub wasm_module_description: Option<String>,
    pub wasm_module_thumbnail_link: Option<String>,
    /// A replacement bundle, shared with the cache as on creation.
    pub wasm_module_bundle_gz: Option<Arc<[u8]>>,
    pub wasm_module_updated_at: Timestamp,
}
