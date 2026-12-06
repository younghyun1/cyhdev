//! Closed failure kinds of the in-house OpenID Connect client.
//!
//! No variant carries a token, authorization code, client secret, PKCE verifier, or claim
//! value, so every message is safe to log. JSON failures inside token-bearing documents keep
//! only the position, because serde messages quote the offending value.

use std::fmt;

use crate::features::accounts::error::AccountError;

/// Public provider documents whose parse errors may be shown in full.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum ProviderDocument {
    Discovery,
    KeySet,
}

impl fmt::Display for ProviderDocument {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Discovery => "discovery document",
            Self::KeySet => "JWKS document",
        })
    }
}

/// Token-bearing JSON whose parse errors keep only a position.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum TokenPart {
    TokenResponse,
    JoseHeader,
    IdTokenClaims,
}

impl fmt::Display for TokenPart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::TokenResponse => "token response",
            Self::JoseHeader => "ID token header",
            Self::IdTokenClaims => "ID token claims",
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub(super) enum OidcClientError {
    #[error("{field} is not a valid absolute URL")]
    InvalidEndpoint { field: &'static str },
    #[error(
        "{field} must use HTTPS (local mode also permits loopback HTTP) without user information or fragment"
    )]
    InsecureEndpoint { field: &'static str },
    #[error("OIDC request body exceeded its fixed limit")]
    RequestTooLarge,
    #[error("OIDC client credentials could not be encoded as a header")]
    UnencodableCredentials,
    #[error("OIDC request to the provider failed")]
    Transport(#[source] reqwest::Error),
    #[error("OIDC provider answered with HTTP status {0}")]
    UnexpectedStatus(u16),
    #[error("OIDC provider answered with a content type other than JSON")]
    UnexpectedContentType,
    #[error("OIDC response body exceeded its fixed limit")]
    ResponseTooLarge,
    #[error("{0} is not valid JSON of the expected shape: {1}")]
    MalformedDocument(ProviderDocument, serde_json::Error),
    #[error("{part} is not valid JSON of the expected shape (line {line}, column {column})")]
    MalformedTokenJson {
        part: TokenPart,
        line: usize,
        column: usize,
    },
    #[error("discovery document issuer does not equal OIDC_ISSUER_URL")]
    DiscoveryIssuerMismatch,
    #[error(
        "OIDC provider metadata omitted the token endpoint required by Authorization Code flow"
    )]
    MissingTokenEndpoint,
    #[error("token response token_type is not Bearer")]
    UnexpectedTokenType,
    #[error("missing ID token")]
    MissingIdToken,
    #[error("ID token is not a compact JWS of three unpadded base64url segments")]
    MalformedJws,
    #[error("ID token header lists critical extensions this client does not understand")]
    CriticalHeader,
    #[error("ID token header declares a nested content type")]
    NestedContentType,
    #[error("ID token header typ is not JWT")]
    UnexpectedJwtType,
    #[error("ID token signing algorithm is not allowed")]
    DisallowedAlgorithm,
    #[error("ID token signing key is not in the provider key set")]
    UnknownSigningKey,
    #[error("ID token names a signing key of another type or algorithm")]
    IncompatibleSigningKey,
    #[error("ID token does not identify one signing key among several")]
    AmbiguousSigningKey,
    #[error("ID token signature is invalid")]
    BadSignature,
    #[error("ID token issuer does not equal the discovered issuer")]
    IssuerMismatch,
    #[error("ID token audience does not include this client")]
    AudienceMismatch,
    #[error("ID token has several audiences but no authorized party")]
    MissingAuthorizedParty,
    #[error("ID token authorized party is another client")]
    AuthorizedPartyMismatch,
    #[error("ID token lists an audience this client does not trust")]
    UntrustedAudience,
    #[error("ID token has expired")]
    Expired,
    #[error("ID token was issued in the future")]
    IssuedInFuture,
    #[error("ID token is not valid yet")]
    NotYetValid,
    #[error("ID token nonce is missing or does not match the flow")]
    NonceMismatch,
    #[error("access-token hash mismatch")]
    AccessTokenHashMismatch,
}

impl OidcClientError {
    /// Maps the failure into the account error the callback logs and the HTTP layer maps.
    ///
    /// Provider, transport, and token-response failures become `OidcTokenExchange`, whose
    /// cause is never logged and which is retryable; everything about the ID token becomes
    /// `OidcTokenValidation`, whose cause may be logged.
    pub(super) fn into_account_error(self) -> AccountError {
        if self.is_exchange_failure() {
            AccountError::OidcTokenExchange(anyhow::Error::new(self))
        } else {
            AccountError::OidcTokenValidation(anyhow::Error::new(self))
        }
    }

    fn is_exchange_failure(&self) -> bool {
        match self {
            Self::InvalidEndpoint { .. }
            | Self::InsecureEndpoint { .. }
            | Self::RequestTooLarge
            | Self::UnencodableCredentials
            | Self::Transport(_)
            | Self::UnexpectedStatus(_)
            | Self::UnexpectedContentType
            | Self::ResponseTooLarge
            | Self::MalformedDocument(..)
            | Self::DiscoveryIssuerMismatch
            | Self::MissingTokenEndpoint
            | Self::UnexpectedTokenType => true,
            Self::MalformedTokenJson { part, .. } => match part {
                TokenPart::TokenResponse => true,
                TokenPart::JoseHeader | TokenPart::IdTokenClaims => false,
            },
            Self::MissingIdToken
            | Self::MalformedJws
            | Self::CriticalHeader
            | Self::NestedContentType
            | Self::UnexpectedJwtType
            | Self::DisallowedAlgorithm
            | Self::UnknownSigningKey
            | Self::IncompatibleSigningKey
            | Self::AmbiguousSigningKey
            | Self::BadSignature
            | Self::IssuerMismatch
            | Self::AudienceMismatch
            | Self::MissingAuthorizedParty
            | Self::AuthorizedPartyMismatch
            | Self::UntrustedAudience
            | Self::Expired
            | Self::IssuedInFuture
            | Self::NotYetValid
            | Self::NonceMismatch
            | Self::AccessTokenHashMismatch => false,
        }
    }

    /// Redacts a serde failure inside token-bearing JSON down to its position.
    pub(super) fn malformed_token_json(part: TokenPart, error: &serde_json::Error) -> Self {
        Self::MalformedTokenJson {
            part,
            line: error.line(),
            column: error.column(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// True when the failure becomes a non-retryable `OidcTokenValidation`.
    fn is_validation(error: OidcClientError) -> bool {
        let account_error = error.into_account_error();
        !account_error.is_retryable()
            && matches!(account_error, AccountError::OidcTokenValidation(_))
    }

    /// A malformed ID token, whether its segments, header, or claims, is refused as a
    /// validation failure: retrying the exchange cannot cure it, and its redacted cause is
    /// safe to log. Only a malformed token response stays a retryable exchange failure.
    #[test]
    fn malformed_id_tokens_are_validation_failures() -> anyhow::Result<()> {
        let syntax = match serde_json::from_str::<serde_json::Value>("{") {
            Err(error) => error,
            Ok(_) => return Err(anyhow::anyhow!("an unterminated object must not parse")),
        };
        assert!(is_validation(OidcClientError::MalformedJws));
        for part in [TokenPart::JoseHeader, TokenPart::IdTokenClaims] {
            assert!(is_validation(OidcClientError::malformed_token_json(
                part, &syntax
            )));
        }
        let response = OidcClientError::malformed_token_json(TokenPart::TokenResponse, &syntax);
        assert!(matches!(
            response.into_account_error(),
            AccountError::OidcTokenExchange(_)
        ));
        Ok(())
    }
}
