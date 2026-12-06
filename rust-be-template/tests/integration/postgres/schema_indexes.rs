//! PostgreSQL evidence that no index repeats another on its table and that every
//! foreign key without a supporting index is a reviewed exception.

use diesel::{QueryableByName, sql_query};
use diesel_async::RunQueryDsl;

use crate::support::database::{
    DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test,
};

/// Indexes whose key columns, operator classes, and ordering are the leading
/// part, or the whole, of another complete index on the same table. Such an
/// index serves no lookup the other cannot and doubles the write. A unique
/// index is never reported, because uniqueness is a constraint as well as an
/// access path; partial and expression indexes are left to review.
const REDUNDANT_INDEXES: &str = "\
     SELECT a.indrelid::regclass::text || '.' || a.indexrelid::regclass::text AS name \
     FROM pg_index a \
     JOIN pg_class t ON t.oid = a.indrelid \
     JOIN pg_namespace n ON n.oid = t.relnamespace \
     WHERE n.nspname = 'public' \
     AND NOT a.indisunique AND a.indpred IS NULL AND a.indexprs IS NULL \
     AND EXISTS ( \
     SELECT 1 FROM pg_index b \
     WHERE b.indrelid = a.indrelid AND b.indexrelid <> a.indexrelid \
     AND b.indpred IS NULL AND b.indexprs IS NULL \
     AND b.indnkeyatts >= a.indnkeyatts \
     AND (b.indnkeyatts > a.indnkeyatts OR b.indisunique OR b.indexrelid < a.indexrelid) \
     AND (b.indkey::int2[])[0:a.indnkeyatts - 1] = (a.indkey::int2[])[0:a.indnkeyatts - 1] \
     AND (b.indclass::oid[])[0:a.indnkeyatts - 1] = (a.indclass::oid[])[0:a.indnkeyatts - 1] \
     AND (b.indoption::int2[])[0:a.indnkeyatts - 1] = (a.indoption::int2[])[0:a.indnkeyatts - 1] \
     ) \
     ORDER BY 1";

/// Foreign keys whose first column leads no index on the referencing table, so
/// a delete or key update of the parent row scans the child table. A partial
/// index counts only when its predicate is that the column is set, which every
/// referential check implies.
const UNSUPPORTED_FOREIGN_KEYS: &str = "\
     SELECT c.conrelid::regclass::text || '.' || c.conname AS name \
     FROM pg_constraint c \
     JOIN pg_namespace n ON n.oid = c.connamespace \
     WHERE c.contype = 'f' AND n.nspname = 'public' \
     AND NOT EXISTS ( \
     SELECT 1 FROM pg_index i \
     WHERE i.indrelid = c.conrelid \
     AND i.indkey[0] = c.conkey[1] \
     AND ( \
     i.indpred IS NULL \
     OR pg_get_expr(i.indpred, i.indrelid) = '(' || ( \
     SELECT a.attname FROM pg_attribute a \
     WHERE a.attrelid = c.conrelid AND a.attnum = c.conkey[1] \
     ) || ' IS NOT NULL)' \
     ) \
     ) \
     ORDER BY 1";

/// Foreign keys deliberately left without a supporting index, each with the
/// reason the parent-side scan cannot happen. A new entry needs the same kind
/// of reason; otherwise give the key an index.
const REVIEWED_UNSUPPORTED_FOREIGN_KEYS: &[(&str, &str)] = &[(
    "post_tags.fk_post_tags_tag",
    "tags are never deleted or re-keyed, and every read starts from the post",
)];

#[derive(QueryableByName)]
struct NameRow {
    #[diesel(sql_type = diesel::sql_types::Text)]
    name: String,
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicit safe TEST_DATABASE_URL and PostgreSQL 18"]
async fn indexes_do_not_repeat_and_foreign_keys_are_supported() -> TestResult {
    run_database_test(index_review_case).await
}

fn index_review_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let pool = database.pool()?;
        let mut connection = pool.get().await?;

        let redundant = sql_query(REDUNDANT_INDEXES)
            .load::<NameRow>(&mut connection)
            .await?;
        let redundant = names(redundant);
        if !redundant.is_empty() {
            eprintln!("indexes repeating another index: {redundant:?}");
        }
        require(
            redundant.is_empty(),
            "an index repeats the leading columns of another index on its table",
        )?;

        let unsupported = sql_query(UNSUPPORTED_FOREIGN_KEYS)
            .load::<NameRow>(&mut connection)
            .await?;
        let unsupported = names(unsupported);
        let reviewed = REVIEWED_UNSUPPORTED_FOREIGN_KEYS
            .iter()
            .map(|(name, _reason)| (*name).to_owned())
            .collect::<Vec<_>>();
        if unsupported != reviewed {
            eprintln!(
                "foreign keys without a leading index: {unsupported:?}; reviewed: {reviewed:?}"
            );
        }
        require(
            unsupported == reviewed,
            "foreign keys without a supporting index differ from the reviewed list",
        )?;
        Ok(())
    })
}

/// Names in the order the catalog query returned them, which is sorted.
fn names(rows: Vec<NameRow>) -> Vec<String> {
    rows.into_iter().map(|row| row.name).collect()
}
