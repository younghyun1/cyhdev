//! Cached `fastfetch` output for the public statistics page.
//!
//! The cache is one of three states: nothing fetched yet, a value with its fetch
//! time, or a failed attempt with its time and the last value that worked. A value
//! or a failure is kept for [`UPDATE_INTERVAL`], so a missing or hanging binary is
//! tried once a minute instead of once per request, and visitors keep seeing the
//! last good output while it fails.

use std::{
    future::Future,
    process::Stdio,
    sync::Arc,
    time::{Duration, Instant},
};

use ansi_to_html::convert;
use serde::{Serialize, Serializer};
use tokio::{
    process::Command,
    sync::{Mutex, RwLock},
};

use crate::errors::code_error::CodeError;

pub const FASTFETCH_CACHE_MAX_BYTES: usize = 256 * 1024;
const UPDATE_INTERVAL: Duration = Duration::from_secs(60);
/// The output is public, so the child gets a hard deadline and is killed if it overruns.
const FASTFETCH_TIMEOUT: Duration = Duration::from_secs(5);
/// Modules shown on the public statistics page. An explicit `--structure` replaces both
/// fastfetch's default list and any module list in a config file, so host identifiers
/// never run: `Title` (`user@hostname`), `LocalIp`, `PublicIp`, `Users` (login
/// sources), `DNS`, `Wifi`, and desktop-session modules are deliberately absent.
pub const FASTFETCH_PUBLIC_MODULES: &str =
    "OS:Host:Kernel:Uptime:Packages:Shell:CPU:GPU:Memory:Swap:Disk:Locale:Break:Colors";

/// Rendered output shared between the cache and every response that carries it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FastfetchHtml(Arc<str>);

impl FastfetchHtml {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl Serialize for FastfetchHtml {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// Source of the raw terminal output; replaced by a script in tests.
pub trait FastfetchRunner: Send + Sync {
    fn run(&self) -> impl Future<Output = Result<Vec<u8>, CodeError>> + Send;
}

/// Runs the installed `fastfetch` binary with the public module list.
pub struct SystemFastfetch;

impl FastfetchRunner for SystemFastfetch {
    async fn run(&self) -> Result<Vec<u8>, CodeError> {
        let child = Command::new("fastfetch")
            .args(fastfetch_arguments())
            .env("TERM", "xterm-256color")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .output();
        // Dropping the timed-out future drops the child, which kill_on_drop terminates.
        match tokio::time::timeout(FASTFETCH_TIMEOUT, child).await {
            Ok(Ok(output)) => Ok(output.stdout),
            Ok(Err(error)) => {
                tracing::error!(error = %error, "Failed to run fastfetch");
                Err(CodeError::COULD_NOT_RUN_FASTFETCH)
            }
            Err(_) => {
                tracing::error!(
                    timeout_ms = FASTFETCH_TIMEOUT.as_millis(),
                    "fastfetch timed out and was killed"
                );
                Err(CodeError::COULD_NOT_RUN_FASTFETCH)
            }
        }
    }
}

enum FastfetchState {
    Empty,
    Ready {
        html: FastfetchHtml,
        fetched_at: Instant,
    },
    Failed {
        at: Instant,
        last_good: Option<FastfetchHtml>,
    },
}

impl FastfetchState {
    /// The answer to give at `now` without running the command, if there is one.
    fn settled(&self, now: Instant) -> Option<Result<FastfetchHtml, CodeError>> {
        match self {
            Self::Ready { html, fetched_at } if is_recent(*fetched_at, now) => {
                Some(Ok(html.clone()))
            }
            Self::Failed { at, last_good } if is_recent(*at, now) => Some(match last_good {
                Some(html) => Ok(html.clone()),
                None => Err(CodeError::COULD_NOT_RUN_FASTFETCH),
            }),
            Self::Empty | Self::Ready { .. } | Self::Failed { .. } => None,
        }
    }

    /// The newest output that rendered, kept across failed attempts.
    fn last_good(&self) -> Option<FastfetchHtml> {
        match self {
            Self::Ready { html, .. } => Some(html.clone()),
            Self::Failed { last_good, .. } => last_good.clone(),
            Self::Empty => None,
        }
    }
}

fn is_recent(at: Instant, now: Instant) -> bool {
    now.saturating_duration_since(at) <= UPDATE_INTERVAL
}

pub struct FastFetchCache<R = SystemFastfetch> {
    state: RwLock<FastfetchState>,
    /// Serializes attempts so concurrent requests start one child, not one each.
    update_gate: Mutex<()>,
    runner: R,
}

impl FastFetchCache {
    pub fn new() -> Self {
        Self::with_runner(SystemFastfetch)
    }
}

impl Default for FastFetchCache {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: FastfetchRunner> FastFetchCache<R> {
    pub(crate) fn with_runner(runner: R) -> Self {
        Self {
            state: RwLock::new(FastfetchState::Empty),
            update_gate: Mutex::new(()),
            runner,
        }
    }

    pub async fn initialize(&self) {
        if let Err(error) = self.value().await {
            tracing::error!(error = ?error, "Initial fastfetch population failed");
        }
    }

    pub async fn value(&self) -> Result<FastfetchHtml, CodeError> {
        self.value_at(Instant::now()).await
    }

    pub(crate) async fn value_at(&self, now: Instant) -> Result<FastfetchHtml, CodeError> {
        if let Some(settled) = self.state.read().await.settled(now) {
            return settled;
        }
        let _update = self.update_gate.lock().await;
        // Another request may have finished the attempt while this one waited.
        if let Some(settled) = self.state.read().await.settled(now) {
            return settled;
        }
        let attempt = match self.runner.run().await {
            Ok(raw) => render(&raw),
            Err(error) => Err(error),
        };
        let mut state = self.state.write().await;
        match attempt {
            Ok(html) => {
                *state = FastfetchState::Ready {
                    html: html.clone(),
                    fetched_at: now,
                };
                Ok(html)
            }
            Err(error) => {
                let last_good = state.last_good();
                *state = FastfetchState::Failed {
                    at: now,
                    last_good: last_good.clone(),
                };
                match last_good {
                    Some(html) => Ok(html),
                    None => Err(error),
                }
            }
        }
    }
}

/// Converts terminal output to HTML and caps it on a character boundary.
fn render(raw: &[u8]) -> Result<FastfetchHtml, CodeError> {
    let ansi = String::from_utf8_lossy(raw);
    let mut html = match convert(&ansi) {
        Ok(html) => html,
        Err(error) => {
            tracing::error!(error = %error, "Failed to convert fastfetch output");
            return Err(CodeError::COULD_NOT_RUN_FASTFETCH);
        }
    };
    if html.len() > FASTFETCH_CACHE_MAX_BYTES {
        let original_bytes = html.len();
        let mut boundary = FASTFETCH_CACHE_MAX_BYTES;
        while !html.is_char_boundary(boundary) {
            boundary = boundary.saturating_sub(1);
        }
        html.truncate(boundary);
        tracing::warn!(
            original_bytes,
            cached_bytes = html.len(),
            "Truncated fastfetch output"
        );
    }
    Ok(FastfetchHtml(Arc::from(html)))
}

fn fastfetch_arguments() -> [&'static str; 6] {
    [
        "--pipe",
        "false",
        "--logo-position",
        "top",
        "--structure",
        FASTFETCH_PUBLIC_MODULES,
    ]
}

#[cfg(test)]
#[path = "fastfetch_tests.rs"]
mod tests;
