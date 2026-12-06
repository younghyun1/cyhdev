//! ISO 639 language values and their fixed lookup index.

use std::{collections::HashMap, sync::Arc};

use serde_derive::{Deserialize, Serialize};
use tracing::error;
use utoipa::ToSchema;

#[derive(Clone, Serialize, Deserialize, ToSchema)]
pub struct IsoLanguage {
    pub language_code: i32,
    pub language_alpha2: String,
    pub language_alpha3: String,
    pub language_eng_name: String,
}

pub struct IsoLanguageTable {
    rows: Vec<IsoLanguage>,
    by_code: HashMap<i32, usize>,
    /// The whole list as JSON, built once so each list request shares it.
    serialized_list: Arc<serde_json::Value>,
}

impl From<Vec<IsoLanguage>> for IsoLanguageTable {
    fn from(rows: Vec<IsoLanguage>) -> Self {
        let by_code = rows
            .iter()
            .enumerate()
            .map(|(index, row)| (row.language_code, index))
            .collect();
        let serialized_list = match serde_json::to_value(&rows) {
            Ok(value) => value,
            Err(error) => {
                error!(error = %error, "Failed to serialize language reference list");
                serde_json::Value::Array(Vec::new())
            }
        };
        Self {
            rows,
            by_code,
            serialized_list: Arc::new(serialized_list),
        }
    }
}

impl IsoLanguageTable {
    pub fn new_empty() -> Self {
        Self::from(Vec::new())
    }

    pub fn serialized_list(&self) -> Arc<serde_json::Value> {
        Arc::clone(&self.serialized_list)
    }

    pub fn lookup_by_code(&self, code: i32) -> Option<IsoLanguage> {
        self.by_code
            .get(&code)
            .and_then(|index| self.rows.get(*index))
            .cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::{IsoLanguage, IsoLanguageTable};

    fn language(code: i32, alpha2: &str, name: &str) -> IsoLanguage {
        IsoLanguage {
            language_code: code,
            language_alpha2: alpha2.to_owned(),
            language_alpha3: format!("{alpha2}x"),
            language_eng_name: name.to_owned(),
        }
    }

    #[test]
    fn serialized_list_matches_the_rows_and_is_shared() -> Result<(), serde_json::Error> {
        let rows = vec![language(41, "en", "English"), language(86, "ko", "Korean")];
        let expected = serde_json::to_value(&rows)?;
        let table = IsoLanguageTable::from(rows);

        let first = table.serialized_list();
        assert_eq!(*first, expected);
        assert!(std::sync::Arc::ptr_eq(&first, &table.serialized_list()));
        assert_eq!(
            table
                .lookup_by_code(86)
                .map(|language| language.language_eng_name),
            Some("Korean".to_owned())
        );
        assert!(table.lookup_by_code(999).is_none());
        assert_eq!(
            *IsoLanguageTable::new_empty().serialized_list(),
            serde_json::json!([])
        );
        Ok(())
    }
}
