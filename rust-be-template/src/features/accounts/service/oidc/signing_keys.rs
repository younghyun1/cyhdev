//! Provider signing keys with rate-limited refresh after rotation.
//!
//! Discovery loads the JWKS once at startup. Providers rotate keys, and a token signed by a
//! new key names a `kid` the cached set lacks; without a refresh every OIDC login would fail
//! until restart. Refreshes happen on such an unknown key and from an hourly job, but never
//! more than once per [`MIN_REFRESH_INTERVAL`], so forged `kid` values cannot turn each
//! callback into an outbound request.

use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use reqwest::Url;

use super::{
    error::OidcClientError,
    http_client::{JSON_MEDIA_TYPE, OidcHttpClient},
    jwks::KeySet,
};
use crate::features::accounts::error::AccountError;

pub(super) const MIN_REFRESH_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// RFC 7517 section 8.5 registers this type; JSON is what most providers send.
const JWKS_MEDIA_TYPES: [&str; 2] = [JSON_MEDIA_TYPE, "application/jwk-set+json"];

/// Outcome of a refresh request.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum KeyRefresh {
    Installed {
        keys: usize,
    },
    /// A refresh ran too recently; the current keys stay in use.
    RateLimited,
}

/// Key set that can be replaced without restarting the process.
pub(super) struct SigningKeys {
    jwks_uri: Url,
    keys: tokio::sync::RwLock<Arc<KeySet>>,
    /// Serializes refreshes and records the last attempt, successful or not.
    last_attempt: tokio::sync::Mutex<Option<Instant>>,
}

/// Fetches and parses the provider's key set.
pub(super) async fn fetch_key_set(
    http_client: &OidcHttpClient,
    jwks_uri: &Url,
) -> Result<KeySet, OidcClientError> {
    let body = http_client
        .get_json(jwks_uri, "jwks_uri", &JWKS_MEDIA_TYPES)
        .await?;
    KeySet::parse(&body)
}

impl SigningKeys {
    /// Starts from the set fetched at startup, which counts as the latest attempt even when
    /// it holds no usable key, so the first refresh comes [`MIN_REFRESH_INTERVAL`] later.
    pub(super) fn new(jwks_uri: Url, keys: KeySet) -> Self {
        Self {
            jwks_uri,
            keys: tokio::sync::RwLock::new(Arc::new(keys)),
            last_attempt: tokio::sync::Mutex::new(Some(Instant::now())),
        }
    }

    /// The newest installed key set.
    pub(super) async fn current(&self) -> Arc<KeySet> {
        Arc::clone(&*self.keys.read().await)
    }

    /// Refetches the JWKS unless a refresh ran within [`MIN_REFRESH_INTERVAL`].
    ///
    /// A set without usable keys, or one that cannot be fetched, leaves the current keys
    /// installed.
    pub(super) async fn refresh(
        &self,
        http_client: &OidcHttpClient,
    ) -> Result<KeyRefresh, AccountError> {
        let mut last_attempt = self.last_attempt.lock().await;
        let now = Instant::now();
        if !refresh_is_due(*last_attempt, now) {
            return Ok(KeyRefresh::RateLimited);
        }
        *last_attempt = Some(now);
        let fetched = match fetch_key_set(http_client, &self.jwks_uri).await {
            Ok(fetched) => fetched,
            Err(error) => return Err(error.into_account_error()),
        };
        if fetched.is_empty() {
            return Err(AccountError::OidcTokenExchange(anyhow::anyhow!(
                "provider returned no usable signing key"
            )));
        }
        let keys = fetched.len();
        *self.keys.write().await = Arc::new(fetched);
        drop(last_attempt);
        tracing::info!(
            event = "oidc_signing_keys_refreshed",
            keys,
            "Refreshed OpenID Connect signing keys"
        );
        Ok(KeyRefresh::Installed { keys })
    }

    /// Lets the next refresh run at once, so tests need not wait out the interval.
    #[cfg(test)]
    pub(super) async fn allow_immediate_refresh(&self) {
        *self.last_attempt.lock().await = None;
    }
}

fn refresh_is_due(last_attempt: Option<Instant>, now: Instant) -> bool {
    match last_attempt {
        Some(last_attempt) => now.saturating_duration_since(last_attempt) >= MIN_REFRESH_INTERVAL,
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refreshes_are_spaced_by_the_minimum_interval() {
        let start = Instant::now();
        assert!(refresh_is_due(None, start));
        assert!(!refresh_is_due(
            Some(start),
            start + Duration::from_secs(299)
        ));
        assert!(refresh_is_due(Some(start), start + MIN_REFRESH_INTERVAL));
    }
}
