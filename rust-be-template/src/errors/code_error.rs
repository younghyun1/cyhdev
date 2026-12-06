use axum::Json;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use serde_derive::Serialize;
use std::error::Error;
use std::fmt::{self, Debug};
use tracing::Level;
use utoipa::ToSchema;

mod account_and_authorization;
mod authentication;
mod content_and_media;
mod forum;
mod kcna_archive;
mod minecraft;
mod reference_data;
mod runtime_and_request;
mod wasm;

pub type HandlerResponse<T> = Result<T, CodeErrorResp>;

#[derive(Copy, Clone, Debug)]
pub struct CodeError {
    pub success: bool,
    pub error_code: u8,
    pub http_status_code: StatusCode,
    pub message: &'static str,
    pub log_level: Level,
}

pub fn code_err(cerr: CodeError, e: impl ToString) -> CodeErrorResp {
    CodeErrorResp {
        success: cerr.success,
        error_code: cerr.error_code,
        http_status_code: cerr.http_status_code,
        message: cerr.message.to_string(),
        error_message: e.to_string(),
        log_level: cerr.log_level,
        retry_after_seconds: None,
    }
}

#[derive(Debug, Clone)]
pub struct CodeErrorLogContext {
    pub log_level: Level,
    pub status_code: StatusCode,
    pub error_code: u8,
    pub message: String,
    pub detail: String,
}

#[derive(Serialize, Debug, Clone, ToSchema)]
pub struct CodeErrorResp {
    pub success: bool,
    pub error_code: u8,
    #[serde(skip_serializing)]
    pub http_status_code: StatusCode,
    pub message: String,
    #[serde(skip_serializing)]
    pub error_message: String,
    #[serde(skip_serializing)]
    pub log_level: Level,
    #[serde(skip_serializing)]
    retry_after_seconds: Option<u64>,
}

impl CodeErrorResp {
    pub fn with_retry_after(mut self, retry_after: std::time::Duration) -> Self {
        let rounded = retry_after
            .as_secs()
            .saturating_add(u64::from(retry_after.subsec_nanos() > 0))
            .max(1);
        self.retry_after_seconds = Some(rounded);
        self
    }
}

// Implement std::fmt::Display for CodeErrorResp
impl fmt::Display for CodeErrorResp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.message, self.error_message)
    }
}

// Implement std::error::Error for CodeErrorResp
impl Error for CodeErrorResp {}

// Implement IntoResponse for CodeErrorResp
impl IntoResponse for CodeErrorResp {
    fn into_response(self) -> axum::response::Response {
        let body = Json(&self);
        let mut response = (self.http_status_code, body).into_response();

        if let Some(seconds) = self.retry_after_seconds {
            match axum::http::HeaderValue::from_str(&seconds.to_string()) {
                Ok(value) => {
                    response
                        .headers_mut()
                        .insert(axum::http::header::RETRY_AFTER, value);
                }
                Err(error) => {
                    tracing::warn!(error = %error, "Failed to encode Retry-After header");
                }
            }
        }

        response.extensions_mut().insert(CodeErrorLogContext {
            log_level: self.log_level,
            status_code: self.http_status_code,
            error_code: self.error_code,
            message: self.message.clone(),
            detail: self.error_message.clone(),
        });

        response
    }
}

// Implement From<CodeError> for CodeErrorResp
impl From<CodeError> for CodeErrorResp {
    fn from(cerr: CodeError) -> Self {
        CodeErrorResp {
            success: cerr.success,
            error_code: cerr.error_code,
            http_status_code: cerr.http_status_code,
            message: cerr.message.to_string(),
            error_message: "".to_string(),
            log_level: cerr.log_level,
            retry_after_seconds: None,
        }
    }
}

// Implement IntoResponse for CodeError
impl IntoResponse for CodeError {
    fn into_response(self) -> axum::response::Response {
        let resp: CodeErrorResp = self.into();
        resp.into_response()
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, path::Path};

    /// Every file that declares `CodeError` constants. The browser switches on these
    /// numbers and they are assigned by hand, so a file added under `code_error/` must be
    /// listed here; `every_catalog_file_is_checked` fails until it is.
    const CATALOG_FILES: [(&str, &str); 9] = [
        (
            "account_and_authorization",
            include_str!("code_error/account_and_authorization.rs"),
        ),
        (
            "authentication",
            include_str!("code_error/authentication.rs"),
        ),
        (
            "content_and_media",
            include_str!("code_error/content_and_media.rs"),
        ),
        ("forum", include_str!("code_error/forum.rs")),
        ("kcna_archive", include_str!("code_error/kcna_archive.rs")),
        ("minecraft", include_str!("code_error/minecraft.rs")),
        (
            "reference_data",
            include_str!("code_error/reference_data.rs"),
        ),
        (
            "runtime_and_request",
            include_str!("code_error/runtime_and_request.rs"),
        ),
        ("wasm", include_str!("code_error/wasm.rs")),
    ];

    fn declared_codes(source: &str) -> Vec<u8> {
        source
            .lines()
            .filter_map(|line| line.trim().strip_prefix("error_code: "))
            .filter_map(|value| value.trim_end_matches(',').parse::<u8>().ok())
            .collect()
    }

    #[test]
    fn error_codes_are_unique_across_the_catalog() {
        let mut owners: HashMap<u8, &str> = HashMap::new();
        let mut total = 0_usize;
        for (file, source) in CATALOG_FILES {
            let codes = declared_codes(source);
            assert!(!codes.is_empty(), "{file} declared no error codes");
            // Each constant carries exactly one numeric code, so a line the parser missed
            // would show up as a count mismatch instead of passing unnoticed.
            assert_eq!(
                codes.len(),
                source.matches("pub const ").count(),
                "{file} has an error code this test could not read"
            );
            for code in codes {
                total += 1;
                let previous = owners.insert(code, file);
                assert_eq!(
                    previous, None,
                    "error code {code} is declared in {file} and again elsewhere"
                );
            }
        }
        assert_eq!(owners.len(), total);
    }

    /// The uniqueness check only sees the catalog, so a code written anywhere else could
    /// reuse a catalog number with another meaning. Every literal code must live in the
    /// catalog; a feature that needs a distinct meaning adds a constant there.
    #[test]
    fn no_error_code_is_declared_outside_the_catalog() -> Result<(), String> {
        let source_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let catalog = source_root.join("errors").join("code_error");
        let mut found = Vec::new();
        for entry in walkdir::WalkDir::new(&source_root) {
            let entry = match entry {
                Ok(entry) => entry,
                Err(error) => return Err(format!("cannot walk the sources: {error}")),
            };
            let path = entry.path();
            if path.starts_with(&catalog)
                || path.extension().is_none_or(|extension| extension != "rs")
            {
                continue;
            }
            let source = match std::fs::read_to_string(path) {
                Ok(source) => source,
                Err(error) => return Err(format!("cannot read {}: {error}", path.display())),
            };
            for (number, line) in source.lines().enumerate() {
                if !declared_codes(line).is_empty() {
                    found.push(format!("{}:{}", path.display(), number + 1));
                }
            }
        }
        if found.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "error codes declared outside the catalog: {found:?}"
            ))
        }
    }

    #[test]
    fn every_catalog_file_is_checked() {
        let declared: Vec<&str> = include_str!("code_error.rs")
            .lines()
            .take_while(|line| !line.contains("cfg(test)"))
            .filter_map(|line| line.strip_prefix("mod "))
            .filter_map(|line| line.strip_suffix(';'))
            .collect();
        let checked: Vec<&str> = CATALOG_FILES.iter().map(|(file, _)| *file).collect();
        assert_eq!(declared, checked);
    }
}
