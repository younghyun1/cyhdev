//! Checks used by the authorization administration case: lease ordering and audit immutability.

use std::{sync::Arc, time::Duration};

use diesel::{ExpressionMethods, QueryDsl};
use diesel_async::RunQueryDsl;
use uuid::Uuid;

use rust_be_template::{
    features::accounts::domain::role::RoleType, schema::authorization_audit_events,
};

use crate::support::{
    database::{TestResult, require},
    fixtures::{AccountTestContext, seed_account},
    roles::seed_role,
};

/// A role change must wait while a current-authority lease for the same owner is held.
pub(super) async fn assert_authority_lease_serializes_role_change(
    context: &AccountTestContext,
    actor_user_id: Uuid,
) -> TestResult {
    // The audited use case refuses an owner demoting themselves and removing the last
    // owner, so a second owner performs the demotion.
    let second_owner = seed_account(context, "AuthSecondOwner").await?;
    seed_role(&context.pool, second_owner.user_id, RoleType::Younghyun).await?;
    let authority_lease = context
        .accounts
        .acquire_current_younghyun_authority(actor_user_id)
        .await?;
    let accounts = Arc::clone(&context.accounts);
    let acting_owner = second_owner.user_id;
    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let mut demotion = tokio::spawn(async move {
        let _started = started_tx.send(()).is_ok();
        accounts
            .assign_role_as_administrator(
                acting_owner,
                actor_user_id,
                RoleType::User.id(),
                "Demote an owner under a held lease".to_owned(),
                None,
            )
            .await
    });
    started_rx.await?;
    // A role change that ignored the lease would commit well within this window; one
    // that waits on it is still pending when the window closes.
    require(
        tokio::time::timeout(Duration::from_millis(100), &mut demotion)
            .await
            .is_err(),
        "role mutation bypassed the current-authority read lease",
    )?;
    drop(authority_lease);
    let receipt = demotion.await??;
    require(
        receipt.role_type == RoleType::User,
        "role mutation did not resume after the authority lease was released",
    )
}

/// The audit table rejects update, delete, and truncate.
pub(super) async fn assert_audit_guards(
    context: &AccountTestContext,
    audit_event_id: Uuid,
) -> TestResult {
    let mut connection = context.pool.get().await?;
    let update_result = diesel::update(
        authorization_audit_events::table
            .filter(authorization_audit_events::authorization_audit_event_id.eq(audit_event_id)),
    )
    .set(authorization_audit_events::authorization_audit_event_reason.eq("Rewrite audit record"))
    .execute(&mut connection)
    .await;
    require(
        update_result.is_err(),
        "audit update trigger allowed mutation",
    )?;
    let delete_result = diesel::delete(
        authorization_audit_events::table
            .filter(authorization_audit_events::authorization_audit_event_id.eq(audit_event_id)),
    )
    .execute(&mut connection)
    .await;
    require(
        delete_result.is_err(),
        "audit delete trigger allowed mutation",
    )?;
    // Diesel has no TRUNCATE query-builder node; this test-only DDL verifies the
    // separate statement-level guard rather than interpolating any input.
    let truncate_result = diesel::sql_query("TRUNCATE TABLE authorization_audit_events")
        .execute(&mut connection)
        .await;
    require(
        truncate_result.is_err(),
        "audit truncate trigger allowed mutation",
    )
}
