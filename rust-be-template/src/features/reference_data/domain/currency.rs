//! ISO 4217 currency value.
//!
//! No endpoint serves currencies today; the type stays as the registered schema for
//! the currency code that country rows reference.

use serde_derive::{Deserialize, Serialize};
use utoipa::ToSchema;

#[derive(Clone, Serialize, Deserialize, ToSchema)]
pub struct IsoCurrency {
    pub currency_code: i32,
    pub currency_alpha3: String,
    pub currency_name: String,
}
