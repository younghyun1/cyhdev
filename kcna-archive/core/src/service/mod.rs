//! Read-only archive service: request validation, search orchestration, and response models.

pub mod archive;
#[cfg(test)]
mod archive_tests;
pub mod document;
pub mod export;
#[cfg(test)]
mod export_tests;
pub mod models;
pub mod params;
#[cfg(test)]
mod params_tests;
pub mod trends;
