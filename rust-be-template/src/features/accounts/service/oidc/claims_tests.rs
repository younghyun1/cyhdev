//! Claim rejection paths of ID-token validation, run through the full validator.

use serde_json::{Value, json};

use super::{
    error::{OidcClientError, TokenPart},
    jws::AllowedAlgorithms,
    test_keys::{
        ACCESS_TOKEN, CLIENT_ID, ISSUER, NONCE, NOW, TestKeys, header, key_set, valid_claims,
    },
    token::TokenResponse,
    validation::{IdentityRejection, TokenPolicy, validated_identity},
};
use crate::features::accounts::{domain::oidc::OidcIdentityClaims, error::AccountError};

enum Outcome {
    Accepted(OidcIdentityClaims),
    Client(OidcClientError),
    Account(AccountError),
    UnknownKey,
}

fn validate_token(id_token: Option<String>) -> anyhow::Result<Outcome> {
    let keys = TestKeys::new()?;
    let set = key_set(&[keys.rsa_jwk("rsa")])?;
    let policy = TokenPolicy {
        issuer: ISSUER,
        client_id: CLIENT_ID,
        algorithms: AllowedAlgorithms::new(true),
    };
    let response = TokenResponse {
        access_token: ACCESS_TOKEN.to_owned(),
        id_token,
    };
    Ok(
        match validated_identity(&set, &policy, &response, NONCE, NOW) {
            Ok(identity) => Outcome::Accepted(identity),
            Err(IdentityRejection::UnknownSigningKey) => Outcome::UnknownKey,
            Err(IdentityRejection::Invalid(AccountError::OidcTokenValidation(error))) => {
                match error.downcast::<OidcClientError>() {
                    Ok(client) => Outcome::Client(client),
                    Err(other) => Outcome::Account(AccountError::OidcTokenValidation(other)),
                }
            }
            Err(IdentityRejection::Invalid(error)) => Outcome::Account(error),
        },
    )
}

fn validate(claims: &Value) -> anyhow::Result<Outcome> {
    let token = TestKeys::new()?.sign(&header("RS256", "rsa"), claims)?;
    validate_token(Some(token))
}

fn with(changes: &[(&str, Value)]) -> Value {
    let mut claims = valid_claims();
    for (name, value) in changes {
        match value {
            Value::Null => {
                if let Some(object) = claims.as_object_mut() {
                    object.remove(*name);
                }
            }
            value => claims[*name] = value.clone(),
        }
    }
    claims
}

fn rejected(claims: &Value, expected: fn(&OidcClientError) -> bool) -> anyhow::Result<()> {
    match validate(claims)? {
        Outcome::Client(error) if expected(&error) => Ok(()),
        Outcome::Client(error) => Err(anyhow::anyhow!("{claims}: unexpected {error:?}")),
        Outcome::Accepted(_) => Err(anyhow::anyhow!("{claims}: accepted")),
        Outcome::Account(error) => Err(anyhow::anyhow!("{claims}: account error {error:?}")),
        Outcome::UnknownKey => Err(anyhow::anyhow!("{claims}: unknown key")),
    }
}

#[test]
fn valid_claims_yield_the_identity() -> anyhow::Result<()> {
    for claims in [
        valid_claims(),
        with(&[("aud", json!([CLIENT_ID]))]),
        with(&[("aud", json!([CLIENT_ID])), ("azp", json!(CLIENT_ID))]),
        with(&[("at_hash", Value::Null)]),
        with(&[
            ("exp", json!(NOW + 0.5)),
            ("iat", json!(NOW + 59.0)),
            ("nbf", json!(NOW + 59.0)),
        ]),
    ] {
        match validate(&claims)? {
            Outcome::Accepted(identity) => {
                assert_eq!(identity.issuer, ISSUER);
                assert_eq!(identity.subject, "subject-1");
                assert_eq!(identity.provider_email, "member@example.test");
            }
            _ => return Err(anyhow::anyhow!("{claims}: rejected")),
        }
    }
    Ok(())
}

#[test]
fn issuer_must_match_exactly() -> anyhow::Result<()> {
    for issuer in [
        "https://evil.example.test",
        "https://id.example.test/",
        "HTTPS://ID.EXAMPLE.TEST",
    ] {
        rejected(&with(&[("iss", json!(issuer))]), |error| {
            matches!(error, OidcClientError::IssuerMismatch)
        })?;
    }
    Ok(())
}

#[test]
fn audience_and_authorized_party_rules() -> anyhow::Result<()> {
    rejected(&with(&[("aud", json!("other-client"))]), |error| {
        matches!(error, OidcClientError::AudienceMismatch)
    })?;
    rejected(&with(&[("aud", json!(["other-client"]))]), |error| {
        matches!(error, OidcClientError::AudienceMismatch)
    })?;
    rejected(&with(&[("aud", json!([]))]), |error| {
        matches!(error, OidcClientError::AudienceMismatch)
    })?;
    let several = json!([CLIENT_ID, "other-client"]);
    rejected(&with(&[("aud", several.clone())]), |error| {
        matches!(error, OidcClientError::MissingAuthorizedParty)
    })?;
    rejected(
        &with(&[("aud", several.clone()), ("azp", json!(CLIENT_ID))]),
        |error| matches!(error, OidcClientError::UntrustedAudience),
    )?;
    rejected(
        &with(&[("aud", several), ("azp", json!("other-client"))]),
        |error| matches!(error, OidcClientError::AuthorizedPartyMismatch),
    )?;
    rejected(&with(&[("azp", json!("other-client"))]), |error| {
        matches!(error, OidcClientError::AuthorizedPartyMismatch)
    })?;
    Ok(())
}

#[test]
fn time_claims_are_enforced() -> anyhow::Result<()> {
    for expiry in [NOW, NOW - 1.0, 0.0] {
        rejected(&with(&[("exp", json!(expiry))]), |error| {
            matches!(error, OidcClientError::Expired)
        })?;
    }
    rejected(&with(&[("iat", json!(NOW + 61.0))]), |error| {
        matches!(error, OidcClientError::IssuedInFuture)
    })?;
    rejected(&with(&[("nbf", json!(NOW + 61.0))]), |error| {
        matches!(error, OidcClientError::NotYetValid)
    })?;
    Ok(())
}

#[test]
fn nonce_must_match_the_flow() -> anyhow::Result<()> {
    for nonce in [json!("other-nonce"), json!(""), json!(format!("{NONCE} "))] {
        rejected(&with(&[("nonce", nonce)]), |error| {
            matches!(error, OidcClientError::NonceMismatch)
        })?;
    }
    rejected(&with(&[("nonce", Value::Null)]), |error| {
        matches!(error, OidcClientError::NonceMismatch)
    })
}

#[test]
fn access_token_hash_must_match_when_present() -> anyhow::Result<()> {
    rejected(
        &with(&[("at_hash", json!("AAAAAAAAAAAAAAAAAAAAAA"))]),
        |error| matches!(error, OidcClientError::AccessTokenHashMismatch),
    )
}

#[test]
fn required_claims_and_types_are_enforced_without_echoing_values() -> anyhow::Result<()> {
    let malformed = |error: &OidcClientError| {
        matches!(
            error,
            OidcClientError::MalformedTokenJson {
                part: TokenPart::IdTokenClaims,
                ..
            }
        )
    };
    for missing in ["iss", "sub", "aud", "exp", "iat"] {
        rejected(&with(&[(missing, Value::Null)]), malformed)?;
    }
    rejected(&with(&[("exp", json!("tomorrow"))]), malformed)?;
    rejected(&with(&[("aud", json!([7]))]), malformed)?;
    let echoed = with(&[("email_verified", json!("SENTINEL-CLAIM"))]);
    match validate(&echoed)? {
        Outcome::Client(error) => {
            assert!(malformed(&error));
            assert!(!format!("{error} {error:?}").contains("SENTINEL"));
        }
        _ => return Err(anyhow::anyhow!("a string email_verified must be refused")),
    }
    // A duplicate member is ambiguous JSON; the claims parser refuses it.
    let keys = TestKeys::new()?;
    let signing_input = format!(
        "{}.{}",
        super::test_keys::b64(header("RS256", "rsa").to_string().as_bytes()),
        super::test_keys::b64(
            valid_claims()
                .to_string()
                .replacen('{', "{\"sub\":\"intruder\",", 1)
                .as_bytes()
        )
    );
    let signature = keys.signature(Some("RS256"), signing_input.as_bytes())?;
    let duplicate = format!("{signing_input}.{}", super::test_keys::b64(&signature));
    match validate_token(Some(duplicate))? {
        Outcome::Client(error) if malformed(&error) => Ok(()),
        _ => Err(anyhow::anyhow!("a duplicate claim must be refused")),
    }
}

#[test]
fn email_and_identity_bounds_keep_their_account_errors() -> anyhow::Result<()> {
    for claims in [
        with(&[("email_verified", json!(false))]),
        with(&[("email_verified", Value::Null)]),
        with(&[("email", Value::Null)]),
        with(&[("email", json!("Member <member@example.test>"))]),
    ] {
        assert!(matches!(
            validate(&claims)?,
            Outcome::Account(AccountError::OidcProviderEmailRejected)
        ));
    }
    let long_subject = with(&[("sub", json!("s".repeat(256)))]);
    assert!(matches!(
        validate(&long_subject)?,
        Outcome::Account(AccountError::OidcTokenValidation(_))
    ));
    assert!(matches!(
        validate_token(None)?,
        Outcome::Client(OidcClientError::MissingIdToken)
    ));
    let unknown = TestKeys::new()?.sign(&header("RS256", "rotated"), &valid_claims())?;
    assert!(matches!(
        validate_token(Some(unknown))?,
        Outcome::UnknownKey
    ));
    Ok(())
}
