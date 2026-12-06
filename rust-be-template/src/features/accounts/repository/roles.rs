//! Account-role persistence.

use diesel::{ExpressionMethods, OptionalExtension, QueryDsl};
use diesel_async::{AsyncConnection, RunQueryDsl};
use uuid::Uuid;

use crate::{
    features::accounts::{
        domain::role::RoleType,
        error::AccountError,
        repository::{account_repository::AccountRepository, records::NewUserRoleRecord},
    },
    schema::{user_roles, users},
};

impl AccountRepository {
    /// Returns the account's role, assigning the default to a row that has none.
    ///
    /// The account row is locked first, so two sessions created at once for a legacy row
    /// cannot both insert an assignment.
    pub async fn role_for_user_or_insert_default(
        &self,
        user_id: Uuid,
        default_role: RoleType,
    ) -> Result<RoleType, AccountError> {
        let mut connection = self.connection().await?;
        connection
            .transaction::<RoleType, AccountError, _>(async move |connection| {
                lock_active_account(connection, user_id).await?;
                if let Some(role) = assigned_role(connection, user_id).await? {
                    return Ok(role);
                }
                diesel::insert_into(user_roles::table)
                    .values(NewUserRoleRecord {
                        user_id,
                        role_id: default_role.id(),
                    })
                    .execute(&mut *connection)
                    .await?;
                Ok(default_role)
            })
            .await
    }
}

/// Converts a stored role identifier, rejecting one the role catalog does not define.
pub(super) fn known_role(role_id: Option<Uuid>) -> Result<Option<RoleType>, AccountError> {
    match role_id {
        Some(role_id) => match RoleType::from_uuid(role_id) {
            Some(role) => Ok(Some(role)),
            None => Err(AccountError::InvalidRoleId(role_id)),
        },
        None => Ok(None),
    }
}

/// Reads an account's role inside a transaction that already holds its account-row lock.
///
/// `None` is a legacy row without an assignment; the caller decides whether to insert the
/// default.
pub(super) async fn assigned_role(
    connection: &mut diesel_async::AsyncPgConnection,
    user_id: Uuid,
) -> Result<Option<RoleType>, AccountError> {
    let role_id = user_roles::table
        .filter(user_roles::user_id.eq(user_id))
        .select(user_roles::role_id)
        .first::<Uuid>(&mut *connection)
        .await
        .optional()?;
    known_role(role_id)
}

async fn lock_active_account(
    connection: &mut diesel_async::AsyncPgConnection,
    user_id: Uuid,
) -> Result<(), AccountError> {
    let active_user = users::table
        .filter(users::user_id.eq(user_id))
        .filter(users::user_deleted_at.is_null())
        .select(users::user_id)
        .for_update()
        .first::<Uuid>(&mut *connection)
        .await
        .optional()?;
    match active_user {
        Some(_) => Ok(()),
        None => Err(AccountError::AccountNotFound),
    }
}
