//! Atomic full-profile updates for active accounts.

use diesel::{ExpressionMethods, OptionalExtension, QueryDsl, SelectableHelper};
use diesel_async::{AsyncConnection, RunQueryDsl};
use jiff::Timestamp;
use jiff_diesel::ToDiesel;
use uuid::Uuid;

use crate::{
    features::accounts::{
        domain::account::{AccountProfile, ProfileUpdateCommand},
        error::AccountError,
        repository::{
            account_repository::AccountRepository, geography::ensure_account_geography,
            records::AccountProfileRecord, registration::USER_NAME_UNIQUE_CONSTRAINT,
        },
    },
    schema::users,
};

impl AccountRepository {
    pub async fn update_profile(
        &self,
        user_id: Uuid,
        expected_password_hash: &str,
        command: &ProfileUpdateCommand,
        updated_at: Timestamp,
    ) -> Result<AccountProfile, AccountError> {
        let mut connection = self.connection().await?;
        let result = connection
            .transaction::<AccountProfile, AccountError, _>(async move |connection| {
                let credentials = users::table
                    .filter(users::user_id.eq(user_id))
                    .filter(users::user_deleted_at.is_null())
                    .select((users::user_password_hash, users::user_is_system_actor))
                    .for_update()
                    .first::<(String, bool)>(&mut *connection)
                    .await
                    .optional()?
                    .ok_or(AccountError::AccountNotFound)?;
                if credentials.1 {
                    return Err(AccountError::SystemActorProtected);
                }
                if credentials.0 != expected_password_hash {
                    return Err(AccountError::AccountChanged);
                }

                ensure_account_geography(
                    connection,
                    command.country,
                    command.language,
                    command.subdivision,
                )
                .await?;

                diesel::update(users::table.filter(users::user_id.eq(user_id)))
                    .set((
                        users::user_name.eq(&command.user_name),
                        users::user_country.eq(command.country),
                        users::user_language.eq(command.language),
                        users::user_subdivision.eq(command.subdivision),
                        users::user_updated_at.eq(updated_at.to_diesel()),
                    ))
                    .returning(AccountProfileRecord::as_returning())
                    .get_result::<AccountProfileRecord>(&mut *connection)
                    .await
                    .map(Into::into)
                    .map_err(AccountError::Mutation)
            })
            .await;
        result.map_err(classify_profile_update_error)
    }
}

fn classify_profile_update_error(error: AccountError) -> AccountError {
    let duplicate_user_name = match &error {
        AccountError::Mutation(diesel::result::Error::DatabaseError(
            diesel::result::DatabaseErrorKind::UniqueViolation,
            information,
        )) => information.constraint_name() == Some(USER_NAME_UNIQUE_CONSTRAINT),
        _ => false,
    };
    if duplicate_user_name {
        match error {
            AccountError::Mutation(source) => AccountError::DuplicateUserName(source),
            error => error,
        }
    } else {
        error
    }
}
