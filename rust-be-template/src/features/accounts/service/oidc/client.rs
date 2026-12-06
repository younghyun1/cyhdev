//! The discovered provider: endpoints, client credentials, signing keys, and HTTP client.

use std::sync::Arc;

use reqwest::Url;

use super::{
    authorization::{AuthorizationRequest, authorization_url},
    claims::unix_seconds_now,
    config::OidcConfig,
    discovery::discover,
    http_client::OidcHttpClient,
    jws::AllowedAlgorithms,
    signing_keys::{KeyRefresh, SigningKeys, fetch_key_set},
    token::{ClientAuthentication, TokenClient, TokenResponse},
    validation::{IdentityRejection, TokenPolicy, validated_identity},
};
use crate::features::accounts::{domain::oidc::OidcIdentityClaims, error::AccountError};

pub(super) struct ProviderClient {
    issuer: Arc<str>,
    authorization_endpoint: Url,
    token_client: TokenClient,
    algorithms: AllowedAlgorithms,
    keys: SigningKeys,
    http_client: OidcHttpClient,
}

impl ProviderClient {
    /// Discovers the provider and loads its keys. Plain HTTP is reachable only when the
    /// configuration allows loopback HTTP, which local mode and tests alone set.
    pub(super) async fn connect(config: OidcConfig) -> anyhow::Result<Self> {
        let discovery_failed = |error| anyhow::Error::new(error).context("OIDC discovery failed");
        let http_client = OidcHttpClient::new(config.allow_loopback_http)?;
        let metadata = discover(&http_client, &config.issuer)
            .await
            .map_err(discovery_failed)?;
        let keys = fetch_key_set(&http_client, &metadata.jwks_uri)
            .await
            .map_err(discovery_failed)?;
        if keys.is_empty() {
            // A set that was fetched but holds no usable key does not stop the site. Startup
            // still counts as the latest refresh, so logins fail until the first refresh, which
            // a login or the hourly job starts once the minimum interval has passed. A set that
            // cannot be fetched at all stops startup above.
            tracing::warn!(
                event = "oidc_signing_keys_empty",
                "OpenID Connect provider published no usable signing key"
            );
        }
        let negotiation = ClientAuthentication::negotiate(
            config.client_secret.is_some(),
            metadata.token_endpoint_auth_methods.as_deref(),
        );
        if negotiation.unlisted {
            tracing::warn!(
                event = "oidc_client_authentication_unlisted",
                "OpenID Connect provider lists neither client_secret_basic nor client_secret_post; using HTTP Basic"
            );
        }
        Ok(Self {
            issuer: Arc::from(metadata.issuer.as_str()),
            authorization_endpoint: metadata.authorization_endpoint,
            token_client: TokenClient {
                endpoint: metadata.token_endpoint,
                client_id: config.client_id,
                client_secret: config.client_secret,
                redirect_uri: config.redirect_url,
                authentication: negotiation.method,
            },
            algorithms: AllowedAlgorithms::new(metadata.es256_advertised),
            keys: SigningKeys::new(metadata.jwks_uri, keys),
            http_client,
        })
    }

    /// The issuer exactly as the discovery document states it.
    pub(super) fn issuer(&self) -> &str {
        &self.issuer
    }

    pub(super) fn authorization_url(&self, state: &str, nonce: &str, code_challenge: &str) -> Url {
        authorization_url(
            &self.authorization_endpoint,
            &AuthorizationRequest {
                client_id: &self.token_client.client_id,
                redirect_uri: &self.token_client.redirect_uri,
                state,
                nonce,
                code_challenge,
            },
        )
    }

    pub(super) async fn exchange(
        &self,
        code: &str,
        code_verifier: &str,
    ) -> Result<TokenResponse, AccountError> {
        match self
            .token_client
            .exchange(&self.http_client, code, code_verifier)
            .await
        {
            Ok(token_response) => Ok(token_response),
            Err(error) => Err(error.into_account_error()),
        }
    }

    /// Validates the ID token, refreshing the key set once if it names an unknown key.
    pub(super) async fn identity(
        &self,
        token_response: &TokenResponse,
        nonce: &str,
    ) -> Result<OidcIdentityClaims, AccountError> {
        match self.validate(token_response, nonce).await {
            Ok(identity) => return Ok(identity),
            Err(IdentityRejection::Invalid(error)) => return Err(error),
            Err(IdentityRejection::UnknownSigningKey) => {}
        }
        let unknown_key = || {
            AccountError::OidcTokenValidation(anyhow::anyhow!(
                "ID token signing key is not in the provider key set"
            ))
        };
        match self.keys.refresh(&self.http_client).await? {
            KeyRefresh::Installed { .. } => {}
            KeyRefresh::RateLimited => return Err(unknown_key()),
        }
        match self.validate(token_response, nonce).await {
            Ok(identity) => Ok(identity),
            Err(IdentityRejection::Invalid(error)) => Err(error),
            Err(IdentityRejection::UnknownSigningKey) => Err(unknown_key()),
        }
    }

    pub(super) async fn refresh_signing_keys(&self) -> Result<KeyRefresh, AccountError> {
        self.keys.refresh(&self.http_client).await
    }

    #[cfg(test)]
    pub(super) async fn allow_immediate_key_refresh(&self) {
        self.keys.allow_immediate_refresh().await;
    }

    async fn validate(
        &self,
        token_response: &TokenResponse,
        nonce: &str,
    ) -> Result<OidcIdentityClaims, IdentityRejection> {
        let keys = self.keys.current().await;
        let policy = TokenPolicy {
            issuer: &self.issuer,
            client_id: &self.token_client.client_id,
            algorithms: self.algorithms,
        };
        validated_identity(&keys, &policy, token_response, nonce, unix_seconds_now())
    }
}
