//! Maps account use-case failures onto the existing HTTP error contract.

use crate::{
    errors::code_error::{CodeError, CodeErrorResp, code_err},
    features::accounts::error::AccountError,
};

/// Storage operation used to retain the endpoint-specific legacy error code.
#[derive(Clone, Copy)]
pub(super) enum AccountMutation {
    Insert,
    Update,
}

/// Converts an account boundary error into the public HTTP error envelope.
///
/// This is the fallback for every handler, so each arm must be safe for any route: token
/// state, email existence, and a wrong confirmation password map to the same generic
/// responses their dedicated mappers use. The log detail carries the cause chain; it is
/// never serialized.
pub(super) fn map_account_error(error: AccountError, mutation: AccountMutation) -> CodeErrorResp {
    let code = match &error {
        AccountError::Pool(_) => CodeError::POOL_ERROR,
        AccountError::Query(_) | AccountError::InvalidRoleId(_) => CodeError::DB_QUERY_ERROR,
        AccountError::Mutation(_) => match mutation {
            AccountMutation::Insert => CodeError::DB_INSERTION_ERROR,
            AccountMutation::Update => CodeError::DB_UPDATE_ERROR,
        },
        AccountError::DuplicateEmail(_) => CodeError::ACCOUNT_IDENTITY_UNAVAILABLE,
        AccountError::DuplicateUserName(_) | AccountError::UserNameUnavailable => {
            CodeError::USER_NAME_INVALID
        }
        AccountError::AccountNotFound => CodeError::USER_NOT_FOUND,
        AccountError::InvalidCredentials => CodeError::INVALID_CREDENTIALS,
        AccountError::EmailNotVerified => CodeError::LOGIN_EMAIL_NOT_VERIFIED,
        AccountError::BackgroundTask(_) => CodeError::JOIN_ERROR,
        AccountError::SystemActorProtected => CodeError::SYSTEM_ACTOR_PROTECTED,
        AccountError::HardPurgeRequesterUnauthorized => CodeError::IS_NOT_SUPERUSER,
        AccountError::MediaCleanupNotFound => CodeError::MEDIA_CLEANUP_NOT_FOUND,
        AccountError::InvalidMediaCleanupLocation
        | AccountError::MediaCleanupBatchTooLarge { .. }
        | AccountError::InvalidMediaCleanupReason => CodeError::INVALID_REQUEST,
        AccountError::MediaCleanupOriginalUrlMismatch
        | AccountError::MediaCleanupAlreadyResolved
        | AccountError::MediaCleanupObjectConflict => CodeError::MEDIA_CLEANUP_CONFLICT,
        AccountError::AccountAlreadyDeleted
        | AccountError::AccountNotDeleted
        | AccountError::AccountNotHardPurged
        | AccountError::LastActiveYounghyun
        | AccountError::RetentionPeriodActive { .. }
        | AccountError::AccountChanged => CodeError::ACCOUNT_LIFECYCLE_CONFLICT,
        AccountError::SystemActorMissing
        | AccountError::RetainedIdentityMissing
        | AccountError::RetentionScheduleOverflow
        | AccountError::InvalidLifecycleState
        | AccountError::ProfileCleanupCountOverflow => CodeError::DB_QUERY_ERROR,
        AccountError::EmailVerificationRejected(_) | AccountError::EmailAlreadyVerified => {
            CodeError::INVALID_EMAIL_VERIFICATION_TOKEN
        }
        AccountError::PasswordResetRejected(_) => CodeError::PASSWORD_RESET_REJECTED,
        AccountError::TokenAlreadyConsumed => CodeError::INVALID_REQUEST,
        AccountError::CapabilityEntropy(_) => CodeError::DB_INSERTION_ERROR,
        AccountError::InvalidEmail => CodeError::EMAIL_INVALID,
        AccountError::InvalidUserName => CodeError::USER_NAME_INVALID,
        AccountError::InvalidAccountGeography => CodeError::INVALID_REQUEST,
        AccountError::InvalidPassword => CodeError::PASSWORD_INVALID,
        AccountError::WrongPassword => CodeError::ACCOUNT_PASSWORD_CONFIRMATION_FAILED,
        AccountError::PasswordWorkSaturated { .. } => CodeError::AUTH_THROTTLED,
        AccountError::PasswordHash(_) => CodeError::COULD_NOT_HASH_PW,
        AccountError::PasswordVerification(_) => CodeError::COULD_NOT_VERIFY_PW,
        AccountError::SessionEntropy(_) | AccountError::SessionTokenCollision => {
            CodeError::SESSION_CREATION_FAILED
        }
        AccountError::SessionStoreSaturated { .. } => CodeError::SESSION_STORE_SATURATED,
        AccountError::OidcDisabled => CodeError::OIDC_DISABLED,
        AccountError::OidcFlowEntropy(_) | AccountError::OidcTokenExchange(_) => {
            CodeError::OIDC_TEMPORARILY_UNAVAILABLE
        }
        AccountError::OidcFlowRejected
        | AccountError::OidcTokenValidation(_)
        | AccountError::OidcProviderEmailRejected => CodeError::OIDC_FLOW_REJECTED,
        AccountError::OidcIdentityNotLinked | AccountError::OidcIdentityNotFound => {
            CodeError::OIDC_IDENTITY_NOT_LINKED
        }
        AccountError::OidcIdentityConflict(_)
        | AccountError::OidcProviderAlreadyLinked
        | AccountError::OidcLinkSessionMismatch
        | AccountError::OidcAnotherLoginRequired => CodeError::OIDC_IDENTITY_CONFLICT,
    };

    let response = code_err(code, error.diagnostic());
    match error {
        AccountError::PasswordWorkSaturated { max_jobs } => {
            tracing::warn!(
                event = "auth_password_work_rejected",
                max_jobs,
                "Authentication password work rejected"
            );
            response.with_retry_after(std::time::Duration::from_secs(1))
        }
        _ => response,
    }
}

pub(super) fn map_login_error(error: AccountError) -> CodeErrorResp {
    match error {
        AccountError::InvalidCredentials => code_err(
            CodeError::INVALID_CREDENTIALS,
            "credentials were not accepted",
        ),
        AccountError::EmailNotVerified => code_err(
            CodeError::LOGIN_EMAIL_NOT_VERIFIED,
            "email verification required before sign-in",
        ),
        error => map_account_error(error, AccountMutation::Update),
    }
}

pub(super) fn map_signup_error(error: AccountError) -> CodeErrorResp {
    match error {
        AccountError::DuplicateEmail(_)
        | AccountError::DuplicateUserName(_)
        | AccountError::UserNameUnavailable => code_err(
            CodeError::ACCOUNT_IDENTITY_UNAVAILABLE,
            "requested account identity unavailable",
        ),
        error => map_account_error(error, AccountMutation::Insert),
    }
}

/// Maps every refused reset capability to one public response; the reason stays in the log.
pub(super) fn map_password_reset_error(error: AccountError) -> CodeErrorResp {
    match error {
        AccountError::PasswordResetRejected(_) | AccountError::TokenAlreadyConsumed => {
            code_err(CodeError::PASSWORD_RESET_REJECTED, error)
        }
        error => map_account_error(error, AccountMutation::Update),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;

    use super::{AccountMutation, map_account_error, map_password_reset_error};
    use crate::{
        errors::code_error::CodeError,
        features::accounts::{domain::capability_token::CapabilityRejection, error::AccountError},
    };

    const REJECTIONS: [CapabilityRejection; 4] = [
        CapabilityRejection::NotFound,
        CapabilityRejection::AlreadyUsed,
        CapabilityRejection::NotYetValid,
        CapabilityRejection::Expired,
    ];

    #[test]
    fn refused_reset_capabilities_share_one_response_contract() {
        let errors = REJECTIONS
            .into_iter()
            .map(AccountError::PasswordResetRejected)
            .chain([AccountError::TokenAlreadyConsumed]);
        for error in errors {
            let reason = error.to_string();
            let response = map_password_reset_error(error);
            assert_eq!(
                response.error_code,
                CodeError::PASSWORD_RESET_REJECTED.error_code
            );
            assert_eq!(response.http_status_code, StatusCode::BAD_REQUEST);
            assert_eq!(response.message, CodeError::PASSWORD_RESET_REJECTED.message);
            // The reason is kept for the log and never reaches the response body.
            assert_eq!(response.error_message, reason);
        }
    }

    #[test]
    fn the_fallback_mapper_hides_token_state_and_identity_existence() {
        for rejection in REJECTIONS {
            let reset = map_account_error(
                AccountError::PasswordResetRejected(rejection),
                AccountMutation::Update,
            );
            assert_eq!(
                reset.error_code,
                CodeError::PASSWORD_RESET_REJECTED.error_code
            );
            let verification = map_account_error(
                AccountError::EmailVerificationRejected(rejection),
                AccountMutation::Update,
            );
            assert_eq!(
                verification.error_code,
                CodeError::INVALID_EMAIL_VERIFICATION_TOKEN.error_code
            );
        }
        let already_verified =
            map_account_error(AccountError::EmailAlreadyVerified, AccountMutation::Update);
        assert_eq!(
            already_verified.error_code,
            CodeError::INVALID_EMAIL_VERIFICATION_TOKEN.error_code
        );
        let duplicate_email = map_account_error(
            AccountError::DuplicateEmail(diesel::result::Error::NotFound),
            AccountMutation::Insert,
        );
        assert_eq!(
            duplicate_email.error_code,
            CodeError::ACCOUNT_IDENTITY_UNAVAILABLE.error_code
        );
        let wrong_password =
            map_account_error(AccountError::WrongPassword, AccountMutation::Update);
        assert_eq!(
            wrong_password.error_code,
            CodeError::ACCOUNT_PASSWORD_CONFIRMATION_FAILED.error_code
        );
    }

    #[test]
    fn the_log_detail_keeps_the_cause_the_message_omits() {
        let response = map_account_error(
            AccountError::Query(diesel::result::Error::NotFound),
            AccountMutation::Update,
        );
        assert_eq!(response.message, CodeError::DB_QUERY_ERROR.message);
        assert!(response.error_message.starts_with("account query failed: "));
        assert!(response.error_message.contains("Record not found"));
    }

    #[test]
    fn a_failed_token_exchange_is_logged_without_its_cause() {
        let response = map_account_error(
            AccountError::OidcTokenExchange(anyhow::anyhow!("provider said: secret-code")),
            AccountMutation::Update,
        );
        assert!(!response.error_message.contains("secret-code"));
        let validation = map_account_error(
            AccountError::OidcTokenValidation(anyhow::anyhow!("issuer or audience mismatch")),
            AccountMutation::Update,
        );
        assert!(
            validation
                .error_message
                .contains("issuer or audience mismatch")
        );
    }

    #[test]
    fn final_owner_deletion_uses_the_existing_lifecycle_conflict() {
        let response =
            map_account_error(AccountError::LastActiveYounghyun, AccountMutation::Update);
        assert_eq!(response.http_status_code, StatusCode::CONFLICT);
        assert_eq!(
            response.error_code,
            CodeError::ACCOUNT_LIFECYCLE_CONFLICT.error_code
        );
    }
}
