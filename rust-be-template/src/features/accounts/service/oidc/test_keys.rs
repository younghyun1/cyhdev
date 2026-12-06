//! Signing keys and token builders shared by the OIDC tests.
//!
//! The RSA key is a committed test-only fixture, because ring cannot generate RSA keys; it
//! signs nothing outside these tests. The P-256 key is generated for each run.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::{
    rand::SystemRandom,
    signature::{
        ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair, RSA_PKCS1_SHA256, RsaKeyPair,
        RsaPublicKeyComponents,
    },
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::jwks::KeySet;

pub(super) const ISSUER: &str = "https://id.example.test";
pub(super) const CLIENT_ID: &str = "client-id";
pub(super) const NONCE: &str = "nonce-value";
pub(super) const ACCESS_TOKEN: &str = "access-token-value";
/// A fixed clock for claim tests, in NumericDate seconds.
pub(super) const NOW: f64 = 1_800_000_000.0;
const RSA_TEST_ONLY_KEY: &[u8] = include_bytes!("test_fixtures/rsa-2048-test-only-key.pk8.der");

pub(super) struct TestKeys {
    rsa: RsaKeyPair,
    ec: EcdsaKeyPair,
    rng: SystemRandom,
}

impl TestKeys {
    pub(super) fn new() -> anyhow::Result<Self> {
        let rng = SystemRandom::new();
        let rsa = RsaKeyPair::from_pkcs8(RSA_TEST_ONLY_KEY).map_err(ring_error)?;
        let ec_pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
            .map_err(ring_error)?;
        let ec =
            EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, ec_pkcs8.as_ref(), &rng)
                .map_err(ring_error)?;
        Ok(Self { rsa, ec, rng })
    }

    /// RSA modulus and exponent, big-endian without leading zeros.
    pub(super) fn rsa_components(&self) -> (Vec<u8>, Vec<u8>) {
        let components: RsaPublicKeyComponents<Vec<u8>> = self.rsa.public().into();
        (components.n, components.e)
    }

    /// The DER `RSAPublicKey`, the bytes a key-confusion attacker would use as an HMAC key.
    pub(super) fn rsa_public_der(&self) -> &[u8] {
        self.rsa.public().as_ref()
    }

    pub(super) fn rsa_jwk(&self, key_id: &str) -> Value {
        let (modulus, exponent) = self.rsa_components();
        json!({"kty": "RSA", "use": "sig", "alg": "RS256", "kid": key_id,
            "n": b64(&modulus), "e": b64(&exponent)})
    }

    pub(super) fn ec_jwk(&self, key_id: &str) -> Value {
        let point = self.ec.public_key().as_ref();
        json!({"kty": "EC", "crv": "P-256", "use": "sig", "kid": key_id,
            "x": b64(&point[1..33]), "y": b64(&point[33..65])})
    }

    /// Signs with the key type `alg` names; any other algorithm gets filler bytes.
    pub(super) fn sign(&self, header: &Value, claims: &Value) -> anyhow::Result<String> {
        let signing_input = format!(
            "{}.{}",
            b64(header.to_string().as_bytes()),
            b64(claims.to_string().as_bytes())
        );
        let signature = self.signature(header["alg"].as_str(), signing_input.as_bytes())?;
        Ok(format!("{signing_input}.{}", b64(&signature)))
    }

    pub(super) fn signature(
        &self,
        algorithm: Option<&str>,
        message: &[u8],
    ) -> anyhow::Result<Vec<u8>> {
        match algorithm {
            Some("RS256") => {
                let mut signature = vec![0; self.rsa.public().modulus_len()];
                self.rsa
                    .sign(&RSA_PKCS1_SHA256, &self.rng, message, &mut signature)
                    .map_err(ring_error)?;
                Ok(signature)
            }
            Some("ES256") => Ok(self
                .ec
                .sign(&self.rng, message)
                .map_err(ring_error)?
                .as_ref()
                .to_vec()),
            _ => Ok(b"filler-signature".to_vec()),
        }
    }
}

pub(super) fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

pub(super) fn key_set(keys: &[Value]) -> anyhow::Result<KeySet> {
    Ok(KeySet::parse(
        json!({ "keys": keys }).to_string().as_bytes(),
    )?)
}

pub(super) fn header(algorithm: &str, key_id: &str) -> Value {
    json!({"alg": algorithm, "kid": key_id, "typ": "JWT"})
}

/// Claims that pass every check at [`NOW`] for [`ISSUER`], [`CLIENT_ID`], and [`NONCE`].
pub(super) fn valid_claims() -> Value {
    json!({
        "iss": ISSUER,
        "sub": "subject-1",
        "aud": CLIENT_ID,
        "exp": NOW + 300.0,
        "iat": NOW - 10.0,
        "nonce": NONCE,
        "email": "member@example.test",
        "email_verified": true,
        "at_hash": access_token_hash(ACCESS_TOKEN),
    })
}

pub(super) fn access_token_hash(access_token: &str) -> String {
    let digest: [u8; 32] = Sha256::digest(access_token.as_bytes()).into();
    b64(&digest[..16])
}

/// ring's errors do not implement `std::error::Error` without its `std` feature.
pub(super) fn ring_error(error: impl std::fmt::Debug) -> anyhow::Error {
    anyhow::anyhow!("ring rejected the operation: {error:?}")
}
