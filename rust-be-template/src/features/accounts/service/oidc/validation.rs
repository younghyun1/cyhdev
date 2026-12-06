//! ID-token validation from compact JWS to bounded identity claims.

use super::{
    claims::{ClaimExpectations, IdTokenClaims},
    error::OidcClientError,
    jwks::KeySet,
    jws::{AllowedAlgorithms, verify_compact},
    token::TokenResponse,
};
use crate::features::accounts::{
    domain::oidc::{
        MAX_OIDC_ISSUER_BYTES, MAX_OIDC_PROVIDER_EMAIL_BYTES, MAX_OIDC_SUBJECT_BYTES,
        OidcIdentityClaims,
    },
    error::AccountError,
    service::authentication::validate_email,
};

/// Why an ID token was not accepted.
pub(super) enum IdentityRejection {
    /// The token names a signing key the cached JWKS lacks; a key refresh may fix it.
    UnknownSigningKey,
    Invalid(AccountError),
}

impl From<AccountError> for IdentityRejection {
    fn from(error: AccountError) -> Self {
        Self::Invalid(error)
    }
}

impl From<OidcClientError> for IdentityRejection {
    fn from(error: OidcClientError) -> Self {
        match error {
            OidcClientError::UnknownSigningKey => Self::UnknownSigningKey,
            error => Self::Invalid(error.into_account_error()),
        }
    }
}

/// What a token must match besides its signature.
pub(super) struct TokenPolicy<'a> {
    pub(super) issuer: &'a str,
    pub(super) client_id: &'a str,
    pub(super) algorithms: AllowedAlgorithms,
}

/// Validates the ID token against one key set and returns the owned identity claims.
///
/// `now` is seconds since the epoch, passed in so tests can fix the clock.
pub(super) fn validated_identity(
    keys: &KeySet,
    policy: &TokenPolicy<'_>,
    token_response: &TokenResponse,
    nonce: &str,
    now: f64,
) -> Result<OidcIdentityClaims, IdentityRejection> {
    let id_token = match token_response.id_token.as_deref() {
        Some(id_token) => id_token,
        None => return Err(OidcClientError::MissingIdToken.into()),
    };
    let verified = verify_compact(id_token, policy.algorithms, keys)?;
    let claims = IdTokenClaims::parse(&verified.payload)?;
    claims.validate(&ClaimExpectations {
        issuer: policy.issuer,
        client_id: policy.client_id,
        nonce,
        now,
    })?;
    claims.verify_access_token_hash(verified.algorithm, &token_response.access_token)?;
    Ok(identity_from_claims(&claims)?)
}

fn identity_from_claims(claims: &IdTokenClaims) -> Result<OidcIdentityClaims, AccountError> {
    let issuer = claims.issuer();
    let subject = claims.subject();
    let provider_email = claims
        .email()
        .map(str::trim)
        .filter(|email| !email.is_empty());
    let provider_email = match (provider_email, claims.email_verified()) {
        // The same bare-mailbox rule local accounts use, so a provider cannot supply a
        // display name or an address literal where an email excerpt is stored.
        (Some(email), Some(true))
            if email.len() <= MAX_OIDC_PROVIDER_EMAIL_BYTES && validate_email(email).is_ok() =>
        {
            email
        }
        _ => return Err(AccountError::OidcProviderEmailRejected),
    };
    if issuer.is_empty()
        || issuer.len() > MAX_OIDC_ISSUER_BYTES
        || subject.is_empty()
        || subject.len() > MAX_OIDC_SUBJECT_BYTES
    {
        return Err(AccountError::OidcTokenValidation(anyhow::anyhow!(
            "identity claim exceeded its storage boundary"
        )));
    }
    Ok(OidcIdentityClaims {
        issuer: issuer.to_owned(),
        subject: subject.to_owned(),
        provider_email: provider_email.to_owned(),
    })
}
