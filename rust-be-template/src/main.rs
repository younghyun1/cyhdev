use mimalloc::MiMalloc;
use rust_be_template::{
    init::{
        runtime::{BLOCKING_EXIT_GRACE, run_to_completion},
        server_init::server_init_proc,
    },
    util::init_logger::init_tracing,
};
use tracing::{error, info};

#[global_allocator]
static GLOBAL: MiMalloc = MiMalloc;

fn main() -> anyhow::Result<()> {
    let start = tokio::time::Instant::now();
    if std::env::var("IS_AWS_ECS").is_err() {
        dotenvy::dotenv().map_err(|e| anyhow::anyhow!("Failed to load .env: {}", e))?;
    }

    // TODO: replace with a more refined build.rs constant
    let app_name_version = std::env::var("APP_NAME_VERSION")
        .map_err(|e| anyhow::anyhow!("Failed to get APP_NAME_VERSION: {}", e))?;

    // Declared before the runtime so it is dropped after the runtime has stopped;
    // the last shutdown lines are flushed to the file on every exit path below.
    let _log_guard = init_tracing(&app_name_version)?;

    match rustls::crypto::aws_lc_rs::default_provider().install_default() {
        Ok(()) => {}
        Err(e) => {
            error!(error = ?e, "Failed to install rustls crypto provider");
            return Err(anyhow::anyhow!("Failed to install rustls crypto provider"));
        }
    }

    info!(event = "server_init_start", "Initializing server");

    // The server runs in a spawned task: listening from the thread that called
    // `block_on` adds a hand-off to every accepted connection.
    let outcome = run_to_completion(
        async move { tokio::spawn(server_init_proc(start)).await },
        BLOCKING_EXIT_GRACE,
    );

    match outcome {
        Ok(Ok(Ok(()))) => Ok(()),
        Ok(Ok(Err(e))) => {
            error!(error = ?e, "Server initialization failed");
            Err(e)
        }
        Ok(Err(e)) => {
            error!(error = ?e, "Server task join failed");
            Err(anyhow::anyhow!("Server task join error: {e}"))
        }
        Err(e) => {
            error!(error = %e, "Failed to start the async runtime");
            Err(anyhow::anyhow!("Failed to start the async runtime: {e}"))
        }
    }
}
