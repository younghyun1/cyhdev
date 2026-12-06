//! Reference-data validation for the country, language, and subdivision an account stores.

use diesel::{ExpressionMethods, QueryDsl, dsl::exists};
use diesel_async::{AsyncPgConnection, RunQueryDsl};

use crate::{
    features::accounts::error::AccountError,
    schema::{iso_country, iso_country_subdivision, iso_language},
};

/// Rejects geography that the `users` foreign keys alone would store.
///
/// The foreign keys accept any `iso_country` row, including entries that are not
/// countries, and any subdivision whatever its country. This requires a real country, a
/// known language, and a subdivision of that same country.
///
/// It runs before the write, inside the caller's transaction. PostgreSQL raises a unique
/// violation while inserting but checks foreign keys only at the end of the statement, so
/// leaving a bad code to the constraints would make a signup for a registered email fail
/// differently from one for a new email, and would turn bad input into a server error.
pub(super) async fn ensure_account_geography(
    connection: &mut AsyncPgConnection,
    country: i32,
    language: i32,
    subdivision: Option<i32>,
) -> Result<(), AccountError> {
    // The statement binds a subdivision either way. No row has this identifier, and the
    // probe's answer is ignored when the account names no subdivision.
    let subdivision_id = subdivision.unwrap_or(i32::MIN);
    let (country_exists, language_exists, subdivision_exists) = diesel::select((
        exists(
            iso_country::table
                .filter(iso_country::country_code.eq(country))
                .filter(iso_country::is_country.eq(true)),
        ),
        exists(iso_language::table.filter(iso_language::language_code.eq(language))),
        exists(
            iso_country_subdivision::table
                .filter(iso_country_subdivision::subdivision_id.eq(subdivision_id))
                .filter(iso_country_subdivision::country_code.eq(country)),
        ),
    ))
    .get_result::<(bool, bool, bool)>(connection)
    .await?;
    if country_exists && language_exists && (subdivision.is_none() || subdivision_exists) {
        Ok(())
    } else {
        Err(AccountError::InvalidAccountGeography)
    }
}
