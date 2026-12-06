//! Role fixtures written directly to PostgreSQL, and a read of what is stored.

use diesel::{ExpressionMethods, OptionalExtension, QueryDsl};
use diesel_async::{AsyncPgConnection, RunQueryDsl, pooled_connection::bb8::Pool};
use uuid::Uuid;

use rust_be_template::{features::accounts::domain::role::RoleType, schema::user_roles};

use super::database::{HarnessError, TestResult};

/// Gives an account a role without going through the account service.
///
/// The application changes roles only through the audited administration use case, which
/// needs an existing owner as its actor. A fixture has no owner yet, so it writes the
/// assignment itself. Nothing is audited, no lock is taken, and no session is refreshed: a
/// test that depends on any of those calls `assign_role_as_administrator` with a seeded
/// owner as the actor.
pub async fn seed_role(
    pool: &Pool<AsyncPgConnection>,
    user_id: Uuid,
    role: RoleType,
) -> TestResult {
    let mut connection = pool.get().await?;
    diesel::insert_into(user_roles::table)
        .values((
            user_roles::user_id.eq(user_id),
            user_roles::role_id.eq(role.id()),
        ))
        .on_conflict(user_roles::user_id)
        .do_update()
        .set(user_roles::role_id.eq(role.id()))
        .execute(&mut connection)
        .await?;
    Ok(())
}

/// The role PostgreSQL holds for an account, or `None` when it has no assignment.
pub async fn stored_role(
    pool: &Pool<AsyncPgConnection>,
    user_id: Uuid,
) -> TestResult<Option<RoleType>> {
    let mut connection = pool.get().await?;
    let role_id = user_roles::table
        .filter(user_roles::user_id.eq(user_id))
        .select(user_roles::role_id)
        .first::<Uuid>(&mut connection)
        .await
        .optional()?;
    match role_id {
        Some(role_id) => match RoleType::from_uuid(role_id) {
            Some(role) => Ok(Some(role)),
            None => Err(Box::new(HarnessError::Assertion {
                message: "stored role identifier is not a known role",
            })),
        },
        None => Ok(None),
    }
}
