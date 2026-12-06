//! Compact JWS parsing and signature verification for ID tokens (RFC 7515, RFC 7518).
//!
//! The header is checked and the signature verified before any claim is read. The `kid` and
//! `alg` header values only choose among keys the provider published; the algorithm must also
//! fit the chosen key's type, so neither value can steer verification to a weaker scheme.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::signature::{
    ECDSA_P256_SHA256_FIXED, RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents, UnparsedPublicKey,
};
use serde_json::{Map, Value};

use super::{
    error::{OidcClientError, TokenPart},
    jwks::{KeyMaterial, KeySet, SigningAlgorithm},
};

/// ID-token algorithms this client accepts: RS256, which OpenID Connect Core section 15.1
/// requires every provider to support, and ES256 when the provider advertises it. `none`
/// and every HMAC algorithm are refused: an HMAC key would be the client secret or, in the
/// classic confusion attack, a published public key.
#[derive(Clone, Copy, Debug)]
pub(super) struct AllowedAlgorithms {
    es256: bool,
}

impl AllowedAlgorithms {
    pub(super) fn new(es256_advertised: bool) -> Self {
        Self {
            es256: es256_advertised,
        }
    }

    fn admit(self, algorithm: &str) -> Result<SigningAlgorithm, OidcClientError> {
        match algorithm {
            "RS256" => Ok(SigningAlgorithm::Rs256),
            "ES256" if self.es256 => Ok(SigningAlgorithm::Es256),
            _ => Err(OidcClientError::DisallowedAlgorithm),
        }
    }
}

/// A payload whose signature verified under a published key.
pub(super) struct VerifiedJws {
    pub(super) algorithm: SigningAlgorithm,
    pub(super) payload: Vec<u8>,
}

struct JoseHeader {
    algorithm: String,
    key_id: Option<String>,
}

/// Verifies a compact JWS and returns its payload.
pub(super) fn verify_compact(
    token: &str,
    allowed: AllowedAlgorithms,
    keys: &KeySet,
) -> Result<VerifiedJws, OidcClientError> {
    let (header_segment, payload_segment, signature_segment) = split(token)?;
    let header_bytes = decode(header_segment)?;
    let payload = decode(payload_segment)?;
    let signature = decode(signature_segment)?;
    let header = parse_header(&header_bytes)?;
    let algorithm = allowed.admit(&header.algorithm)?;
    let key = keys.select(header.key_id.as_deref(), algorithm)?;
    // The signing input is the ASCII text before the second dot, exactly as received.
    let signing_input = match token.get(..header_segment.len() + 1 + payload_segment.len()) {
        Some(signing_input) => signing_input,
        None => return Err(OidcClientError::MalformedJws),
    };
    verify_signature(
        key.material(),
        algorithm,
        signing_input.as_bytes(),
        &signature,
    )?;
    Ok(VerifiedJws { algorithm, payload })
}

/// Exactly three non-empty segments; an empty signature is the unsecured `none` form.
fn split(token: &str) -> Result<(&str, &str, &str), OidcClientError> {
    let mut segments = token.split('.');
    match (
        segments.next(),
        segments.next(),
        segments.next(),
        segments.next(),
    ) {
        (Some(header), Some(payload), Some(signature), None)
            if !header.is_empty() && !payload.is_empty() && !signature.is_empty() =>
        {
            Ok((header, payload, signature))
        }
        _ => Err(OidcClientError::MalformedJws),
    }
}

/// Unpadded base64url only; padding, other alphabets, and non-canonical trailing bits fail.
fn decode(segment: &str) -> Result<Vec<u8>, OidcClientError> {
    match URL_SAFE_NO_PAD.decode(segment) {
        Ok(bytes) => Ok(bytes),
        Err(_) => Err(OidcClientError::MalformedJws),
    }
}

/// RFC 7515 section 4: a duplicate member resolves to its last value, which the standard
/// permits. Key-carrying members such as `jwk`, `jku`, `x5u`, and `x5c` are ignored:
/// keys come only from the provider's published set.
fn parse_header(bytes: &[u8]) -> Result<JoseHeader, OidcClientError> {
    let header: Map<String, Value> = match serde_json::from_slice(bytes) {
        Ok(header) => header,
        Err(error) => {
            return Err(OidcClientError::malformed_token_json(
                TokenPart::JoseHeader,
                &error,
            ));
        }
    };
    // RFC 7515 section 4.1.11: this client understands no extension, so any is refused.
    if header.contains_key("crit") {
        return Err(OidcClientError::CriticalHeader);
    }
    // A content type marks a nested JWT or a non-JSON payload; neither is an ID token.
    if header.contains_key("cty") {
        return Err(OidcClientError::NestedContentType);
    }
    match header.get("typ") {
        None => {}
        Some(Value::String(media_type)) if is_jwt_media_type(media_type) => {}
        Some(_) => return Err(OidcClientError::UnexpectedJwtType),
    }
    let algorithm = match header.get("alg") {
        Some(Value::String(algorithm)) => algorithm.clone(),
        _ => return Err(OidcClientError::MalformedJws),
    };
    let key_id = match header.get("kid") {
        None => None,
        Some(Value::String(key_id)) => Some(key_id.clone()),
        Some(_) => return Err(OidcClientError::MalformedJws),
    };
    Ok(JoseHeader { algorithm, key_id })
}

/// RFC 7519 section 5.1 recommends `JWT`; RFC 7515 section 4.1.9 defines `JOSE` for the
/// compact form. Both compare case-insensitively, with the optional `application/` prefix.
fn is_jwt_media_type(value: &str) -> bool {
    let lower = value.to_ascii_lowercase();
    let subtype = match lower.strip_prefix("application/") {
        Some(subtype) => subtype,
        None => lower.as_str(),
    };
    matches!(subtype, "jwt" | "jose")
}

/// Verifies with ring's 2048-to-8192-bit RSA parameters, so a shorter key is refused here
/// even if one ever passed the key-set filter.
pub(super) fn verify_signature(
    key: &KeyMaterial,
    algorithm: SigningAlgorithm,
    message: &[u8],
    signature: &[u8],
) -> Result<(), OidcClientError> {
    let verified = match (key, algorithm) {
        (KeyMaterial::Rsa { modulus, exponent }, SigningAlgorithm::Rs256) => {
            RsaPublicKeyComponents {
                n: modulus.as_slice(),
                e: exponent.as_slice(),
            }
            .verify(&RSA_PKCS1_2048_8192_SHA256, message, signature)
        }
        // The JWS form is the fixed-length r || s pair, not DER (RFC 7518 section 3.4).
        (KeyMaterial::P256 { point }, SigningAlgorithm::Es256) => {
            UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point.as_slice())
                .verify(message, signature)
        }
        (KeyMaterial::Rsa { .. }, SigningAlgorithm::Es256)
        | (KeyMaterial::P256 { .. }, SigningAlgorithm::Rs256) => {
            return Err(OidcClientError::IncompatibleSigningKey);
        }
    };
    match verified {
        Ok(()) => Ok(()),
        Err(_) => Err(OidcClientError::BadSignature),
    }
}
