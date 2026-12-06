use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use super::{
    FASTFETCH_CACHE_MAX_BYTES, FASTFETCH_PUBLIC_MODULES, FastFetchCache, FastfetchRunner,
    UPDATE_INTERVAL, fastfetch_arguments, render,
};
use crate::errors::code_error::CodeError;

/// Replays scripted outcomes and counts how often the command was started.
struct ScriptedRunner {
    outcomes: Mutex<VecDeque<Result<&'static str, CodeError>>>,
    runs: Arc<AtomicUsize>,
}

impl FastfetchRunner for ScriptedRunner {
    async fn run(&self) -> Result<Vec<u8>, CodeError> {
        self.runs.fetch_add(1, Ordering::AcqRel);
        let next = match self.outcomes.lock() {
            Ok(mut outcomes) => outcomes.pop_front(),
            Err(_) => None,
        };
        match next {
            Some(Ok(output)) => Ok(output.as_bytes().to_vec()),
            Some(Err(error)) => Err(error),
            None => Err(CodeError::COULD_NOT_RUN_FASTFETCH),
        }
    }
}

fn cache(
    outcomes: impl IntoIterator<Item = Result<&'static str, CodeError>>,
) -> (FastFetchCache<ScriptedRunner>, Arc<AtomicUsize>) {
    let runs = Arc::new(AtomicUsize::new(0));
    let runner = ScriptedRunner {
        outcomes: Mutex::new(outcomes.into_iter().collect()),
        runs: Arc::clone(&runs),
    };
    (FastFetchCache::with_runner(runner), runs)
}

const FAILURE: Result<&'static str, CodeError> = Err(CodeError::COULD_NOT_RUN_FASTFETCH);
const WITHIN_INTERVAL: Duration = Duration::from_secs(30);
const PAST_INTERVAL: Duration = Duration::from_secs(61);

#[tokio::test]
async fn a_failed_attempt_is_not_repeated_within_the_interval() {
    let (cache, runs) = cache([FAILURE, Ok("recovered")]);
    let start = Instant::now();

    assert!(cache.value_at(start).await.is_err());
    assert!(cache.value_at(start + WITHIN_INTERVAL).await.is_err());
    assert!(cache.value_at(start + UPDATE_INTERVAL).await.is_err());
    assert_eq!(runs.load(Ordering::Acquire), 1);

    let recovered = cache.value_at(start + PAST_INTERVAL).await;
    assert_eq!(
        recovered.as_ref().map(|html| html.as_str()).ok(),
        Some("recovered")
    );
    assert_eq!(runs.load(Ordering::Acquire), 2);
}

#[tokio::test]
async fn the_last_good_value_is_served_while_attempts_fail() {
    let (cache, runs) = cache([Ok("first"), FAILURE, FAILURE, Ok("second")]);
    let start = Instant::now();

    let first = cache.value_at(start).await.ok();
    assert_eq!(first.as_ref().map(|html| html.as_str()), Some("first"));
    // Fresh: served from memory without another run.
    assert_eq!(cache.value_at(start + WITHIN_INTERVAL).await.ok(), first);
    assert_eq!(runs.load(Ordering::Acquire), 1);

    // Stale and the command now fails: the old value is still the answer.
    let failed_at = start + PAST_INTERVAL;
    assert_eq!(cache.value_at(failed_at).await.ok(), first);
    assert_eq!(
        cache.value_at(failed_at + WITHIN_INTERVAL).await.ok(),
        first
    );
    assert_eq!(runs.load(Ordering::Acquire), 2);

    // A second failure keeps the value from two attempts ago.
    let failed_again_at = failed_at + PAST_INTERVAL;
    assert_eq!(cache.value_at(failed_again_at).await.ok(), first);
    assert_eq!(runs.load(Ordering::Acquire), 3);

    let second = cache.value_at(failed_again_at + PAST_INTERVAL).await.ok();
    assert_eq!(second.as_ref().map(|html| html.as_str()), Some("second"));
    assert_eq!(runs.load(Ordering::Acquire), 4);
}

#[tokio::test]
async fn concurrent_requests_share_one_attempt() {
    let (cache, runs) = cache([Ok("shared")]);
    let now = Instant::now();
    let (left, right) = tokio::join!(cache.value_at(now), cache.value_at(now));
    assert_eq!(left.as_ref().map(|html| html.as_str()).ok(), Some("shared"));
    assert_eq!(left.ok(), right.ok());
    assert_eq!(runs.load(Ordering::Acquire), 1);
}

#[test]
fn oversized_output_is_cut_on_a_character_boundary() {
    // Three-byte characters, so the byte cap falls inside one of them.
    let raw = "한".repeat(FASTFETCH_CACHE_MAX_BYTES / 3 + 10);
    let rendered = render(raw.as_bytes()).ok();
    let html = rendered.as_ref().map(|html| html.as_str());
    assert!(html.is_some_and(|html| {
        html.len() <= FASTFETCH_CACHE_MAX_BYTES
            && html.len() > FASTFETCH_CACHE_MAX_BYTES - 3
            && html.ends_with('한')
    }));
}

#[test]
fn public_structure_excludes_host_identifying_modules() {
    let modules = FASTFETCH_PUBLIC_MODULES.split(':').collect::<Vec<_>>();
    for identifying in [
        "Title",
        "LocalIp",
        "PublicIp",
        "Users",
        "DNS",
        "Wifi",
        "Terminal",
        "Separator",
    ] {
        assert!(!modules.contains(&identifying), "{identifying}");
    }
    let arguments = fastfetch_arguments();
    assert!(
        arguments
            .windows(2)
            .any(|pair| pair == ["--structure", FASTFETCH_PUBLIC_MODULES])
    );
}
