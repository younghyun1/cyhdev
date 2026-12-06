//! Writes the snapshot the website serves from the PostgreSQL corpus.

mod corpus_stats;
mod index_rows;
mod index_store;
pub mod indexer;
#[cfg(test)]
mod redating_tests;
