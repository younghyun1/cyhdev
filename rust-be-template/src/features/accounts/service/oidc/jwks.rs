//! JSON Web Key Set parsing (RFC 7517, RFC 7518 section 6) and signing-key selection.
//!
//! Only keys this client can verify with are kept: RSA keys of 2048 to 8192 bits for RS256
//! and P-256 keys for ES256, marked for signatures or unmarked. Every other entry, including
//! malformed ones, is skipped rather than failing the set, so one unusable key cannot break
//! sign-in with the others. The set is bounded by the response
//! size limit and replaced whole on refresh.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};

use super::error::{OidcClientError, ProviderDocument};

/// RFC 7518 section 3.3 requires at least 2048 bits; ring verifies at most 8192.
const MIN_RSA_MODULUS_BITS: usize = 2048;
const MAX_RSA_MODULUS_BITS: usize = 8192;
/// ring accepts odd public exponents from 3 up to 2^33 - 1.
const MAX_RSA_EXPONENT: u64 = (1 << 33) - 1;
const P256_COORDINATE_BYTES: usize = 32;

/// Signature algorithms this client verifies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SigningAlgorithm {
    Rs256,
    Es256,
}

/// Public key material in the form ring verifies with.
pub(super) enum KeyMaterial {
    /// Big-endian modulus and exponent without leading zero bytes.
    Rsa { modulus: Vec<u8>, exponent: Vec<u8> },
    /// Uncompressed SEC 1 point: 0x04, then x and y.
    P256 { point: Vec<u8> },
}

pub(super) struct VerificationKey {
    key_id: Option<String>,
    material: KeyMaterial,
}

impl VerificationKey {
    pub(super) fn material(&self) -> &KeyMaterial {
        &self.material
    }

    fn fits(&self, algorithm: SigningAlgorithm) -> bool {
        match (&self.material, algorithm) {
            (KeyMaterial::Rsa { .. }, SigningAlgorithm::Rs256)
            | (KeyMaterial::P256 { .. }, SigningAlgorithm::Es256) => true,
            (KeyMaterial::Rsa { .. }, SigningAlgorithm::Es256)
            | (KeyMaterial::P256 { .. }, SigningAlgorithm::Rs256) => false,
        }
    }
}

#[derive(Default)]
pub(super) struct KeySet {
    keys: Vec<VerificationKey>,
}

#[derive(serde_derive::Deserialize)]
struct KeySetDocument {
    keys: Vec<serde_json::Value>,
}

#[derive(serde_derive::Deserialize)]
struct RawKey {
    kty: String,
    #[serde(rename = "use")]
    key_use: Option<String>,
    key_ops: Option<Vec<String>>,
    alg: Option<String>,
    kid: Option<String>,
    n: Option<String>,
    e: Option<String>,
    crv: Option<String>,
    x: Option<String>,
    y: Option<String>,
}

impl KeySet {
    pub(super) fn parse(body: &[u8]) -> Result<Self, OidcClientError> {
        let document: KeySetDocument = match serde_json::from_slice(body) {
            Ok(document) => document,
            Err(error) => {
                return Err(OidcClientError::MalformedDocument(
                    ProviderDocument::KeySet,
                    error,
                ));
            }
        };
        let keys = document.keys.into_iter().filter_map(usable_key).collect();
        Ok(Self { keys })
    }

    pub(super) fn len(&self) -> usize {
        self.keys.len()
    }

    pub(super) fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Picks the one key that can verify `algorithm` under `key_id`.
    ///
    /// A `kid` the set does not hold is [`OidcClientError::UnknownSigningKey`], which a key
    /// refresh may cure. A token without `kid` is accepted only when exactly one key fits,
    /// as OpenID Connect Core section 10.1 requires a `kid` whenever a set has several.
    pub(super) fn select(
        &self,
        key_id: Option<&str>,
        algorithm: SigningAlgorithm,
    ) -> Result<&VerificationKey, OidcClientError> {
        let named = |key: &&VerificationKey| match key_id {
            Some(key_id) => key.key_id.as_deref() == Some(key_id),
            None => true,
        };
        let mut candidates = self
            .keys
            .iter()
            .filter(named)
            .filter(|key| key.fits(algorithm));
        match (candidates.next(), candidates.next()) {
            (Some(key), None) => Ok(key),
            (Some(_), Some(_)) => Err(OidcClientError::AmbiguousSigningKey),
            (None, _) if key_id.is_some() && self.keys.iter().any(|key| named(&key)) => {
                Err(OidcClientError::IncompatibleSigningKey)
            }
            (None, _) => Err(OidcClientError::UnknownSigningKey),
        }
    }
}

fn usable_key(value: serde_json::Value) -> Option<VerificationKey> {
    let raw: RawKey = match serde_json::from_value(value) {
        Ok(raw) => raw,
        Err(_) => return None,
    };
    if raw
        .key_use
        .as_deref()
        .is_some_and(|key_use| key_use != "sig")
        || raw
            .key_ops
            .as_ref()
            .is_some_and(|operations| !operations.iter().any(|operation| operation == "verify"))
    {
        return None;
    }
    let material = match (raw.kty.as_str(), raw.alg.as_deref()) {
        ("RSA", None | Some("RS256")) => rsa_material(raw.n.as_deref()?, raw.e.as_deref()?)?,
        ("EC", None | Some("ES256")) if raw.crv.as_deref() == Some("P-256") => {
            p256_material(raw.x.as_deref()?, raw.y.as_deref()?)?
        }
        _ => return None,
    };
    Some(VerificationKey {
        key_id: raw.kid,
        material,
    })
}

fn rsa_material(modulus: &str, exponent: &str) -> Option<KeyMaterial> {
    let modulus = unsigned_integer(modulus)?;
    let exponent = unsigned_integer(exponent)?;
    if !(MIN_RSA_MODULUS_BITS..=MAX_RSA_MODULUS_BITS).contains(&bit_length(&modulus)) {
        return None;
    }
    if exponent.len() > 5 {
        return None;
    }
    let value = exponent
        .iter()
        .fold(0_u64, |value, byte| (value << 8) | u64::from(*byte));
    if value < 3 || value % 2 == 0 || value > MAX_RSA_EXPONENT {
        return None;
    }
    Some(KeyMaterial::Rsa { modulus, exponent })
}

/// RFC 7518 section 6.2.1.2: each coordinate is the full 32-byte field element.
fn p256_material(x: &str, y: &str) -> Option<KeyMaterial> {
    let x = decode(x)?;
    let y = decode(y)?;
    if x.len() != P256_COORDINATE_BYTES || y.len() != P256_COORDINATE_BYTES {
        return None;
    }
    let mut point = Vec::with_capacity(1 + 2 * P256_COORDINATE_BYTES);
    point.push(0x04);
    point.extend_from_slice(&x);
    point.extend_from_slice(&y);
    Some(KeyMaterial::P256 { point })
}

/// Base64urlUInt with leading zero bytes removed; ring rejects them, and some providers
/// emit one in front of a modulus whose top bit is set.
fn unsigned_integer(value: &str) -> Option<Vec<u8>> {
    let bytes = decode(value)?;
    let first = bytes.iter().position(|byte| *byte != 0)?;
    Some(bytes.get(first..)?.to_vec())
}

fn decode(value: &str) -> Option<Vec<u8>> {
    URL_SAFE_NO_PAD.decode(value).ok()
}

/// Exact bit length of a big-endian integer whose first byte is non-zero.
fn bit_length(bytes: &[u8]) -> usize {
    match bytes.first() {
        Some(first) => (bytes.len() - 1) * 8 + (8 - first.leading_zeros() as usize),
        None => 0,
    }
}
