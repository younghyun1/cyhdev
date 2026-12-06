//! Diesel records isolated from the WebAssembly domain.

use diesel::{AsChangeset, Insertable, Queryable, Selectable};
use jiff::Timestamp;
use uuid::Uuid;

use crate::schema::wasm_module;

use super::super::domain::module::{
    NewWasmModule, WasmAssetUpdate, WasmMetadataUpdate, WasmModuleMetadata,
};

/// Every column except the bundle. Writes return this record so that a
/// bundle of up to 50 MiB is never sent back by `RETURNING`.
#[derive(Queryable, Selectable)]
#[diesel(table_name = wasm_module)]
#[diesel(check_for_backend(diesel::pg::Pg))]
pub(super) struct WasmModuleMetadataRecord {
    wasm_module_id: Uuid,
    user_id: Uuid,
    wasm_module_link: String,
    wasm_module_description: String,
    #[diesel(deserialize_as = jiff_diesel::Timestamp)]
    wasm_module_created_at: Timestamp,
    #[diesel(deserialize_as = jiff_diesel::Timestamp)]
    wasm_module_updated_at: Timestamp,
    wasm_module_thumbnail_link: String,
    wasm_module_title: String,
}

impl From<WasmModuleMetadataRecord> for WasmModuleMetadata {
    fn from(record: WasmModuleMetadataRecord) -> Self {
        Self {
            wasm_module_id: record.wasm_module_id,
            user_id: record.user_id,
            wasm_module_link: record.wasm_module_link,
            wasm_module_description: record.wasm_module_description,
            wasm_module_created_at: record.wasm_module_created_at,
            wasm_module_updated_at: record.wasm_module_updated_at,
            wasm_module_thumbnail_link: record.wasm_module_thumbnail_link,
            wasm_module_title: record.wasm_module_title,
        }
    }
}

/// Borrows the module being inserted, so the bundle is serialized from the
/// allocation the service keeps for the cache.
#[derive(Insertable)]
#[diesel(table_name = wasm_module)]
pub(super) struct NewWasmModuleRecord<'a> {
    wasm_module_id: Uuid,
    user_id: Uuid,
    wasm_module_link: &'a str,
    wasm_module_description: &'a str,
    #[diesel(serialize_as = jiff_diesel::Timestamp)]
    wasm_module_created_at: Timestamp,
    #[diesel(serialize_as = jiff_diesel::Timestamp)]
    wasm_module_updated_at: Timestamp,
    wasm_module_thumbnail_link: &'a str,
    wasm_module_title: &'a str,
    wasm_module_bundle_gz: &'a [u8],
}

impl<'a> From<&'a NewWasmModule> for NewWasmModuleRecord<'a> {
    fn from(module: &'a NewWasmModule) -> Self {
        Self {
            wasm_module_id: module.wasm_module_id,
            user_id: module.user_id,
            wasm_module_link: &module.wasm_module_link,
            wasm_module_description: &module.wasm_module_description,
            wasm_module_created_at: module.wasm_module_created_at,
            wasm_module_updated_at: module.wasm_module_updated_at,
            wasm_module_thumbnail_link: &module.wasm_module_thumbnail_link,
            wasm_module_title: &module.wasm_module_title,
            wasm_module_bundle_gz: &module.wasm_module_bundle_gz,
        }
    }
}

#[derive(AsChangeset)]
#[diesel(table_name = wasm_module)]
pub(super) struct WasmMetadataChangeset {
    wasm_module_title: Option<String>,
    wasm_module_description: Option<String>,
    wasm_module_updated_at: jiff_diesel::Timestamp,
}

impl From<WasmMetadataUpdate> for WasmMetadataChangeset {
    fn from(update: WasmMetadataUpdate) -> Self {
        Self {
            wasm_module_title: update.wasm_module_title,
            wasm_module_description: update.wasm_module_description,
            wasm_module_updated_at: update.wasm_module_updated_at.into(),
        }
    }
}

/// Borrows the update for the same reason as [`NewWasmModuleRecord`].
#[derive(AsChangeset)]
#[diesel(table_name = wasm_module)]
pub(super) struct WasmAssetChangeset<'a> {
    wasm_module_title: Option<&'a str>,
    wasm_module_description: Option<&'a str>,
    wasm_module_thumbnail_link: Option<&'a str>,
    wasm_module_bundle_gz: Option<&'a [u8]>,
    wasm_module_updated_at: jiff_diesel::Timestamp,
}

impl<'a> From<&'a WasmAssetUpdate> for WasmAssetChangeset<'a> {
    fn from(update: &'a WasmAssetUpdate) -> Self {
        Self {
            wasm_module_title: update.wasm_module_title.as_deref(),
            wasm_module_description: update.wasm_module_description.as_deref(),
            wasm_module_thumbnail_link: update.wasm_module_thumbnail_link.as_deref(),
            wasm_module_bundle_gz: update.wasm_module_bundle_gz.as_deref(),
            wasm_module_updated_at: update.wasm_module_updated_at.into(),
        }
    }
}
