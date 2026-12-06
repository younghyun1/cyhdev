//! Password-reset and email-verification token persistence.

use diesel::{ExpressionMethods, OptionalExtension, QueryDsl, SelectableHelper};
use diesel_async::{AsyncConnection, RunQueryDsl};
use jiff::Timestamp;
use jiff_diesel::ToDiesel;
use uuid::Uuid;

use crate::{
    features::accounts::{
        domain::account::{
            EmailVerificationReceipt, PasswordResetReceipt, PasswordResetRequestReceipt,
        },
        domain::capability_token::{CapabilityDigest, CapabilityTokenState},
        error::AccountError,
        repository::{
            account_repository::AccountRepository,
            records::{
                AccountRecord, EmailVerificationTokenRecord, NewPasswordResetTokenRecord,
                PasswordResetTokenRecord, UpdatePasswordRecord,
            },
            sql_functions::lower,
        },
    },
    schema::{account_oidc_identities, email_verification_tokens, password_reset_tokens, users},
};

impl AccountRepository {
    /// Replaces the account's reset capability, or returns `None` when no account may
    /// receive one.
    ///
    /// A system actor is skipped like an absent account: it has no password to reset and
    /// its address is not a mailbox.
    pub async fn issue_password_reset_token(
        &self,
        user_email: &str,
        digest: &CapabilityDigest,
        created_at: Timestamp,
        expires_at: Timestamp,
    ) -> Result<Option<PasswordResetRequestReceipt>, AccountError> {
        let mut connection = self.connection().await?;
        connection
            .transaction::<Option<PasswordResetRequestReceipt>, AccountError, _>(
                async move |connection| {
                    let account = users::table
                        .filter(lower(users::user_email).eq(lower(user_email)))
                        .filter(users::user_deleted_at.is_null())
                        .filter(users::user_is_system_actor.eq(false))
                        .select((users::user_id, users::user_email))
                        .for_update()
                        .first::<(Uuid, String)>(&mut *connection)
                        .await
                        .optional()?;
                    let (user_id, stored_email) = match account {
                        Some(account) => account,
                        None => return Ok(None),
                    };
                    // One live reset capability per account keeps replacement and
                    // cleanup atomic. Deleting consumed and expired rows here also
                    // bounds per-account token history without a second query.
                    diesel::delete(
                        password_reset_tokens::table
                            .filter(password_reset_tokens::user_id.eq(user_id)),
                    )
                    .execute(&mut *connection)
                    .await?;
                    diesel::insert_into(password_reset_tokens::table)
                        .values(NewPasswordResetTokenRecord {
                            user_id,
                            password_reset_token_hash: digest.as_bytes(),
                            password_reset_token_expires_at: expires_at,
                            password_reset_token_created_at: created_at,
                        })
                        .execute(&mut *connection)
                        .await?;
                    Ok(Some(PasswordResetRequestReceipt {
                        user_email: stored_email,
                        verify_by: expires_at,
                    }))
                },
            )
            .await
    }

    pub async fn password_reset_token(
        &self,
        digest: &CapabilityDigest,
    ) -> Result<Option<CapabilityTokenState>, AccountError> {
        let mut connection = self.connection().await?;
        password_reset_tokens::table
            .filter(password_reset_tokens::password_reset_token_hash.eq(digest.as_bytes()))
            .select(PasswordResetTokenRecord::as_select())
            .first::<PasswordResetTokenRecord>(&mut connection)
            .await
            .optional()
            .map(|record| record.map(Into::into))
            .map_err(AccountError::Query)
    }

    pub async fn consume_password_reset_token(
        &self,
        token: &CapabilityTokenState,
        consumed_at: Timestamp,
        password_hash: &str,
    ) -> Result<PasswordResetReceipt, AccountError> {
        let mut connection = self.connection().await?;
        let update = UpdatePasswordRecord {
            user_password_hash: password_hash,
            user_updated_at: consumed_at.to_diesel(),
        };
        let transaction_result = connection
            .transaction::<(AccountRecord, usize), diesel::result::Error, _>(async |connection| {
                let consumed = diesel::update(
                    password_reset_tokens::table
                        .filter(password_reset_tokens::password_reset_token_id.eq(token.token_id))
                        .filter(password_reset_tokens::password_reset_token_used_at.is_null()),
                )
                .set(
                    password_reset_tokens::password_reset_token_used_at.eq(consumed_at.to_diesel()),
                )
                .execute(&mut *connection)
                .await?;

                if consumed != 1 {
                    return Err(diesel::result::Error::RollbackTransaction);
                }

                let account = diesel::update(
                    users::table
                        .filter(users::user_id.eq(token.user_id))
                        .filter(users::user_deleted_at.is_null()),
                )
                .set(&update)
                .returning(AccountRecord::as_returning())
                .get_result(&mut *connection)
                .await?;
                // A reset proves control of the email, not of linked providers. Removing the
                // links ends access held by whoever linked one while they had the account.
                let links_removed = diesel::delete(account_oidc_identities::table.filter(
                    account_oidc_identities::account_oidc_identity_user_id.eq(token.user_id),
                ))
                .execute(&mut *connection)
                .await?;
                Ok((account, links_removed))
            })
            .await;

        match transaction_result {
            Ok((account, links_removed)) => {
                let mut receipt = account.into_password_reset_receipt();
                receipt.oidc_links_removed = links_removed;
                Ok(receipt)
            }
            Err(diesel::result::Error::RollbackTransaction) => {
                Err(AccountError::TokenAlreadyConsumed)
            }
            Err(error) => Err(AccountError::Mutation(error)),
        }
    }

    pub async fn email_verification_token(
        &self,
        digest: &CapabilityDigest,
    ) -> Result<Option<CapabilityTokenState>, AccountError> {
        let mut connection = self.connection().await?;
        email_verification_tokens::table
            .filter(email_verification_tokens::email_verification_token_hash.eq(digest.as_bytes()))
            .select(EmailVerificationTokenRecord::as_select())
            .first::<EmailVerificationTokenRecord>(&mut connection)
            .await
            .optional()
            .map(|record| record.map(Into::into))
            .map_err(AccountError::Query)
    }

    pub async fn consume_email_verification_token(
        &self,
        token: &CapabilityTokenState,
        verified_at: Timestamp,
    ) -> Result<EmailVerificationReceipt, AccountError> {
        let mut connection = self.connection().await?;
        let transaction_result = connection
            .transaction::<String, diesel::result::Error, _>(async |connection| {
                let consumed = diesel::update(
                    email_verification_tokens::table
                        .filter(
                            email_verification_tokens::email_verification_token_id
                                .eq(token.token_id),
                        )
                        .filter(
                            email_verification_tokens::email_verification_token_used_at.is_null(),
                        ),
                )
                .set(
                    email_verification_tokens::email_verification_token_used_at
                        .eq(verified_at.to_diesel()),
                )
                .execute(&mut *connection)
                .await?;

                if consumed != 1 {
                    return Err(diesel::result::Error::RollbackTransaction);
                }

                diesel::update(
                    users::table
                        .filter(users::user_id.eq(token.user_id))
                        .filter(users::user_is_email_verified.eq(false))
                        .filter(users::user_deleted_at.is_null()),
                )
                .set((
                    users::user_is_email_verified.eq(true),
                    users::user_updated_at.eq(verified_at.to_diesel()),
                ))
                .returning(users::user_email)
                .get_result::<String>(&mut *connection)
                .await
            })
            .await;

        match transaction_result {
            Ok(user_email) => Ok(EmailVerificationReceipt {
                user_id: token.user_id,
                user_email,
                verified_at,
            }),
            Err(diesel::result::Error::RollbackTransaction) => {
                Err(AccountError::TokenAlreadyConsumed)
            }
            Err(diesel::result::Error::NotFound) => Err(AccountError::EmailAlreadyVerified),
            Err(error) => Err(AccountError::Mutation(error)),
        }
    }
}
