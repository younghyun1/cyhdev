//! Provider failures through the real HTTP client: oversized, redirected, and failed
//! responses, a discovery document for another issuer, and failed key refreshes.

use super::{
    error::OidcClientError,
    mock_provider::{Behavior, Endpoint, Fault, MockProvider, SUBJECT, Signer},
    provider::OidcService,
    provider_tests::{login, started},
};
use crate::features::accounts::error::AccountError;

/// The client failure under a startup or exchange error, if it is one.
fn client_failure(error: &anyhow::Error) -> Option<&OidcClientError> {
    error.downcast_ref::<OidcClientError>()
}

/// Starts a service against a provider with `fault` at `endpoint`, expecting startup to fail.
async fn startup_failure(endpoint: Endpoint, fault: Fault) -> anyhow::Result<anyhow::Error> {
    let provider = MockProvider::start(Behavior {
        fault: Some((endpoint, fault)),
        ..Behavior::default()
    })
    .await?;
    match OidcService::from_config(provider.config()?).await {
        Ok(_) => Err(anyhow::anyhow!("{endpoint:?} {fault:?}: startup succeeded")),
        Err(error) => Ok(error),
    }
}

/// Logs in against a provider whose token endpoint has `fault`, expecting an exchange failure.
async fn exchange_failure(fault: Fault) -> anyhow::Result<anyhow::Error> {
    let (provider, service) = started(Behavior::default()).await?;
    provider
        .update(|behavior| behavior.fault = Some((Endpoint::Token, fault)))
        .await;
    match login(&service, &provider).await? {
        Err(AccountError::OidcTokenExchange(error)) => Ok(error),
        Err(error) => Err(anyhow::anyhow!("{fault:?}: unexpected error {error:?}")),
        Ok(_) => Err(anyhow::anyhow!("{fault:?}: login succeeded")),
    }
}

#[tokio::test]
async fn oversized_responses_are_refused_with_or_without_a_length() -> anyhow::Result<()> {
    for fault in [Fault::OversizedDeclared, Fault::OversizedStreamed] {
        for endpoint in [Endpoint::Discovery, Endpoint::Jwks] {
            let error = startup_failure(endpoint, fault).await?;
            assert!(
                matches!(
                    client_failure(&error),
                    Some(OidcClientError::ResponseTooLarge)
                ),
                "{endpoint:?} {fault:?}: {error:#}"
            );
        }
        let error = exchange_failure(fault).await?;
        assert!(
            matches!(
                client_failure(&error),
                Some(OidcClientError::ResponseTooLarge)
            ),
            "token {fault:?}: {error:#}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn redirects_are_refused_rather_than_followed() -> anyhow::Result<()> {
    let is_redirect = |error: &anyhow::Error| {
        matches!(
            client_failure(error),
            Some(OidcClientError::UnexpectedStatus(302))
        )
    };
    for endpoint in [Endpoint::Discovery, Endpoint::Jwks] {
        let error = startup_failure(endpoint, Fault::Redirect).await?;
        assert!(is_redirect(&error), "{endpoint:?}: {error:#}");
    }
    let error = exchange_failure(Fault::Redirect).await?;
    assert!(is_redirect(&error), "token: {error:#}");
    Ok(())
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
            assert!(matches!(
                client_failure(&error),
                Some(OidcClientError::DiscoveryIssuerMismatch)
            ));
            Ok(())
        }
    }
}

#[tokio::test]
async fn a_failed_or_empty_refresh_keeps_the_installed_keys() -> anyhow::Result<()> {
    let behavior = Behavior {
        published: vec![Signer::Rsa("rsa-1")],
        ..Behavior::default()
    };
    let (provider, service) = started(behavior).await?;
    let rotate = |fault: Option<(Endpoint, Fault)>, published: Vec<Signer>| {
        move |behavior: &mut Behavior| {
            behavior.fault = fault;
            behavior.published = published;
            behavior.signer = Signer::Ec("ec-2");
        }
    };
    let failures = [
        (
            rotate(Some((Endpoint::Jwks, Fault::ServerError)), Vec::new()),
            2,
        ),
        (rotate(None, Vec::new()), 3),
    ];
    for (change, jwks_requests) in failures {
        provider.update(change).await;
        service.allow_immediate_key_refresh().await;
        match login(&service, &provider).await? {
            Err(AccountError::OidcTokenExchange(_)) => {}
            Err(error) => return Err(anyhow::anyhow!("unexpected error: {error:?}")),
            Ok(_) => return Err(anyhow::anyhow!("login succeeded without the rotated key")),
        }
        assert_eq!(provider.jwks_requests(), jwks_requests);
        // The startup key still verifies, and needs no further request.
        provider
            .update(|behavior| {
                behavior.fault = None;
                behavior.signer = Signer::Rsa("rsa-1");
            })
            .await;
        assert_eq!(login(&service, &provider).await??.subject, SUBJECT);
        assert_eq!(provider.jwks_requests(), jwks_requests);
    }
    Ok(())
}
