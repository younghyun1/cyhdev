//! Fixed ISO catalog synchronization and lookup use cases.

use std::{collections::HashMap, sync::Arc};

use tokio::sync::RwLock;
use tracing::{error, info};

use crate::features::reference_data::{
    domain::{
        catalog::{CountryAndSubdivisionsTable, CountryFlagLookup},
        country::{CountryAndSubdivisions, IsoCountrySubdivision},
        language::{IsoLanguage, IsoLanguageTable},
    },
    repository::reference_data_repository::ReferenceDataRepository,
};

pub struct ReferenceDataService {
    repository: Arc<ReferenceDataRepository>,
    countries: RwLock<CountryAndSubdivisionsTable>,
    languages: RwLock<IsoLanguageTable>,
}

impl ReferenceDataService {
    pub fn new(repository: Arc<ReferenceDataRepository>) -> Self {
        Self {
            repository,
            countries: RwLock::new(CountryAndSubdivisionsTable::new_empty()),
            languages: RwLock::new(IsoLanguageTable::new_empty()),
        }
    }

    /// Replaces each catalog that could be read and fails if any could not.
    ///
    /// A table that reads successfully is applied even when another fails, so a
    /// caller that chooses to continue serves the newest data available. Startup
    /// does not continue: an empty country catalog would answer every country
    /// lookup with 404 and drop every flag.
    pub async fn synchronize(&self) -> anyhow::Result<()> {
        let start = tokio::time::Instant::now();
        let (country_result, language_result) =
            tokio::join!(self.repository.countries(), self.repository.languages());
        let mut failures = Vec::new();
        match country_result {
            Ok((countries, subdivisions)) => {
                let rows = countries.len().saturating_add(subdivisions.len());
                *self.countries.write().await =
                    CountryAndSubdivisionsTable::new(countries, subdivisions);
                info!(
                    rows_synchronized = rows,
                    "Synchronized country reference data"
                );
            }
            Err(source) => {
                error!(error = %source, "Failed to synchronize country data");
                failures.push(("country", source.to_string()));
            }
        }
        match language_result {
            Ok(languages) => {
                let rows = languages.len();
                *self.languages.write().await = IsoLanguageTable::from(languages);
                info!(
                    rows_synchronized = rows,
                    "Synchronized language reference data"
                );
            }
            Err(source) => {
                error!(error = %source, "Failed to synchronize language data");
                failures.push(("language", source.to_string()));
            }
        }
        info!(
            elapsed = ?start.elapsed(),
            failed_tables = failures.len(),
            "Reference-data synchronization completed"
        );
        synchronization_outcome(&failures)
    }

    pub async fn countries_json(&self) -> Arc<serde_json::Value> {
        self.countries.read().await.serialized_country_list()
    }

    pub async fn country(&self, code: i32) -> Option<CountryAndSubdivisions> {
        self.countries.read().await.country(code).cloned()
    }

    pub async fn country_by_alpha2(&self, code: &str) -> Option<CountryAndSubdivisions> {
        self.countries.read().await.lookup_by_alpha2(code).cloned()
    }

    pub async fn subdivisions(&self, code: i32) -> Option<Vec<IsoCountrySubdivision>> {
        self.countries
            .read()
            .await
            .country(code)
            .map(|country| country.subdivisions.clone())
    }

    /// The whole language list, serialized once per synchronization.
    pub async fn languages_json(&self) -> Arc<serde_json::Value> {
        self.languages.read().await.serialized_list()
    }

    pub async fn language(&self, code: i32) -> Option<IsoLanguage> {
        self.languages.read().await.lookup_by_code(code)
    }

    pub async fn country_flag(&self, code: i32) -> Option<String> {
        self.countries
            .read()
            .await
            .flag_for_country_code(code)
            .map(str::to_owned)
    }

    pub async fn country_flags(&self, codes: &[i32]) -> HashMap<i32, String> {
        let countries = self.countries.read().await;
        codes
            .iter()
            .copied()
            .filter_map(|code| {
                countries
                    .flag_for_country_code(code)
                    .map(|flag| (code, flag.to_owned()))
            })
            .collect()
    }
}

/// One error naming every table whose read failed, with its cause.
fn synchronization_outcome(failures: &[(&'static str, String)]) -> anyhow::Result<()> {
    if failures.is_empty() {
        return Ok(());
    }
    let detail = failures
        .iter()
        .map(|(table, cause)| format!("{table}: {cause}"))
        .collect::<Vec<_>>()
        .join("; ");
    Err(anyhow::anyhow!(
        "reference data could not be read ({detail})"
    ))
}

#[async_trait::async_trait]
pub trait CountryFlagLookupPort: Send + Sync {
    async fn country_flag(&self, country_code: i32) -> Option<String>;
    async fn country_flags(&self, country_codes: &[i32]) -> HashMap<i32, String>;
}

#[async_trait::async_trait]
impl CountryFlagLookupPort for ReferenceDataService {
    async fn country_flag(&self, country_code: i32) -> Option<String> {
        ReferenceDataService::country_flag(self, country_code).await
    }

    async fn country_flags(&self, country_codes: &[i32]) -> HashMap<i32, String> {
        ReferenceDataService::country_flags(self, country_codes).await
    }
}

#[cfg(test)]
mod tests {
    use super::synchronization_outcome;

    #[test]
    fn every_failed_table_is_named_and_none_means_success() {
        assert!(synchronization_outcome(&[]).is_ok());

        let one = synchronization_outcome(&[("language", "pool timed out".to_owned())]);
        assert_eq!(
            one.err().map(|error| error.to_string()).as_deref(),
            Some("reference data could not be read (language: pool timed out)")
        );

        let both = synchronization_outcome(&[
            ("country", "connection refused".to_owned()),
            ("language", "statement timeout".to_owned()),
        ]);
        assert_eq!(
            both.err().map(|error| error.to_string()).as_deref(),
            Some(
                "reference data could not be read (country: connection refused; language: statement timeout)"
            )
        );
    }
}
