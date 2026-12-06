//! PostgreSQL coverage for WebAssembly module writes: creation, text-only
//! edits, bundle replacement, and metadata bounds.

use std::{
    io::{Cursor, Read},
    sync::Arc,
};

use axum::{
    body::Body,
    extract::{FromRequest, Multipart},
    http::{Request, header::CONTENT_TYPE},
};
use diesel::QueryDsl;
use diesel_async::{AsyncPgConnection, RunQueryDsl, pooled_connection::bb8::Pool};
use uuid::Uuid;

use rust_be_template::{
    features::wasm::{
        domain::{bundle::ServedWasm, entity_tag::IfNoneMatch},
        error::WasmError,
        repository::wasm_repository::WasmRepository,
        service::{
            asset_inputs::{StagedBundleUpload, StagedWasmAssets},
            cache::WasmModuleCache,
            wasm_service::WasmService,
        },
    },
    schema::wasm_module,
    util::media::staged_upload::{StagedUpload, stage_file_field},
};

use crate::support::{
    content::verified_account,
    database::{DatabaseTestFuture, TestDatabase, TestResult, require, run_database_test},
    fixtures::{account_test_context, test_media_object_store},
};

#[tokio::test]
#[ignore = "requires explicit TEST_DATABASE_URL and PostgreSQL 18"]
async fn module_writes_store_the_bundle_once_and_keep_it_across_text_edits() -> TestResult {
    run_database_test(module_write_case).await
}

/// Stages one file part the way the HTTP parser does.
async fn staged_part(
    file_name: &str,
    content_type: &str,
    bytes: &[u8],
) -> TestResult<StagedUpload> {
    const BOUNDARY: &str = "wasm-module-test-boundary";
    let mut body = format!(
        "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"part\"; \
         filename=\"{file_name}\"\r\nContent-Type: {content_type}\r\n\r\n"
    )
    .into_bytes();
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{BOUNDARY}--\r\n").as_bytes());
    let request = Request::builder()
        .header(
            CONTENT_TYPE,
            format!("multipart/form-data; boundary={BOUNDARY}"),
        )
        .body(Body::from(body))?;
    let mut multipart = Multipart::from_request(request, &())
        .await
        .map_err(|rejection| rejection.to_string())?;
    let field = multipart
        .next_field()
        .await?
        .ok_or("multipart request held no part")?;
    Ok(stage_file_field(field, 1024 * 1024).await?)
}

/// The stored bundle of a module, decompressed.
async fn stored_bundle(pool: &Pool<AsyncPgConnection>, module_id: Uuid) -> TestResult<Vec<u8>> {
    let mut connection = pool.get().await?;
    let stored = wasm_module::table
        .find(module_id)
        .select(wasm_module::wasm_module_bundle_gz)
        .first::<Vec<u8>>(&mut connection)
        .await?;
    let mut bundle = Vec::new();
    flate2::read::GzDecoder::new(stored.as_slice()).read_to_end(&mut bundle)?;
    Ok(bundle)
}

async fn served_etag(service: &WasmService, module_id: Uuid) -> TestResult<String> {
    match service
        .served_bundle(module_id, true, &IfNoneMatch::Absent)
        .await?
    {
        Some(ServedWasm::Body(bundle)) => Ok(bundle.etag),
        _ => Err("the module bundle was not served".into()),
    }
}

fn module_write_case(database: &TestDatabase) -> DatabaseTestFuture<'_> {
    Box::pin(async move {
        let context = account_test_context(database)?;
        let owner = verified_account(&context, "WasmWriteOwner", true).await?;
        let service = WasmService::new(
            Arc::new(WasmRepository::new(context.pool.clone())),
            WasmModuleCache::default(),
            test_media_object_store(),
            "us-west-1",
            Arc::clone(&context.accounts),
        );
        let first_bundle = b"\0asm\x01\0\0\0first".as_slice();
        let mut thumbnail = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([20, 90, 160]))
            .write_to(&mut thumbnail, image::ImageFormat::Png)?;

        let created = service
            .create_module(
                owner.user_id,
                StagedWasmAssets {
                    bundle: Some(StagedBundleUpload {
                        source: staged_part("demo.wasm", "application/wasm", first_bundle).await?,
                    }),
                    thumbnail: Some(
                        staged_part("demo.png", "image/png", thumbnail.get_ref()).await?,
                    ),
                    title: Some("First title".to_owned()),
                    description: Some("First description".to_owned()),
                },
            )
            .await?;
        let module_id = created.wasm_module_id;
        require(
            created.wasm_module_title == "First title"
                && stored_bundle(&context.pool, module_id).await? == first_bundle,
            "the created module did not store its metadata and bundle",
        )?;
        let first_etag = served_etag(&service, module_id).await?;

        // A text-only edit must not touch the stored bundle or its validator.
        let renamed = service
            .update_assets(
                owner.user_id,
                module_id,
                StagedWasmAssets {
                    bundle: None,
                    thumbnail: None,
                    title: Some("Second title".to_owned()),
                    description: Some("  ".to_owned()),
                },
            )
            .await?;
        require(
            renamed.wasm_module_title == "Second title"
                && renamed.wasm_module_description == "First description"
                && renamed.wasm_module_thumbnail_link == created.wasm_module_thumbnail_link
                && stored_bundle(&context.pool, module_id).await? == first_bundle
                && served_etag(&service, module_id).await? == first_etag,
            "a text-only edit changed the stored bundle, its ETag, or an unsent field",
        )?;

        let second_bundle = b"\0asm\x01\0\0\0second".as_slice();
        service
            .update_assets(
                owner.user_id,
                module_id,
                StagedWasmAssets {
                    bundle: Some(StagedBundleUpload {
                        source: staged_part("demo.wasm", "application/wasm", second_bundle).await?,
                    }),
                    thumbnail: None,
                    title: None,
                    description: None,
                },
            )
            .await?;
        require(
            stored_bundle(&context.pool, module_id).await? == second_bundle
                && served_etag(&service, module_id).await? != first_etag,
            "a replaced bundle was not stored or kept serving the previous bytes",
        )?;

        let blanked = service
            .update_metadata(owner.user_id, module_id, Some(String::new()), None)
            .await;
        let oversized = service
            .update_metadata(
                owner.user_id,
                module_id,
                None,
                Some("d".repeat(64 * 1024 + 1)),
            )
            .await;
        require(
            matches!(blanked, Err(WasmError::InvalidMetadata(_)))
                && matches!(oversized, Err(WasmError::InvalidMetadata(_))),
            "a blank title or an oversized description was stored",
        )?;
        let edited = service
            .update_metadata(
                owner.user_id,
                module_id,
                None,
                Some("Second description".to_owned()),
            )
            .await?;
        require(
            edited.wasm_module_title == "Second title"
                && edited.wasm_module_description == "Second description",
            "a metadata edit did not keep the field it left out",
        )
    })
}
