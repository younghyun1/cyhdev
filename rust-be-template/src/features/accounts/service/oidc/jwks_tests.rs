//! Which JSON Web Keys the client keeps, and how it selects among them.

use serde_json::{Value, json};

use super::{
    error::{OidcClientError, ProviderDocument},
    jwks::{KeySet, SigningAlgorithm},
    jws::{AllowedAlgorithms, verify_compact},
    test_keys::{TestKeys, b64, header, key_set, valid_claims},
};

/// A synthetic modulus of exactly `bits` bits: top bit set, odd, otherwise filler.
fn modulus_of_bits(bits: usize) -> Vec<u8> {
    let mut modulus = vec![0x5a_u8; bits.div_ceil(8)];
    if let Some(first) = modulus.first_mut() {
        *first = 1 << ((bits - 1) % 8);
    }
    if let Some(last) = modulus.last_mut() {
        *last |= 1;
    }
    modulus
}

fn rsa_jwk(modulus: &[u8], exponent: &[u8]) -> Value {
    json!({"kty": "RSA", "kid": "k", "n": b64(modulus), "e": b64(exponent)})
}

#[test]
fn rsa_moduli_outside_2048_to_8192_bits_are_ignored() -> anyhow::Result<()> {
    for (bits, kept) in [
        (1024, 0),
        (2047, 0),
        (2048, 1),
        (4096, 1),
        (8192, 1),
        (8193, 0),
    ] {
        let set = key_set(&[rsa_jwk(&modulus_of_bits(bits), &[1, 0, 1])])?;
        assert_eq!(set.len(), kept, "{bits}-bit modulus");
    }
    Ok(())
}

#[test]
fn a_token_signed_by_a_short_rsa_key_finds_no_key() -> anyhow::Result<()> {
    let keys = TestKeys::new()?;
    let token = keys.sign(&header("RS256", "k"), &valid_claims())?;
    let set = key_set(&[rsa_jwk(&modulus_of_bits(1024), &[1, 0, 1])])?;
    assert!(set.is_empty());
    assert!(matches!(
        verify_compact(&token, AllowedAlgorithms::new(true), &set),
        Err(OidcClientError::UnknownSigningKey)
    ));
    Ok(())
}

#[test]
fn rsa_exponents_must_be_odd_and_within_ring_bounds() -> anyhow::Result<()> {
    let modulus = modulus_of_bits(2048);
    for (exponent, kept) in [
        (vec![3_u8], 1),
        (vec![1, 0, 1], 1),
        (vec![0, 0, 1, 0, 1], 1),
        (vec![1], 0),
        (vec![2], 0),
        (vec![1, 0, 0], 0),
        (vec![2, 0, 0, 0, 1], 0),
        (vec![0], 0),
    ] {
        let set = key_set(&[rsa_jwk(&modulus, &exponent)])?;
        assert_eq!(set.len(), kept, "exponent {exponent:?}");
    }
    Ok(())
}

#[test]
fn a_leading_zero_byte_in_the_modulus_is_tolerated() -> anyhow::Result<()> {
    let keys = TestKeys::new()?;
    let (modulus, exponent) = keys.rsa_components();
    let mut padded = vec![0_u8];
    padded.extend_from_slice(&modulus);
    let set = key_set(&[rsa_jwk(&padded, &exponent)])?;
    let token = keys.sign(&header("RS256", "k"), &valid_claims())?;
    let verified = verify_compact(&token, AllowedAlgorithms::new(false), &set)?;
    assert_eq!(verified.algorithm, SigningAlgorithm::Rs256);
    Ok(())
}

#[test]
fn keys_not_meant_for_signatures_or_these_algorithms_are_skipped() -> anyhow::Result<()> {
    let keys = TestKeys::new()?;
    let rsa = keys.rsa_jwk("k");
    let ec = keys.ec_jwk("k");
    let with = |base: &Value, member: &str, value: Value| {
        let mut key = base.clone();
        key[member] = value;
        key
    };
    let skipped = [
        with(&rsa, "use", json!("enc")),
        with(&rsa, "key_ops", json!(["encrypt"])),
        with(&rsa, "alg", json!("PS256")),
        with(&rsa, "alg", json!("RS384")),
        with(&rsa, "n", json!("not base64!")),
        with(
            &rsa,
            "n",
            json!(format!("{}=", b64(&modulus_of_bits(2048)))),
        ),
        with(&ec, "crv", json!("P-384")),
        with(&ec, "alg", json!("ES384")),
        with(&ec, "x", json!(b64(&[7_u8; 31]))),
        with(&ec, "y", json!(b64(&[7_u8; 33]))),
        json!({"kty": "oct", "k": b64(b"shared")}),
        json!({"kty": "OKP", "crv": "Ed25519", "x": b64(&[1_u8; 32])}),
        json!({"kty": "RSA", "e": "AQAB"}),
        json!(42),
    ];
    for key in &skipped {
        assert!(key_set(std::slice::from_ref(key))?.is_empty(), "kept {key}");
    }
    let kept = [
        with(&rsa, "key_ops", json!(["verify"])),
        with(&rsa, "use", Value::Null),
        with(&ec, "alg", json!("ES256")),
    ];
    assert_eq!(key_set(&kept)?.len(), kept.len());
    Ok(())
}

#[test]
fn a_document_without_a_key_array_is_malformed() {
    for body in [b"{}".as_slice(), b"{\"keys\": {}}", b"[]", b"not json"] {
        assert!(matches!(
            KeySet::parse(body),
            Err(OidcClientError::MalformedDocument(
                ProviderDocument::KeySet,
                _
            ))
        ));
    }
}
