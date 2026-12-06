//! Errors shared by the account repository and service boundaries.

use diesel::result::{DatabaseErrorKind, Error as DieselError};
use diesel_async::pooled_connection::bb8::RunError;
use thiserror::Error;
use uuid::Uuid;

use crate::{
    errors::error_chain::error_chain,
    features::accounts::domain::capability_token::CapabilityRejection,
};

/// Failure modes for account use cases.
#[derive(Debug, Error)]
pub enum AccountError {
    #[error("database pool unavailable")]
    Pool(#[source] RunError),
    #[error("account query failed")]
    Query(#[source] DieselError),
    #[error("account mutation failed")]
    Mutation(#[source] DieselError),
    #[error("email address already exists")]
    DuplicateEmail(#[source] DieselError),
    #[error("user name already exists")]
    DuplicateUserName(#[source] DieselError),
    #[error("user name is held by another account")]
    UserNameUnavailable,
    #[error("account was not found")]
    AccountNotFound,
    #[error("credentials were not accepted")]
    InvalidCredentials,
    #[error("the account's email address is not verified")]
    EmailNotVerified,
    #[error("a detached account mutation task failed before reporting its outcome")]
    BackgroundTask(#[source] tokio::task::JoinError),
    #[error("the protected system actor cannot be deleted or purged")]
    SystemActorProtected,
    #[error("the last active owner cannot delete their account")]
    LastActiveYounghyun,
    #[error("current database role does not authorize account hard purge")]
    HardPurgeRequesterUnauthorized,
    #[error("media cleanup record was not found")]
    MediaCleanupNotFound,
    #[error("media cleanup object location is invalid")]
    InvalidMediaCleanupLocation,
    #[error("media cleanup original URL did not match")]
    MediaCleanupOriginalUrlMismatch,
    #[error("media cleanup record is already resolved to another object")]
    MediaCleanupAlreadyResolved,
    #[error("media cleanup object is already represented by another record")]
    MediaCleanupObjectConflict,
    #[error("media cleanup failure batch exceeds its {max_items}-item limit")]
    MediaCleanupBatchTooLarge { max_items: usize },
    #[error("media cleanup reason is not supported by the durable ledger")]
    InvalidMediaCleanupReason,
    #[error("account has already been deleted")]
    AccountAlreadyDeleted,
    #[error("account must be deleted before retained identity can be purged")]
    AccountNotDeleted,
    #[error("account must be hard-purged before profile metadata can be finalized")]
    AccountNotHardPurged,
    #[error("retained identity cannot be purged before {purge_after}")]
    RetentionPeriodActive { purge_after: jiff::Timestamp },
    #[error("account credentials changed while deletion was being confirmed")]
    AccountChanged,
    #[error("the protected system actor used for neutral identity defaults is missing")]
    SystemActorMissing,
    #[error("retained account identity is missing")]
    RetainedIdentityMissing,
    #[error("account-retention schedule exceeded the supported timestamp range")]
    RetentionScheduleOverflow,
    #[error("stored account lifecycle columns do not describe a valid state")]
    InvalidLifecycleState,
    #[error("profile-cleanup row count exceeded the supported platform range")]
    ProfileCleanupCountOverflow,
    #[error("email-verification capability was rejected: {0}")]
    EmailVerificationRejected(CapabilityRejection),
    #[error("password-reset capability was rejected: {0}")]
    PasswordResetRejected(CapabilityRejection),
    #[error("token has already been consumed")]
    TokenAlreadyConsumed,
    #[error("operating-system entropy was unavailable for a one-time email capability")]
    CapabilityEntropy(#[source] getrandom::Error),
    #[error("account email is already verified")]
    EmailAlreadyVerified,
    #[error("role ID {0} is not recognized")]
    InvalidRoleId(Uuid),
    #[error("email address is invalid")]
    InvalidEmail,
    #[error("user name is invalid")]
    InvalidUserName,
    #[error("country, language, or subdivision selection is invalid")]
    InvalidAccountGeography,
    #[error("password does not meet policy")]
    InvalidPassword,
    #[error("password did not match")]
    WrongPassword,
    #[error("password work queue reached its fixed limit of {max_jobs} jobs")]
    PasswordWorkSaturated { max_jobs: usize },
    #[error("password hashing failed")]
    PasswordHash(#[source] anyhow::Error),
    #[error("password verification failed")]
    PasswordVerification(#[source] anyhow::Error),
    #[error("operating-system entropy was unavailable for session creation")]
    SessionEntropy(#[source] getrandom::Error),
    #[error("session-token generation exhausted collision retries")]
    SessionTokenCollision,
    #[error("session store reached its fixed limit of {max_sessions} sessions")]
    SessionStoreSaturated { max_sessions: usize },
    #[error("OpenID Connect is not configured")]
    OidcDisabled,
    #[error("operating-system entropy was unavailable for OpenID Connect flow creation")]
    OidcFlowEntropy(#[source] getrandom::Error),
    #[error("OpenID Connect authorization flow was invalid, expired, or already consumed")]
    OidcFlowRejected,
    #[error("OpenID Connect provider rejected or failed the token exchange")]
    OidcTokenExchange(#[source] anyhow::Error),
    #[error("OpenID Connect ID token failed validation")]
    OidcTokenValidation(#[source] anyhow::Error),
    #[error("OpenID Connect provider did not supply a verified valid email claim")]
    OidcProviderEmailRejected,
    #[error("OpenID Connect identity is not linked to an active verified local account")]
    OidcIdentityNotLinked,
    #[error("OpenID Connect identity is already linked to another account")]
    OidcIdentityConflict(#[source] DieselError),
    #[error("this account already links another subject from the configured issuer")]
    OidcProviderAlreadyLinked,
    #[error("OpenID Connect link completion does not match the current account")]
    OidcLinkSessionMismatch,
    #[error("OpenID Connect identity was not linked to this account")]
    OidcIdentityNotFound,
    #[error("another usable login method is required before unlinking OpenID Connect")]
    OidcAnotherLoginRequired,
}

impl From<diesel::result::Error> for AccountError {
    fn from(error: diesel::result::Error) -> Self {
        Self::Mutation(error)
    }
}

impl AccountError {
    /// Text for logs: this error followed by the causes it carries.
    ///
    /// A failed token exchange keeps only its own message. The provider's error description
    /// and the JSON parse error under it can repeat parts of the token response, so their
    /// text cannot be shown to be free of token material. ID-token validation errors name
    /// only the issuer, audience, algorithm, key, or time that failed, and are included.
    pub fn diagnostic(&self) -> String {
        match self {
            Self::OidcTokenExchange(_) => self.to_string(),
            _ => error_chain(self),
        }
    }

    /// Whether retrying the same operation can succeed without changing its input.
    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Pool(_)
            | Self::PasswordWorkSaturated { .. }
            | Self::SessionEntropy(_)
            | Self::SessionTokenCollision
            | Self::SessionStoreSaturated { .. }
            | Self::OidcFlowEntropy(_)
            | Self::OidcTokenExchange(_) => true,
            Self::Query(error) | Self::Mutation(error) => is_retryable_diesel_error(error),
            _ => false,
        }
    }
}

fn is_retryable_diesel_error(error: &DieselError) -> bool {
    match error {
        DieselError::DatabaseError(kind, _) => matches!(
            *kind,
            DatabaseErrorKind::SerializationFailure | DatabaseErrorKind::ClosedConnection
        ),
        _ => false,
    }
}
