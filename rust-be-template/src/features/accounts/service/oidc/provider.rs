//! Provider-neutral OpenID Connect Authorization Code flow with PKCE.

use std::sync::Arc;

use zeroize::Zeroizing;

use crate::{
    features::accounts::{
        domain::oidc::{OidcFlowMode, OidcIdentityClaims},
        error::AccountError,
    },
    init::state::{DeploymentEnvironment, PublicAppOrigin},
};

use super::{
    authorization::pkce_challenge,
    client::ProviderClient,
    config::OidcConfig,
    flow_store::{
        BrowserBinding, CompletedLink, OidcFlowStores, OneTimeToken, PendingAuthorization,
        random_token,
    },
};

const MAX_AUTHORIZATION_CODE_BYTES: usize = 8 * 1024;

pub struct OidcService {
    enabled: Option<EnabledOidcService>,
}

struct EnabledOidcService {
    provider_name: Arc<str>,
    client: ProviderClient,
    flows: OidcFlowStores,
}

pub(crate) enum OidcCallbackOutcome {
    Login(OidcIdentityClaims),
    LinkReady { completion_token: OneTimeToken },
}

/// A started flow: the provider URL and the secret for the browser-binding cookie.
pub(crate) struct OidcAuthorizationStart {
    pub(crate) authorization_url: String,
    pub(crate) browser_binding: OneTimeToken,
}

impl OidcService {
    pub(crate) async fn from_environment(
        deployment: DeploymentEnvironment,
        public_origin: &PublicAppOrigin,
    ) -> anyhow::Result<Self> {
        match OidcConfig::from_environment(deployment, public_origin)? {
            Some(config) => Self::from_config(config).await,
            None => Ok(Self { enabled: None }),
        }
    }

    pub(super) async fn from_config(config: OidcConfig) -> anyhow::Result<Self> {
        let provider_name = Arc::clone(&config.provider_name);
        let client = ProviderClient::connect(config).await?;
        Ok(Self {
            enabled: Some(EnabledOidcService {
                provider_name,
                client,
                flows: OidcFlowStores::default(),
            }),
        })
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.enabled.is_some()
    }

    pub(crate) fn provider_name(&self) -> Option<&str> {
        self.enabled
            .as_ref()
            .map(|enabled| enabled.provider_name.as_ref())
    }

    pub(crate) fn issuer(&self) -> Option<&str> {
        self.enabled.as_ref().map(|enabled| enabled.client.issuer())
    }

    /// Starts a flow bound to the browser that will present the returned binding cookie.
    pub(crate) async fn start_authorization(
        &self,
        mode: OidcFlowMode,
    ) -> Result<OidcAuthorizationStart, AccountError> {
        let enabled = self.enabled.as_ref().ok_or(AccountError::OidcDisabled)?;
        let pkce_secret = random_secret()?;
        let nonce = random_secret()?;
        let browser_binding = random_token().map_err(AccountError::OidcFlowEntropy)?;
        let code_challenge = pkce_challenge(&pkce_secret);
        let state = enabled
            .flows
            .insert_pending(PendingAuthorization {
                mode,
                pkce_verifier: pkce_secret,
                nonce: nonce.clone(),
                browser_binding: BrowserBinding::of_cookie(browser_binding.expose()),
            })
            .await?;
        let authorization_url =
            enabled
                .client
                .authorization_url(state.expose(), &nonce, &code_challenge);
        Ok(OidcAuthorizationStart {
            authorization_url: authorization_url.into(),
            browser_binding,
        })
    }

    /// Consumes a denied flow; its mode is revealed only to the browser that started it.
    pub(crate) async fn cancel_authorization(
        &self,
        state: &str,
        browser_binding: Option<&str>,
    ) -> Option<OidcFlowMode> {
        let enabled = self.enabled.as_ref()?;
        let pending = enabled.flows.take_pending(state).await?;
        binding_matches(&pending, browser_binding).then_some(pending.mode)
    }

    pub(crate) async fn finish_authorization(
        &self,
        state: &str,
        code: &str,
        browser_binding: Option<&str>,
    ) -> Result<OidcCallbackOutcome, AccountError> {
        let enabled = self.enabled.as_ref().ok_or(AccountError::OidcDisabled)?;
        if code.is_empty() || code.len() > MAX_AUTHORIZATION_CODE_BYTES {
            return Err(AccountError::OidcFlowRejected);
        }
        let pending = enabled
            .flows
            .take_pending(state)
            .await
            .ok_or(AccountError::OidcFlowRejected)?;
        // A callback URL replayed in another browser lacks the cookie, so an attacker cannot
        // sign a victim into the attacker's account by making them open it.
        if !binding_matches(&pending, browser_binding) {
            return Err(AccountError::OidcFlowRejected);
        }
        let token_response = enabled
            .client
            .exchange(code, &pending.pkce_verifier)
            .await?;
        let identity = enabled
            .client
            .identity(&token_response, &pending.nonce)
            .await?;

        match pending.mode {
            OidcFlowMode::Login => Ok(OidcCallbackOutcome::Login(identity)),
            OidcFlowMode::Link { expected_user_id } => {
                let completion_token = enabled
                    .flows
                    .insert_completed_link(CompletedLink {
                        expected_user_id,
                        identity,
                    })
                    .await?;
                Ok(OidcCallbackOutcome::LinkReady { completion_token })
            }
        }
    }

    pub(crate) async fn consume_link_completion(
        &self,
        token: &str,
    ) -> Result<(uuid::Uuid, OidcIdentityClaims), AccountError> {
        let enabled = self.enabled.as_ref().ok_or(AccountError::OidcDisabled)?;
        let completed = enabled
            .flows
            .take_completed_link(token)
            .await
            .ok_or(AccountError::OidcFlowRejected)?;
        Ok((completed.expected_user_id, completed.identity))
    }

    /// Periodic refresh so rotated keys are installed before the first token needs them.
    pub(crate) async fn refresh_signing_keys(&self) {
        let Some(enabled) = self.enabled.as_ref() else {
            return;
        };
        if let Err(error) = enabled.client.refresh_signing_keys().await {
            tracing::warn!(
                event = "oidc_signing_key_refresh_failed",
                error = %error,
                "OpenID Connect signing key refresh failed; keeping current keys"
            );
        }
    }

    #[cfg(test)]
    pub(super) async fn allow_immediate_key_refresh(&self) {
        if let Some(enabled) = self.enabled.as_ref() {
            enabled.client.allow_immediate_key_refresh().await;
        }
    }
}

fn binding_matches(pending: &PendingAuthorization, browser_binding: Option<&str>) -> bool {
    browser_binding.is_some_and(|value| BrowserBinding::of_cookie(value) == pending.browser_binding)
}

fn random_secret() -> Result<Zeroizing<String>, AccountError> {
    let token = random_token().map_err(AccountError::OidcFlowEntropy)?;
    Ok(Zeroizing::new(token.expose().to_owned()))
}
