//! Full-profile update use case with password confirmation and session refresh.

use std::sync::Arc;

use jiff::Timestamp;
use uuid::Uuid;

use crate::{
    features::accounts::{
        domain::account::{AccountProfile, ProfileUpdateCommand},
        error::AccountError,
        service::{
            account_service::AccountService,
            authentication::{MAX_USER_NAME_BYTES, password_within_auth_bound},
            session_coordination::run_to_completion,
        },
    },
    util::string::validations::validate_username,
};

impl AccountService {
    pub async fn update_profile(
        self: &Arc<Self>,
        user_id: Uuid,
        current_password: &str,
        mut command: ProfileUpdateCommand,
    ) -> Result<AccountProfile, AccountError> {
        command.user_name = command.user_name.trim().to_owned();
        // Checked here as well as in the confirmation so an oversized password is still
        // reported before an invalid user name.
        if !password_within_auth_bound(current_password) {
            return Err(AccountError::InvalidPassword);
        }
        if command.user_name.len() > MAX_USER_NAME_BYTES || !validate_username(&command.user_name) {
            return Err(AccountError::InvalidUserName);
        }

        let password_hash = self
            .confirm_current_password(user_id, current_password)
            .await?;

        let service = Arc::clone(self);
        run_to_completion(async move {
            let _session_consistency = service.session_consistency.write().await;
            let profile = service
                .repository
                .update_profile(user_id, &password_hash, &command, Timestamp::now())
                .await?;
            service
                .refresh_sessions_after_commit(user_id, "update_profile")
                .await;
            Ok(profile)
        })
        .await
    }
}
