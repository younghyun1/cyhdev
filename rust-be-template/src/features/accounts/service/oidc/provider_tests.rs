//! End-to-end flows through the real HTTP client against a local mock provider.

use base64::{Engine as _, engine::general_purpose::STANDARD};

use super::{
    mock_provider::{
        Behavior, CLIENT_SECRET, Endpoint, MockProvider, REDIRECT_URI, SUBJECT, Signer,
    },
    provider::{OidcCallbackOutcome, OidcService},
};
use crate::features::accounts::{
    domain::oidc::{OidcFlowMode, OidcIdentityClaims},
    error::AccountError,
};

/// Starts a login, lets the mock provider authorize it, and finishes the callback.
async fn login(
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

async fn started(behavior: Behavior) -> anyhow::Result<(MockProvider, OidcService)> {
    let provider = MockProvider::start(behavior).await?;
    let service = OidcService::from_config(provider.config()?).await?;
    Ok((provider, service))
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
    let basic = format!(
        "Basic {}",
        STANDARD.encode("e2e+client%3A1:s3cret+value%2F%2B%3A")
    );
    assert_eq!(request.authorization.as_deref(), Some(basic.as_str()));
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
    provider
        .update(|behavior| {
            behavior.published = vec![Signer::Rsa("rsa-1"), Signer::Rsa("rsa-2")];
            behavior.signer = Signer::Rsa("rsa-2");
        })
        .await;
    // Startup counts as the latest fetch, so the unknown key is refused without a request.
    let rate_limited = login(&service, &provider).await?;
    assert!(matches!(
        rate_limited,
        Err(AccountError::OidcTokenValidation(_))
    ));
    service.allow_immediate_key_refresh().await;
    assert_eq!(login(&service, &provider).await??.subject, SUBJECT);
    Ok(())
}

#[tokio::test]
async fn oversized_provider_documents_stop_startup() -> anyhow::Result<()> {
    for endpoint in [Endpoint::Discovery, Endpoint::Jwks] {
        let provider = MockProvider::start(Behavior {
            oversized: Some(endpoint),
            ..Behavior::default()
        })
        .await?;
        let error = match OidcService::from_config(provider.config()?).await {
            Ok(_) => return Err(anyhow::anyhow!("{endpoint:?}: oversized document accepted")),
            Err(error) => format!("{error:#}"),
        };
        assert!(
            error.contains("exceeded its fixed limit"),
            "{endpoint:?}: {error}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn an_oversized_token_response_is_an_exchange_failure() -> anyhow::Result<()> {
    let (provider, service) = started(Behavior::default()).await?;
    provider
        .update(|behavior| behavior.oversized = Some(Endpoint::Token))
        .await;
    match login(&service, &provider).await? {
        Err(AccountError::OidcTokenExchange(error)) => {
            assert!(format!("{error:#}").contains("exceeded its fixed limit"));
            Ok(())
        }
        Err(error) => Err(anyhow::anyhow!("unexpected error: {error:?}")),
        Ok(_) => Err(anyhow::anyhow!("oversized token response accepted")),
    }
}

#[tokio::test]
async fn a_discovery_document_for_another_issuer_stops_startup() -> anyhow::Result<()> {
    let provider = MockProvider::start(Behavior::default()).await?;
    let impostor = format!("{}/other", provider.issuer());
    provider
        .update(|behavior| behavior.claimed_issuer = Some(impostor))
        .await;
    match OidcService::from_config(provider.config()?).await {
        Ok(_) => Err(anyhow::anyhow!("issuer mismatch accepted")),
        Err(error) => {
            assert!(format!("{error:#}").contains("does not equal OIDC_ISSUER_URL"));
            Ok(())
        }
    }
}
