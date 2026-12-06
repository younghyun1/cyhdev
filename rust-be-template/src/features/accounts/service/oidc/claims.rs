//! ID token claim validation (OpenID Connect Core 1.0 sections 2 and 3.1.3.7).
//!
//! Claims are parsed only after the signature verified. Claims this client does not use
//! are ignored, and a claim it uses with the wrong JSON type rejects the token.

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

use super::{
    error::{OidcClientError, TokenPart},
    jwks::SigningAlgorithm,
};

/// Provider clock skew tolerated for `iat` and `nbf`. `exp` gets none: a token is refused
/// from its expiry second on.
pub(super) const CLOCK_SKEW_SECONDS: f64 = 60.0;

/// `aud` is one string or an array of strings (RFC 7519 section 4.1.3).
#[derive(serde_derive::Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

impl Audience {
    fn values(&self) -> &[String] {
        match self {
            Self::One(audience) => std::slice::from_ref(audience),
            Self::Many(audiences) => audiences,
        }
    }
}

/// Times are NumericDate values: seconds since the epoch, possibly fractional.
#[derive(serde_derive::Deserialize)]
pub(super) struct IdTokenClaims {
    iss: String,
    sub: String,
    aud: Audience,
    exp: f64,
    iat: f64,
    nbf: Option<f64>,
    nonce: Option<String>,
    azp: Option<String>,
    at_hash: Option<String>,
    email: Option<String>,
    email_verified: Option<bool>,
}

/// What the flow and the provider metadata expect of a token.
pub(super) struct ClaimExpectations<'a> {
    pub(super) issuer: &'a str,
    pub(super) client_id: &'a str,
    pub(super) nonce: &'a str,
    /// Seconds since the epoch.
    pub(super) now: f64,
}

impl IdTokenClaims {
    pub(super) fn parse(payload: &[u8]) -> Result<Self, OidcClientError> {
        match serde_json::from_slice(payload) {
            Ok(claims) => Ok(claims),
            Err(error) => Err(OidcClientError::malformed_token_json(
                TokenPart::IdTokenClaims,
                &error,
            )),
        }
    }

    pub(super) fn validate(&self, expected: &ClaimExpectations<'_>) -> Result<(), OidcClientError> {
        // Step 2: exact string comparison, no URL normalization.
        if self.iss != expected.issuer {
            return Err(OidcClientError::IssuerMismatch);
        }
        self.validate_audience(expected.client_id)?;
        // Step 9: the current time must be before exp.
        if expected.now >= self.exp {
            return Err(OidcClientError::Expired);
        }
        // Step 10; the flow's ten-minute state lifetime already bounds how old iat can be.
        if self.iat > expected.now + CLOCK_SKEW_SECONDS {
            return Err(OidcClientError::IssuedInFuture);
        }
        // RFC 7519 section 4.1.5.
        if self
            .nbf
            .is_some_and(|not_before| not_before > expected.now + CLOCK_SKEW_SECONDS)
        {
            return Err(OidcClientError::NotYetValid);
        }
        // Step 11. Digests of equal length are compared so the comparison does not reveal
        // how much of the stored nonce a forged claim matched.
        match &self.nonce {
            Some(nonce)
                if Sha256::digest(nonce.as_bytes())
                    == Sha256::digest(expected.nonce.as_bytes()) =>
            {
                Ok(())
            }
            Some(_) | None => Err(OidcClientError::NonceMismatch),
        }
    }

    /// Steps 3 to 5. This client trusts no audience but itself, so another audience is
    /// refused even with a matching `azp` (Core section 3.1.3.7 step 3). `azp` must
    /// name this client when present and must be present when `aud` has several values.
    fn validate_audience(&self, client_id: &str) -> Result<(), OidcClientError> {
        let audiences = self.aud.values();
        if !audiences.iter().any(|audience| audience == client_id) {
            return Err(OidcClientError::AudienceMismatch);
        }
        match &self.azp {
            Some(party) if party != client_id => {
                return Err(OidcClientError::AuthorizedPartyMismatch);
            }
            Some(_) => {}
            None if audiences.len() > 1 => return Err(OidcClientError::MissingAuthorizedParty),
            None => {}
        }
        if audiences.iter().any(|audience| audience != client_id) {
            return Err(OidcClientError::UntrustedAudience);
        }
        Ok(())
    }

    /// Core section 3.1.3.8: when `at_hash` is present it must be the left half of the
    /// access token's hash under the ID token's algorithm, base64url-encoded.
    pub(super) fn verify_access_token_hash(
        &self,
        algorithm: SigningAlgorithm,
        access_token: &str,
    ) -> Result<(), OidcClientError> {
        let expected = match &self.at_hash {
            Some(expected) => expected,
            None => return Ok(()),
        };
        let digest: [u8; 32] = match algorithm {
            SigningAlgorithm::Rs256 | SigningAlgorithm::Es256 => {
                Sha256::digest(access_token.as_bytes()).into()
            }
        };
        let left_half = match digest.get(..digest.len() / 2) {
            Some(left_half) => left_half,
            None => return Err(OidcClientError::AccessTokenHashMismatch),
        };
        if URL_SAFE_NO_PAD.encode(left_half) == *expected {
            Ok(())
        } else {
            Err(OidcClientError::AccessTokenHashMismatch)
        }
    }

    pub(super) fn issuer(&self) -> &str {
        &self.iss
    }

    pub(super) fn subject(&self) -> &str {
        &self.sub
    }

    pub(super) fn email(&self) -> Option<&str> {
        self.email.as_deref()
    }

    pub(super) fn email_verified(&self) -> Option<bool> {
        self.email_verified
    }
}

/// The current time as NumericDate seconds.
pub(super) fn unix_seconds_now() -> f64 {
    jiff::Timestamp::now().as_millisecond() as f64 / 1_000.0
}
