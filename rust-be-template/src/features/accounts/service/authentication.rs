//! Credential and session use cases.

use crate::{
    features::accounts::{
        domain::{
            account::{LoginCandidate, LoginReceipt},
            role::RoleType,
        },
        error::AccountError,
        service::{account_service::AccountService, password_work::PasswordBudget},
    },
    util::string::validations::validate_password_form,
};

pub const MAX_EMAIL_BYTES: usize = 254;
pub const MAX_PASSWORD_BYTES: usize = 128;
pub const MAX_USER_NAME_BYTES: usize = 80;

impl AccountService {
    pub async fn login(
        &self,
        email: &str,
        password: &str,
        previous_session_token: Option<&str>,
    ) -> Result<LoginReceipt, AccountError> {
        let email = normalize_email(email);
        let email = email.as_str();
        validate_email(email)?;
        if !validate_auth_password(password) {
            return Err(AccountError::InvalidPassword);
        }

        // A session-affecting mutation takes the write side through its commit and
        // refresh/revocation. Holding the read side through session creation prevents
        // an in-flight login from recreating a session with stale account state.
        let _session_consistency = self.session_consistency.read().await;
        let candidate = self.repository.login_account_by_email(email).await?;
        let expected_hash = match &candidate {
            Some(candidate) => candidate.account.password_hash.as_str(),
            None => self.dummy_password_hash.as_ref(),
        };
        let password_matches = self
            .verify_password(PasswordBudget::Authentication, password, expected_hash)
            .await?;
        let LoginCandidate { account, role } = match candidate {
            Some(candidate) if password_matches => candidate,
            Some(_) | None => return Err(AccountError::InvalidCredentials),
        };
        // Only a correct password learns that verification is pending. Until the email owner
        // verifies, the account may belong to whoever registered the address first, so it
        // never receives a session.
        if !account.is_email_verified {
            return Err(AccountError::EmailNotVerified);
        }

        let role_type = match role {
            Some(role_type) => role_type,
            None => {
                self.repository
                    .role_for_user_or_insert_default(account.user_id, RoleType::User)
                    .await?
            }
        };
        let session_token = self
            .sessions
            .create(&account, role_type, previous_session_token, None)
            .await?;
        Ok(LoginReceipt {
            user_id: account.user_id,
            session_token,
        })
    }

    pub async fn logout(&self, session_token: &str) -> bool {
        self.sessions.remove(session_token).await
    }
}

/// Canonical stored and compared form of an email address.
///
/// Emails are stored lowercase and compared with `lower()` in SQL, so the address a person
/// types in any letter case reaches the same account. Trimming matches the abuse limiter.
pub(super) fn normalize_email(email: &str) -> String {
    email.trim().to_lowercase()
}

/// Accepts only a bare mailbox address with a dotted domain.
///
/// The stored string is later handed to the mail builder, which parses a display name and
/// angle brackets out of it. Accepting that form here would let many distinct stored
/// values, each with its own account and its own per-email signup budget, deliver to one
/// mailbox with a caller-chosen display name. Domain literals and single-label domains are
/// refused because a public site has no deliverable address of either kind.
pub(super) fn validate_email(email: &str) -> Result<(), AccountError> {
    if email.len() <= MAX_EMAIL_BYTES
        && email_address::EmailAddress::parse_with_options(email, email_parse_options()).is_ok()
    {
        Ok(())
    } else {
        Err(AccountError::InvalidEmail)
    }
}

/// The parser's own limits bound the local part (64 bytes), each label (63) and the
/// domain (254), but not the whole address, so `validate_email` adds that bound.
fn email_parse_options() -> email_address::Options {
    email_address::Options::default()
        .without_display_text()
        .without_domain_literal()
        .with_required_tld()
}

pub(super) fn validate_auth_password(password: &str) -> bool {
    password_within_auth_bound(password) && validate_password_form(password)
}

pub(super) fn password_within_auth_bound(password: &str) -> bool {
    password.len() <= MAX_PASSWORD_BYTES
}

#[cfg(test)]
mod tests {
    use super::{MAX_EMAIL_BYTES, email_parse_options, normalize_email, validate_email};

    #[test]
    fn bare_addresses_with_a_dotted_domain_are_accepted() {
        for email in [
            "b@example.test",
            "first.last+tag@mail.example.test",
            "b@xn--9t4b11yi5a.example",
        ] {
            assert!(validate_email(email).is_ok(), "{email} was rejected");
        }
        assert!(validate_email(&normalize_email("  Mixed.Case@Example.TEST ")).is_ok());
    }

    #[test]
    fn display_names_domain_literals_and_single_label_domains_are_rejected() {
        for email in [
            "a <b@example.test>",
            "<b@example.test>",
            "\"a\" <b@example.test>",
            "b@[127.0.0.1]",
            "b@[IPv6:::1]",
            "b@localhost",
            "system@localhost",
            "b@example.test, c@example.test",
            "example.test",
            "",
        ] {
            assert!(validate_email(email).is_err(), "{email} was accepted");
        }
    }

    #[test]
    fn length_is_bounded_before_parsing() {
        let domain = "@example.test";
        let longest = format!("{}{domain}", "a".repeat(64));
        assert!(longest.len() <= MAX_EMAIL_BYTES);
        assert!(validate_email(&longest).is_ok());
        // Every part is within the parser's own limits, so only the whole-address
        // bound can refuse this one.
        let label = "b".repeat(63);
        let oversized = format!("{}@{label}.{label}.{label}.example", "a".repeat(64));
        assert!(oversized.len() > MAX_EMAIL_BYTES);
        assert!(
            email_address::EmailAddress::parse_with_options(&oversized, email_parse_options())
                .is_ok()
        );
        assert!(validate_email(&oversized).is_err());
    }
}
