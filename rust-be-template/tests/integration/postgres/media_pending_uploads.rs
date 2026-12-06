//! PostgreSQL coverage for objects registered in the cleanup ledger before upload.

use std::{collections::HashSet, sync::Arc, time::Duration};

use diesel::{ExpressionMethods, QueryDsl};
use diesel_async::RunQueryDsl;
use jiff::{SignedDuration, Timestamp};
use tokio::sync::Mutex;
use uuid::Uuid;

use rust_be_template::{
    features::accounts::error::AccountError,
    schema::{media_object_cleanup, user_profile_pictures},
    util::{
        image::{
            image_variant::IMAGE_ENCODING_FORMAT,
            map_image_format_to_db_enum::map_image_format_to_str,
        },
        media::{
            cleanup::{PENDING_UPLOAD_GRACE, REASON_ABANDONED_UPLOAD, REASON_PENDING_UPLOAD},
            object_store::ObjectLocation,
            persistence::{PendingMediaObject, PersistedMedia, persist_media_objects},
        },
        s3::AWS_S3_BUCKET_NAME,
    },
};

use crate::support::{
    database::{DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test},
    fixtures::{account_test_context_with_store, seed_account},
    recording_media::{Event, RecordingStore},
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn an_exit_between_upload_and_commit_leaves_rows_that_cleanup_deletes() -> TestResult {
    run_database_test(exit_after_upload_case).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn a_commit_settles_its_rows_and_a_handed_over_upload_cannot_commit() -> TestResult {
    run_database_test(settlement_case).await
}

fn pending_object(key: String) -> PendingMediaObject {
    PendingMediaObject {
        location: ObjectLocation::new(AWS_S3_BUCKET_NAME, key),
        content_type: "image/avif".to_owned(),
        source: "unused-by-recording-store".into(),
    }
}

fn recording_store() -> (Arc<Mutex<Vec<Event>>>, Arc<RecordingStore>) {
    let events = Arc::new(Mutex::new(Vec::new()));
    let store = Arc::new(RecordingStore {
        events: Arc::clone(&events),
        failed_uploads: HashSet::new(),
        failed_deletes: HashSet::new(),
    });
    (events, store)
}

/// A time past the grace period of every row registered so far.
fn after_grace() -> TestResult<Timestamp> {
    Ok(Timestamp::now()
        .checked_add(PENDING_UPLOAD_GRACE)?
        .checked_add(SignedDuration::from_mins(1))?)
}

fn exit_after_upload_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let (events, store) = recording_store();
        let context = account_test_context_with_store(database, store.clone())?;
        let source_id = Uuid::now_v7();
        let keys = [
            format!("images/{source_id}.avif"),
            format!("thumbnails/{source_id}.avif"),
        ];
        let pending = keys.clone().map(pending_object);

        // The commit never comes: the process exits once both objects are stored.
        let write = persist_media_objects(
            store.as_ref(),
            &pending,
            context
                .accounts
                .register_pending_uploads(source_id, &pending),
            |_| std::future::pending::<Result<PersistedMedia<()>, AccountError>>(),
        );
        let mut write = Box::pin(write);
        for _ in 0..200 {
            if tokio::time::timeout(Duration::from_millis(25), &mut write)
                .await
                .is_ok()
            {
                return require(false, "the write finished without its commit");
            }
            let uploads = events
                .lock()
                .await
                .iter()
                .filter(|event| matches!(event, Event::Upload(_)))
                .count();
            if uploads == keys.len() {
                break;
            }
        }
        drop(write);
        require(
            events.lock().await.len() == keys.len(),
            "both objects were not uploaded before the exit",
        )?;

        let mut connection = context.pool.get().await?;
        let rows = media_object_cleanup::table
            .filter(media_object_cleanup::media_object_cleanup_source_id.eq(source_id))
            .select((
                media_object_cleanup::media_object_cleanup_key,
                media_object_cleanup::media_object_cleanup_reason,
            ))
            .load::<(Option<String>, String)>(&mut connection)
            .await?;
        drop(connection);
        let named = rows
            .iter()
            .filter(|(_, reason)| reason == REASON_PENDING_UPLOAD)
            .filter_map(|(key, _)| key.clone())
            .collect::<HashSet<_>>();
        require(
            named == keys.iter().cloned().collect::<HashSet<_>>(),
            "the ledger does not name every uploaded object",
        )?;

        // Within the grace period the rows belong to a write that may still commit.
        let early = context
            .accounts
            .release_abandoned_uploads(Timestamp::now())
            .await?;
        let early_retry = context
            .accounts
            .retry_media_object_cleanup(Timestamp::now())
            .await?;
        require(
            early == 0
                && early_retry.attempted == 0
                && !events
                    .lock()
                    .await
                    .iter()
                    .any(|event| matches!(event, Event::Delete(_))),
            "cleanup touched an upload whose commit may still come",
        )?;

        let released = context
            .accounts
            .release_abandoned_uploads(after_grace()?)
            .await?;
        let retried = context
            .accounts
            .retry_media_object_cleanup(Timestamp::now())
            .await?;
        require(
            released == keys.len() && retried.remote_deleted == keys.len(),
            "cleanup did not delete the abandoned objects",
        )?;
        let deleted = events
            .lock()
            .await
            .iter()
            .filter_map(|event| match event {
                Event::Delete(key) => Some(key.clone()),
                _ => None,
            })
            .collect::<HashSet<_>>();
        require(
            deleted == keys.iter().cloned().collect::<HashSet<_>>(),
            "cleanup deleted other objects than the abandoned ones",
        )?;
        let mut connection = context.pool.get().await?;
        let remaining = media_object_cleanup::table
            .filter(media_object_cleanup::media_object_cleanup_source_id.eq(source_id))
            .count()
            .get_result::<i64>(&mut connection)
            .await?;
        require(remaining == 0, "settled cleanup rows were not removed")
    })
}

fn settlement_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let (_events, store) = recording_store();
        let context = account_test_context_with_store(database, store)?;
        let account = seed_account(&context, "PendingUpload").await?;
        let image_type = map_image_format_to_str(IMAGE_ENCODING_FORMAT).1;

        let committed_id = Uuid::now_v7();
        let committed = [pending_object(format!("images/{committed_id}.avif"))];
        let uploads = context
            .accounts
            .register_pending_uploads(committed_id, &committed)
            .await?;
        let committed_url = committed[0].location.public_s3_url("us-west-1");
        context
            .accounts
            .replace_profile_picture_metadata(account.user_id, image_type, &committed_url, &uploads)
            .await?;

        let late_id = Uuid::now_v7();
        let late = [pending_object(format!("images/{late_id}.avif"))];
        let late_uploads = context
            .accounts
            .register_pending_uploads(late_id, &late)
            .await?;
        let released = context
            .accounts
            .release_abandoned_uploads(after_grace()?)
            .await?;
        let late_url = late[0].location.public_s3_url("us-west-1");
        let refused = context
            .accounts
            .replace_profile_picture_metadata(account.user_id, image_type, &late_url, &late_uploads)
            .await;
        require(released == 1, "only the late upload was pending")?;
        require(
            refused.is_err(),
            "metadata committed for an upload handed to cleanup",
        )?;

        let mut connection = context.pool.get().await?;
        let ledger = media_object_cleanup::table
            .filter(
                media_object_cleanup::media_object_cleanup_source_id
                    .eq_any([committed_id, late_id]),
            )
            .select((
                media_object_cleanup::media_object_cleanup_source_id,
                media_object_cleanup::media_object_cleanup_reason,
            ))
            .load::<(Uuid, String)>(&mut connection)
            .await?;
        let links = user_profile_pictures::table
            .filter(user_profile_pictures::user_id.eq(account.user_id))
            .select(user_profile_pictures::user_profile_picture_link)
            .load::<Option<String>>(&mut connection)
            .await?;
        require(
            ledger == vec![(late_id, REASON_ABANDONED_UPLOAD.to_owned())],
            "the committed upload kept its row or the late one lost it",
        )?;
        require(
            links.contains(&Some(committed_url)) && !links.contains(&Some(late_url)),
            "the profile pictures do not match the committed upload",
        )
    })
}
