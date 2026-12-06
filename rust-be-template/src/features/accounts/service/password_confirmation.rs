//! Current-password confirmation shared by the changes that require it.

use std::future::Future;

use uuid::Uuid;
use zeroize::Zeroizing;

use crate::features::accounts::{
    domain::account::PasswordSnapshot,
    error::AccountError,
    service::{
        account_service::AccountService, authentication::password_within_auth_bound,
        password_work::PasswordBudget,
    },
};

impl AccountService {
    /// Confirms the current password of an active account.
    ///
    /// Returns the hash that matched. The caller passes it to the transaction that applies
    /// its change, which rejects the change if the stored hash has moved on since.
    pub(super) async fn confirm_current_password(
        &self,
        user_id: Uuid,
        current_password: &str,
    ) -> Result<Zeroizing<String>, AccountError> {
        self.confirm_password_against(current_password, self.repository.password_snapshot(user_id))
            .await
    }

    /// Confirms `current_password` against a snapshot the caller chooses how to load.
    ///
    /// The length bound is checked before `snapshot` is first polled, so an oversized
    /// password costs neither a query nor Argon2 work. The session-consistency read guard
    /// spans the load and the verification, so a password reset cannot commit between
    /// them and leave this confirmation holding a hash that is no longer current. The
    /// verification draws from the confirmation pool, not the login pool.
    pub(super) async fn confirm_password_against<F>(
        &self,
        current_password: &str,
        snapshot: F,
    ) -> Result<Zeroizing<String>, AccountError>
    where
        F: Future<Output = Result<PasswordSnapshot, AccountError>>,
    {
        if !password_within_auth_bound(current_password) {
            return Err(AccountError::InvalidPassword);
        }
        let _session_consistency = self.session_consistency.read().await;
        let PasswordSnapshot { password_hash } = snapshot.await?;
        let password_matches = self
            .verify_password(
                PasswordBudget::Confirmation,
                current_password,
                &password_hash,
            )
            .await?;
        if password_matches {
            Ok(password_hash)
        } else {
            Err(AccountError::WrongPassword)
        }
    }
}
