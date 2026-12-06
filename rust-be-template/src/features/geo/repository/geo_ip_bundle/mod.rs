pub mod address;
pub mod builder;
pub mod coordinates;
pub mod error;
pub mod format;
mod payload;
pub mod reader;
pub mod source_csv;
pub mod table;
pub mod writer;

#[cfg(test)]
mod coordinates_tests;
#[cfg(test)]
mod format_tests;
#[cfg(test)]
mod payload_tests;
#[cfg(test)]
mod source_csv_tests;
#[cfg(test)]
mod table_tests;
#[cfg(test)]
pub(crate) mod test_support;
