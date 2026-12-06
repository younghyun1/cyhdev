//! Bounds shared by every write of a module's title and description.
//!
//! The columns are unbounded text, and the public module list returns both
//! fields for every row, so each write path applies the same rule before the
//! repository is reached: visible content, within a fixed byte bound.

/// Largest stored title, in bytes.
const MAX_TITLE_BYTES: usize = 512;
/// Largest stored description, in bytes.
const MAX_DESCRIPTION_BYTES: usize = 64 * 1024;

/// A text field of a module that a request may write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleTextField {
    Title,
    Description,
}

/// Why a title or description was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ModuleTextError {
    #[error("Missing {} field", .0.name())]
    Blank(ModuleTextField),
    #[error("The {} field exceeds {} bytes", .0.name(), .0.max_bytes())]
    TooLong(ModuleTextField),
}

impl ModuleTextField {
    /// Byte bound of the stored value; multipart parsing reads no more.
    pub const fn max_bytes(self) -> usize {
        match self {
            Self::Title => MAX_TITLE_BYTES,
            Self::Description => MAX_DESCRIPTION_BYTES,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Description => "description",
        }
    }

    /// A value a new module must carry.
    pub fn required(self, value: Option<String>) -> Result<String, ModuleTextError> {
        match value {
            Some(value) => self.validated(value),
            None => Err(ModuleTextError::Blank(self)),
        }
    }

    /// A value an edit may leave out. `None` keeps the stored text; a value
    /// that is present must be valid, so an edit cannot blank a field.
    pub fn replacement(self, value: Option<String>) -> Result<Option<String>, ModuleTextError> {
        match value {
            Some(value) => self.validated(value).map(Some),
            None => Ok(None),
        }
    }

    /// Accepts text with visible content within the bound, as it was sent.
    fn validated(self, value: String) -> Result<String, ModuleTextError> {
        if value.trim().is_empty() {
            return Err(ModuleTextError::Blank(self));
        }
        if value.len() > self.max_bytes() {
            return Err(ModuleTextError::TooLong(self));
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::{ModuleTextError, ModuleTextField};

    #[test]
    fn a_new_module_needs_visible_title_and_description() {
        assert_eq!(
            ModuleTextField::Title.required(Some("Ray tracer".to_owned())),
            Ok("Ray tracer".to_owned())
        );
        assert_eq!(
            ModuleTextField::Title.required(None),
            Err(ModuleTextError::Blank(ModuleTextField::Title))
        );
        assert_eq!(
            ModuleTextField::Description.required(Some(" \n\t".to_owned())),
            Err(ModuleTextError::Blank(ModuleTextField::Description))
        );
    }

    #[test]
    fn an_edit_may_omit_a_field_but_not_blank_it() {
        assert_eq!(ModuleTextField::Title.replacement(None), Ok(None));
        assert_eq!(
            ModuleTextField::Title.replacement(Some(String::new())),
            Err(ModuleTextError::Blank(ModuleTextField::Title))
        );
        assert_eq!(
            ModuleTextField::Description.replacement(Some("Updated".to_owned())),
            Ok(Some("Updated".to_owned()))
        );
    }

    #[test]
    fn each_field_is_bounded_in_bytes_not_characters() {
        let title_limit = ModuleTextField::Title.max_bytes();
        assert!(
            ModuleTextField::Title
                .required(Some("t".repeat(title_limit)))
                .is_ok()
        );
        assert_eq!(
            ModuleTextField::Title.required(Some("t".repeat(title_limit + 1))),
            Err(ModuleTextError::TooLong(ModuleTextField::Title))
        );
        // Each of these characters takes three bytes.
        let wide = "界".repeat(ModuleTextField::Description.max_bytes() / 3 + 1);
        assert_eq!(
            ModuleTextField::Description.replacement(Some(wide)),
            Err(ModuleTextError::TooLong(ModuleTextField::Description))
        );
        assert_eq!(
            ModuleTextError::TooLong(ModuleTextField::Title).to_string(),
            "The title field exceeds 512 bytes"
        );
        assert_eq!(
            ModuleTextError::Blank(ModuleTextField::Description).to_string(),
            "Missing description field"
        );
    }
}
