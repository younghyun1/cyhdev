use serde_derive::Serialize;
use utoipa::ToSchema;

use crate::features::i18n::domain::bundle::UiTextBundle;

#[derive(Serialize, ToSchema)]
pub struct UiTextBundleResponse {
    pub locale: &'static str,
    pub fallback_locale: &'static str,
    // Shared with the cache; it serializes as the documented string-to-string object.
    #[schema(value_type = std::collections::HashMap<String, String>)]
    pub texts: UiTextBundle,
}
