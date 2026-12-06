//! End-to-end flows through the real HTTP client against a local mock provider.

use super::{
    mock_provider::{
        Behavior, CLIENT_SECRET, MockProvider, REDIRECT_URI, SUBJECT, Signer,
        expected_basic_authorization,
    },
    provider::{OidcCallbackOutcome, OidcService},
};
use crate::features::accounts::{
    domain::oidc::{OidcFlowMode, OidcIdentityClaims},
    error::AccountError,
};

/// Starts a login, lets the mock provider authorize it, and finishes the callback.
pub(super) async fn login(
    service: &OidcService,
    provider: &MockProvider,
) -> anyhow::Result<Result<OidcIdentityClaims, AccountError>> {
    let start = service.start_authorization(OidcFlowMode::Login).await?;
    let (state, code) = provider.authorize(&start.authorization_url).await?;
    let outcome = service
        .finish_authorization(&state, &code, Some(start.browser_binding.expose()))
        .await;
    match outcome {
        Ok(OidcCallbackOutcome::Login(identity)) => Ok(Ok(identity)),
        Ok(OidcCallbackOutcome::LinkReady { .. }) => Err(anyhow::anyhow!("login became a link")),
        Err(error) => Ok(Err(error)),
    }
}

pub(super) async fn started(behavior: Behavior) -> anyhow::Result<(MockProvider, OidcService)> {
    let provider = MockProvider::start(behavior).await?;
    let service = OidcService::from_config(provider.config()?).await?;
    Ok((provider, service))
}

/// True for the refusal of a token whose `kid` the installed key set lacks.
fn is_unknown_key(outcome: &Result<OidcIdentityClaims, AccountError>) -> bool {
    matches!(
        outcome,
        Err(AccountError::OidcTokenValidation(error))
            if error.to_string().contains("not in the provider key set")
    )
}

#[tokio::test]
async fn rs256_login_runs_through_discovery_jwks_and_basic_authentication() -> anyhow::Result<()> {
    let (provider, service) = started(Behavior::default()).await?;
    assert_eq!(service.issuer(), Some(provider.issuer()));
    let identity = login(&service, &provider).await??;
    assert_eq!(identity.issuer, provider.issuer());
    assert_eq!(identity.subject, SUBJECT);
    assert_eq!(identity.provider_email, "member@example.test");
    let requests = provider.take_token_requests().await;
    let [request] = requests.as_slice() else {
        return Err(anyhow::anyhow!("expected one token request"));
    };
    assert_eq!(
        request.authorization.as_deref(),
        Some(expected_basic_authorization().as_str())
    );
    assert_eq!(
        request.form.get("grant_type").map(String::as_str),
        Some("authorization_code")
    );
    assert_eq!(
        request.form.get("redirect_uri").map(String::as_str),
        Some(REDIRECT_URI)
    );
    assert!(
        request
            .form
            .get("code_verifier")
            .is_some_and(|verifier| verifier.len() == 43)
    );
    assert!(!request.form.contains_key("client_secret"));
    Ok(())
}

#[tokio::test]
async fn es256_login_is_accepted_when_advertised() -> anyhow::Result<()> {
    let behavior = Behavior {
        signer: Signer::Ec("ec-1"),
        ..Behavior::default()
    };
    let (provider, service) = started(behavior).await?;
    assert_eq!(login(&service, &provider).await??.subject, SUBJECT);
    Ok(())
}

#[tokio::test]
async fn the_form_body_carries_the_secret_when_basic_is_not_advertised() -> anyhow::Result<()> {
    let behavior = Behavior {
        auth_methods: Some(vec!["client_secret_post"]),
        ..Behavior::default()
    };
    let (provider, service) = started(behavior).await?;
    login(&service, &provider).await??;
    let requests = provider.take_token_requests().await;
    let [request] = requests.as_slice() else {
        return Err(anyhow::anyhow!("expected one token request"));
    };
    assert!(request.authorization.is_none());
    assert_eq!(
        request.form.get("client_secret").map(String::as_str),
        Some(CLIENT_SECRET)
    );
    Ok(())
}

#[tokio::test]
async fn a_provider_listing_neither_secret_method_still_gets_basic() -> anyhow::Result<()> {
    for methods in [vec!["private_key_jwt", "client_secret_jwt"], Vec::new()] {
        let behavior = Behavior {
            auth_methods: Some(methods),
            ..Behavior::default()
        };
        let (provider, service) = started(behavior).await?;
        login(&service, &provider).await??;
        let requests = provider.take_token_requests().await;
        let [request] = requests.as_slice() else {
            return Err(anyhow::anyhow!("expected one token request"));
        };
        assert_eq!(
            request.authorization.as_deref(),
            Some(expected_basic_authorization().as_str())
        );
        assert!(!request.form.contains_key("client_secret"));
    }
    Ok(())
}

#[tokio::test]
async fn a_replayed_callback_without_the_binding_never_reaches_the_provider() -> anyhow::Result<()>
{
    let (provider, service) = started(Behavior::default()).await?;
    let start = service.start_authorization(OidcFlowMode::Login).await?;
    let (state, code) = provider.authorize(&start.authorization_url).await?;
    let replay = service
        .finish_authorization(&state, &code, Some("another-browser"))
        .await;
    assert!(matches!(replay, Err(AccountError::OidcFlowRejected)));
    assert!(provider.take_token_requests().await.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_rotated_key_is_fetched_once_the_refresh_interval_allows() -> anyhow::Result<()> {
    let behavior = Behavior {
        published: vec![Signer::Rsa("rsa-1")],
        ..Behavior::default()
    };
    let (provider, service) = started(behavior).await?;
    assert_eq!(provider.jwks_requests(), 1);
    // The new key is an EC key the startup set lacked, so only fetched material can verify it.
    provider
        .update(|behavior| {
            behavior.published = vec![Signer::Rsa("rsa-1"), Signer::Ec("ec-2")];
            behavior.signer = Signer::Ec("ec-2");
        })
        .await;
    // Startup counts as the latest fetch, so the unknown key is refused without a request.
    assert!(is_unknown_key(&login(&service, &provider).await?));
    assert_eq!(provider.jwks_requests(), 1);
    service.allow_immediate_key_refresh().await;
    assert_eq!(login(&service, &provider).await??.subject, SUBJECT);
    assert_eq!(provider.jwks_requests(), 2);
    Ok(())
}

#[tokio::test]
async fn a_startup_set_without_usable_keys_waits_for_the_refresh_interval() -> anyhow::Result<()> {
    let behavior = Behavior {
        published: Vec::new(),
        ..Behavior::default()
    };
    let (provider, service) = started(behavior).await?;
    provider
        .update(|behavior| behavior.published = vec![Signer::Rsa("rsa-1")])
        .await;
    assert!(is_unknown_key(&login(&service, &provider).await?));
    assert_eq!(provider.jwks_requests(), 1);
    service.allow_immediate_key_refresh().await;
    assert_eq!(login(&service, &provider).await??.subject, SUBJECT);
    assert_eq!(provider.jwks_requests(), 2);
    Ok(())
}
