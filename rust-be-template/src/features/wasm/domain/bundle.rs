//! Persistence-independent WebAssembly bundle values.

use std::sync::Arc;

pub const HTML_CONTENT_TYPE: &str = "text/html; charset=utf-8";
pub const WASM_CONTENT_TYPE: &str = "application/wasm";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WasmBundleKind {
    Html,
    WebAssembly,
}

impl WasmBundleKind {
    pub fn content_type(self) -> &'static str {
        match self {
            Self::Html => HTML_CONTENT_TYPE,
            Self::WebAssembly => WASM_CONTENT_TYPE,
        }
    }
}

/// A validated bundle, gzip-compressed once. The bytes are shared so the
/// database write and the cache entry use one allocation.
pub struct NormalizedWasmBundle {
    pub gz_bytes: Arc<[u8]>,
    pub kind: WasmBundleKind,
}

#[derive(Clone)]
pub struct CachedWasmBundle {
    /// The gzip-compressed bundle, exactly as stored.
    pub bytes: Arc<[u8]>,
    pub kind: WasmBundleKind,
    /// Digest of `bytes`, computed once when the bundle enters the cache.
    pub digest: Arc<str>,
}

pub struct ServedWasmBundle {
    pub bytes: Arc<[u8]>,
    pub content_type: &'static str,
    pub content_encoding_gzip: bool,
    /// Opaque strong entity tag of this representation.
    pub etag: String,
}

/// Result of a conditional bundle read.
pub enum ServedWasm {
    /// The client's copy is current; `etag` is the representation it holds.
    NotModified {
        etag: String,
    },
    Body(ServedWasmBundle),
}
