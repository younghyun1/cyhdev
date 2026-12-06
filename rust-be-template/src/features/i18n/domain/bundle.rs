//! One locale's resolved UI texts.

use std::{collections::HashMap, sync::Arc};

use serde::{Serialize, Serializer};

/// The texts of one locale by registry key, with the fallback locale already applied.
///
/// Keys are the registry's static strings and contents are shared with the cache, so
/// cloning a bundle or placing it in a response copies one pointer and no text.
#[derive(Clone, Debug, Default)]
pub struct UiTextBundle(Arc<HashMap<&'static str, Arc<str>>>);

impl UiTextBundle {
    pub fn get(&self, reference_key: &str) -> Option<&str> {
        self.0.get(reference_key).map(|text| &**text)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether both handles point at one stored map, not merely equal contents.
    pub fn shares_storage_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl From<HashMap<&'static str, Arc<str>>> for UiTextBundle {
    fn from(texts: HashMap<&'static str, Arc<str>>) -> Self {
        Self(Arc::new(texts))
    }
}

/// Serializes as a plain JSON object of key to text, the same shape a
/// `HashMap<String, String>` produces, without requiring serde's `rc` feature.
impl Serialize for UiTextBundle {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(key, text)| (*key, &**text)))
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, sync::Arc};

    use super::UiTextBundle;

    #[test]
    fn serializes_as_a_flat_object_of_strings() -> Result<(), serde_json::Error> {
        let bundle = UiTextBundle::from(HashMap::from([
            ("common.save", Arc::<str>::from("저장")),
            ("common.cancel", Arc::<str>::from("취소")),
        ]));
        assert_eq!(
            serde_json::to_value(&bundle)?,
            serde_json::json!({"common.save": "저장", "common.cancel": "취소"})
        );
        assert_eq!(bundle.get("common.save"), Some("저장"));
        assert_eq!(bundle.get("common.missing"), None);
        assert_eq!(bundle.len(), 2);
        assert!(bundle.shares_storage_with(&bundle.clone()));
        assert!(UiTextBundle::default().is_empty());
        Ok(())
    }
}
