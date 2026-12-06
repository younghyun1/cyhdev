//! Rejection paths of compact JWS parsing and signature verification.

use ring::hmac;
use serde_json::{Value, json};

use super::{
    error::OidcClientError,
    jwks::{KeySet, SigningAlgorithm},
    jws::{AllowedAlgorithms, verify_compact},
    test_keys::{TestKeys, b64, header, key_set, valid_claims},
};

fn both() -> AllowedAlgorithms {
    AllowedAlgorithms::new(true)
}

fn setup() -> anyhow::Result<(TestKeys, KeySet)> {
    let keys = TestKeys::new()?;
    let set = key_set(&[keys.rsa_jwk("rsa"), keys.ec_jwk("ec")])?;
    Ok((keys, set))
}

fn error_of(token: &str, allowed: AllowedAlgorithms, set: &KeySet) -> Option<OidcClientError> {
    verify_compact(token, allowed, set).err()
}

/// Re-encodes one segment and keeps the others, so the signature no longer covers it.
fn replace_segment(token: &str, index: usize, replacement: &str) -> String {
    token
        .split('.')
        .enumerate()
        .map(|(position, segment)| {
            if position == index {
                replacement
            } else {
                segment
            }
        })
        .collect::<Vec<_>>()
        .join(".")
}

#[test]
fn rs256_and_es256_tokens_verify() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    let rs256 = keys.sign(&header("RS256", "rsa"), &valid_claims())?;
    let verified = verify_compact(&rs256, both(), &set)?;
    assert_eq!(verified.algorithm, SigningAlgorithm::Rs256);
    assert_eq!(
        serde_json::from_slice::<Value>(&verified.payload)?,
        valid_claims()
    );
    let es256 = keys.sign(&header("ES256", "ec"), &valid_claims())?;
    assert_eq!(
        verify_compact(&es256, both(), &set)?.algorithm,
        SigningAlgorithm::Es256
    );
    Ok(())
}

#[test]
fn es256_is_refused_unless_the_provider_advertises_it() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    let es256 = keys.sign(&header("ES256", "ec"), &valid_claims())?;
    assert!(matches!(
        error_of(&es256, AllowedAlgorithms::new(false), &set),
        Some(OidcClientError::DisallowedAlgorithm)
    ));
    Ok(())
}

#[test]
fn unsecured_tokens_are_refused() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    let unsigned = keys.sign(&json!({"alg": "none"}), &valid_claims())?;
    assert!(matches!(
        error_of(&unsigned, both(), &set),
        Some(OidcClientError::DisallowedAlgorithm)
    ));
    let bare = format!(
        "{}.{}.",
        b64(json!({"alg": "none"}).to_string().as_bytes()),
        b64(valid_claims().to_string().as_bytes())
    );
    assert!(matches!(
        error_of(&bare, both(), &set),
        Some(OidcClientError::MalformedJws)
    ));
    Ok(())
}

#[test]
fn hmac_tokens_are_refused_even_when_keyed_with_the_published_key() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    let (modulus, _) = keys.rsa_components();
    let algorithms = [
        ("HS256", hmac::HMAC_SHA256),
        ("HS384", hmac::HMAC_SHA384),
        ("HS512", hmac::HMAC_SHA512),
    ];
    for (name, algorithm) in algorithms {
        for key_bytes in [
            keys.rsa_public_der(),
            modulus.as_slice(),
            b"client-secret".as_slice(),
        ] {
            let signing_input = format!(
                "{}.{}",
                b64(header(name, "rsa").to_string().as_bytes()),
                b64(valid_claims().to_string().as_bytes())
            );
            let tag = hmac::sign(
                &hmac::Key::new(algorithm, key_bytes),
                signing_input.as_bytes(),
            );
            let token = format!("{signing_input}.{}", b64(tag.as_ref()));
            assert!(matches!(
                error_of(&token, both(), &set),
                Some(OidcClientError::DisallowedAlgorithm)
            ));
        }
    }
    Ok(())
}

#[test]
fn the_algorithm_must_fit_the_named_key_type() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    let rs256_on_ec = keys.sign(&header("RS256", "ec"), &valid_claims())?;
    assert!(matches!(
        error_of(&rs256_on_ec, both(), &set),
        Some(OidcClientError::IncompatibleSigningKey)
    ));
    let es256_on_rsa = keys.sign(&header("ES256", "rsa"), &valid_claims())?;
    assert!(matches!(
        error_of(&es256_on_rsa, both(), &set),
        Some(OidcClientError::IncompatibleSigningKey)
    ));
    let ec_only = key_set(&[keys.ec_jwk("ec")])?;
    let rs256_without_kid = keys.sign(&json!({"alg": "RS256"}), &valid_claims())?;
    assert!(matches!(
        error_of(&rs256_without_kid, both(), &ec_only),
        Some(OidcClientError::UnknownSigningKey)
    ));
    Ok(())
}

#[test]
fn an_unknown_kid_is_reported_for_refresh() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    let token = keys.sign(&header("RS256", "rotated"), &valid_claims())?;
    assert!(matches!(
        error_of(&token, both(), &set),
        Some(OidcClientError::UnknownSigningKey)
    ));
    Ok(())
}

#[test]
fn a_missing_kid_needs_exactly_one_fitting_key() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    let without_kid = keys.sign(&json!({"alg": "RS256"}), &valid_claims())?;
    assert!(verify_compact(&without_kid, both(), &set).is_ok());
    let two_rsa = key_set(&[keys.rsa_jwk("a"), keys.rsa_jwk("b"), keys.ec_jwk("ec")])?;
    assert!(matches!(
        error_of(&without_kid, both(), &two_rsa),
        Some(OidcClientError::AmbiguousSigningKey)
    ));
    let duplicate_kid = key_set(&[keys.rsa_jwk("a"), keys.rsa_jwk("a")])?;
    let named = keys.sign(&header("RS256", "a"), &valid_claims())?;
    assert!(matches!(
        error_of(&named, both(), &duplicate_kid),
        Some(OidcClientError::AmbiguousSigningKey)
    ));
    Ok(())
}

#[test]
fn tampering_with_any_segment_breaks_the_signature() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    for (algorithm, key_id) in [("RS256", "rsa"), ("ES256", "ec")] {
        let token = keys.sign(&header(algorithm, key_id), &valid_claims())?;
        let mut forged_header = header(algorithm, key_id);
        forged_header["typ"] = json!("jwt");
        let tampered_header =
            replace_segment(&token, 0, &b64(forged_header.to_string().as_bytes()));
        let mut forged_claims = valid_claims();
        forged_claims["sub"] = json!("someone-else");
        let tampered_payload =
            replace_segment(&token, 1, &b64(forged_claims.to_string().as_bytes()));
        let mut signature = keys.signature(Some(algorithm), b"other message")?;
        if let Some(byte) = signature.first_mut() {
            *byte ^= 0x01;
        }
        let tampered_signature = replace_segment(&token, 2, &b64(&signature));
        for forged in [tampered_header, tampered_payload, tampered_signature] {
            assert!(matches!(
                error_of(&forged, both(), &set),
                Some(OidcClientError::BadSignature)
            ));
        }
    }
    Ok(())
}

#[test]
fn malformed_compact_serializations_are_refused() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    let token = keys.sign(&header("RS256", "rsa"), &valid_claims())?;
    let segments: Vec<&str> = token.split('.').collect();
    let malformed = [
        format!("{token}="),
        format!("{}=.{}.{}", segments[0], segments[1], segments[2]),
        format!("{token}.{}", segments[2]),
        format!("{}.{}", segments[0], segments[1]),
        format!(".{}.{}", segments[1], segments[2]),
        format!("{}..{}", segments[0], segments[2]),
        token.replace('-', "+").replace('_', "/") + "+",
        format!("{} .{}.{}", segments[0], segments[1], segments[2]),
        String::new(),
    ];
    for candidate in malformed {
        assert!(
            matches!(
                error_of(&candidate, both(), &set),
                Some(OidcClientError::MalformedJws)
            ),
            "accepted or misclassified: {candidate:?}"
        );
    }
    Ok(())
}

#[test]
fn unsupported_header_members_are_refused() -> anyhow::Result<()> {
    let (keys, set) = setup()?;
    let cases = [
        (
            json!({"alg": "RS256", "kid": "rsa", "crit": ["exp"], "exp": 1}),
            "crit",
        ),
        (json!({"alg": "RS256", "kid": "rsa", "crit": null}), "crit"),
        (json!({"alg": "RS256", "kid": "rsa", "cty": "JWT"}), "cty"),
        (
            json!({"alg": "RS256", "kid": "rsa", "typ": "at+jwt"}),
            "typ",
        ),
        (
            json!({"alg": "RS256", "kid": "rsa", "typ": "text/jwt"}),
            "typ",
        ),
        (json!({"alg": "RS256", "kid": 7}), "kid"),
        (json!({"kid": "rsa"}), "alg"),
        (json!({"alg": ["RS256"], "kid": "rsa"}), "alg"),
    ];
    for (jose_header, member) in cases {
        let token = keys.sign(&jose_header, &valid_claims())?;
        let error = error_of(&token, both(), &set);
        let expected = match member {
            "crit" => matches!(error, Some(OidcClientError::CriticalHeader)),
            "cty" => matches!(error, Some(OidcClientError::NestedContentType)),
            "typ" => matches!(error, Some(OidcClientError::UnexpectedJwtType)),
            _ => matches!(error, Some(OidcClientError::MalformedJws)),
        };
        assert!(expected, "{member}: {error:?}");
    }
    for accepted_type in ["JWT", "application/jwt", "JOSE"] {
        let token = keys.sign(
            &json!({"alg": "RS256", "kid": "rsa", "typ": accepted_type}),
            &valid_claims(),
        )?;
        assert!(
            verify_compact(&token, both(), &set).is_ok(),
            "{accepted_type}"
        );
    }
    let not_json = format!("{}.{}.{}", b64(b"{\"alg\":"), b64(b"{}"), b64(b"sig"));
    assert!(matches!(
        error_of(&not_json, both(), &set),
        Some(OidcClientError::MalformedTokenJson { .. })
    ));
    Ok(())
}
