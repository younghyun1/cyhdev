//! Email-verification use case.

use std::sync::Arc;

use jiff::Timestamp;

use crate::features::accounts::{
    domain::{
        account::EmailVerificationReceipt,
        capability_token::{CapabilityDigest, CapabilityRejection},
    },
    error::AccountError,
    service::{account_service::AccountService, session_coordination::run_to_completion},
};

impl AccountService {
    pub async fn verify_email(
        self: &Arc<Self>,
        token_value: impl AsRef<str>,
    ) -> Result<EmailVerificationReceipt, AccountError> {
        let not_found = AccountError::EmailVerificationRejected(CapabilityRejection::NotFound);
        let digest = match CapabilityDigest::from_submitted(token_value.as_ref()) {
            Some(digest) => digest,
            None => return Err(not_found),
        };
        let now = Timestamp::now();
        let token = match self.repository.email_verification_token(&digest).await? {
            Some(token) => token,
            None => return Err(not_found),
        };
        if let Some(rejection) = token.rejection_at(now) {
            return Err(AccountError::EmailVerificationRejected(rejection));
        }

        let service = Arc::clone(self);
        run_to_completion(async move {
            let _session_consistency = service.session_consistency.write().await;
            let receipt = match service
                .repository
                .consume_email_verification_token(&token, now)
                .await
            {
                // A concurrent submission of the same token committed first.
                Err(AccountError::TokenAlreadyConsumed) => {
                    return Err(AccountError::EmailVerificationRejected(
                        CapabilityRejection::AlreadyUsed,
                    ));
                }
                result => result?,
            };
            // A session opened before verification could belong to whoever registered the
            // address first, so verification ends every session instead of upgrading it.
            let revoked = service.sessions.remove_for_user(receipt.user_id).await;
            tracing::trace!(user_id = %receipt.user_id, revoked, "Revoked sessions after email verification");
            Ok(receipt)
        })
        .await
    }
}
