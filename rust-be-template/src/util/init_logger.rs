//! Process-wide tracing setup: a pretty console layer and a JSON file layer.
//!
//! The file layer records DEBUG only for this crate. Dependencies stay at INFO because
//! their DEBUG events carry secrets and bulk data: the SMTP client logs every line it
//! writes (the `AUTH` credential and whole messages, including reset and verification
//! links), the PostgreSQL client logs each statement's bind values, and the HTTP/2
//! codec logs every frame. The `log` bridge asks the same filter per target, so a
//! dependency also skips formatting those events instead of only discarding them.

use tracing::{Level, Subscriber, level_filters::LevelFilter};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_subscriber::{
    Layer, filter::Targets, fmt::MakeWriter, layer::SubscriberExt, util::SubscriberInitExt,
};

use crate::LOGS_DIR;

/// Target prefix of the library and of the server binary, which share one crate name.
/// The filter matches by prefix, so every module of both is covered.
const APPLICATION_TARGET: &str = "rust_be_template";

/// Levels admitted to the log file: application DEBUG, everything else INFO.
///
/// Add an explicit `with_target` line here when a diagnosis needs one dependency's
/// DEBUG output, and remove it afterwards.
pub fn file_log_targets() -> Targets {
    Targets::new()
        .with_default(Level::INFO)
        .with_target(APPLICATION_TARGET, Level::DEBUG)
}

/// The console and file layers over one registry; `file_writer` receives JSON lines.
fn layered_subscriber<W>(file_writer: W) -> impl Subscriber + Send + Sync
where
    W: for<'writer> MakeWriter<'writer> + Send + Sync + 'static,
{
    let console_layer = tracing_subscriber::fmt::layer()
        .with_ansi(true)
        .with_target(true)
        .pretty()
        .with_filter(LevelFilter::INFO);
    let file_layer = tracing_subscriber::fmt::layer()
        .with_target(true)
        .json()
        .with_writer(file_writer)
        .with_filter(file_log_targets());
    tracing_subscriber::registry()
        .with(console_layer)
        .with(file_layer)
}

/// Installs the global subscriber and returns the guard that flushes the file writer.
///
/// Keep the guard alive until the process is about to exit; dropping it flushes the
/// queued lines and stops the writer thread.
pub fn init_tracing(app_name_version: &str) -> anyhow::Result<WorkerGuard> {
    let file_appender =
        tracing_appender::rolling::daily(format!("{LOGS_DIR}{app_name_version}"), app_name_version);
    let (file_writer, guard) = tracing_appender::non_blocking(file_appender);
    match layered_subscriber(file_writer).try_init() {
        Ok(()) => Ok(guard),
        Err(error) => Err(anyhow::anyhow!(
            "Failed to install the tracing subscriber: {error}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::{Arc, Mutex},
    };

    use tracing::Level;
    use tracing_subscriber::fmt::MakeWriter;

    use super::{file_log_targets, layered_subscriber};

    /// Collects what the file layer writes.
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);

    impl Captured {
        fn text(&self) -> String {
            match self.0.lock() {
                Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                Err(poisoned) => String::from_utf8_lossy(&poisoned.into_inner()).into_owned(),
            }
        }
    }

    impl io::Write for Captured {
        fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
            match self.0.lock() {
                Ok(mut bytes) => bytes.extend_from_slice(buffer),
                Err(poisoned) => poisoned.into_inner().extend_from_slice(buffer),
            }
            Ok(buffer.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'writer> MakeWriter<'writer> for Captured {
        type Writer = Self;

        fn make_writer(&'writer self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn dependency_debug_events_never_reach_the_log_file() {
        let targets = file_log_targets();
        for dependency in [
            "lettre::transport::smtp::client::async_connection",
            "tokio_postgres::query",
            "h2::codec::framed_write",
            "h2::codec::framed_read",
            "hyper::proto::h1::io",
            // Workspace crates other than the backend are dependencies for this purpose.
            "kcna_archive_core::search",
        ] {
            assert!(
                !targets.would_enable(dependency, &Level::DEBUG),
                "{dependency} DEBUG must stay out of the file"
            );
            assert!(targets.would_enable(dependency, &Level::INFO));
        }
    }

    #[test]
    fn application_debug_events_reach_the_log_file() {
        let targets = file_log_targets();
        for target in [
            "rust_be_template",
            "rust_be_template::routers::middleware::logging",
            "rust_be_template::jobs::job_funcs::periodic",
        ] {
            assert!(targets.would_enable(target, &Level::DEBUG));
            assert!(!targets.would_enable(target, &Level::TRACE));
        }
    }

    #[test]
    fn the_installed_layers_write_application_detail_and_drop_dependency_detail() {
        let captured = Captured::default();
        tracing::subscriber::with_default(layered_subscriber(captured.clone()), || {
            // What a dependency asks before formatting its statement or frame.
            assert!(!tracing::enabled!(target: "tokio_postgres::query", Level::DEBUG));
            assert!(tracing::enabled!(target: "rust_be_template::jobs", Level::DEBUG));
            tracing::debug!(
                target: "lettre::transport::smtp::client::async_connection",
                "Wrote: AUTH PLAIN c2VjcmV0"
            );
            tracing::debug!(
                target: "tokio_postgres::query",
                "executing statement s1 with parameters: [\"person@example.test\"]"
            );
            tracing::debug!(
                target: "rust_be_template::routers::middleware::logging",
                "application detail"
            );
        });
        let written = captured.text();
        assert!(written.contains("application detail"), "{written}");
        assert!(!written.contains("AUTH PLAIN"), "{written}");
        assert!(!written.contains("executing statement"), "{written}");
    }
}
