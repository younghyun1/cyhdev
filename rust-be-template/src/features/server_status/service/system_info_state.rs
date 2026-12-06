//! Latest host sample, published to the host-statistics sockets.
//!
//! Only the newest sample is ever read, so it lives in a `watch` channel instead of a
//! history. Each connected socket holds a receiver; with none connected the job
//! skips sampling altogether. CPU usage is the busy share of the ticks elapsed
//! between two consecutive samples, so it describes the whole second. The first
//! reading after start or an idle period only sets that baseline and publishes
//! nothing, so the channel never offers a socket a figure that was not measured
//! while someone was watching.

use tokio::sync::{Mutex, watch};

use crate::features::server_status::{
    domain::system_info::SystemInfo,
    repository::platform::{CpuTicks, cpu_ticks, cpu_usage_between, memory_usage, total_memory},
};

pub struct SystemInfoState {
    latest: watch::Sender<SystemInfo>,
    /// Tick counters of the previous sample; `None` right after an idle period.
    previous_ticks: Mutex<Option<CpuTicks>>,
    total_memory: u64,
}

impl Default for SystemInfoState {
    fn default() -> Self {
        Self::new()
    }
}

impl SystemInfoState {
    pub fn new() -> Self {
        let (latest, _) = watch::channel(SystemInfo {
            cpu_usage: 0.0,
            memory_usage: 0,
        });
        Self {
            latest,
            previous_ticks: Mutex::new(None),
            total_memory: total_memory(),
        }
    }

    /// Takes one sample when at least one subscriber is connected.
    pub async fn update(&self) {
        let mut previous_ticks = self.previous_ticks.lock().await;
        if self.latest.receiver_count() == 0 {
            // Forget the baseline: the next sample must not average over the idle gap.
            *previous_ticks = None;
            return;
        }
        // Both readings are short file reads; one blocking task covers them.
        let reading = tokio::task::spawn_blocking(|| (cpu_ticks(), memory_usage())).await;
        let (ticks, memory_usage) = match reading {
            Ok(reading) => reading,
            Err(error) => {
                tracing::error!(error = %error, "Host sampling task failed");
                return;
            }
        };
        let cpu_usage = match (*previous_ticks, ticks) {
            (Some(previous), Some(current)) => cpu_usage_between(previous, current),
            // First reading after start or an idle period: publishing now would
            // repeat the seed value or the figure from before the gap.
            (None, Some(_)) => {
                *previous_ticks = ticks;
                return;
            }
            // Unreadable counters: memory still updates, CPU keeps its last figure.
            (_, None) => self.latest.borrow().cpu_usage,
        };
        *previous_ticks = ticks;
        self.latest.send_replace(SystemInfo {
            cpu_usage,
            memory_usage,
        });
    }

    /// A receiver for one consumer; sampling runs while any receiver is alive.
    pub fn subscribe(&self) -> watch::Receiver<SystemInfo> {
        self.latest.subscribe()
    }

    pub const fn total_memory(&self) -> u64 {
        self.total_memory
    }
}

#[cfg(test)]
mod tests {
    use super::SystemInfoState;

    #[tokio::test]
    async fn sampling_runs_only_while_a_subscriber_is_connected() {
        let state = SystemInfoState::new();
        state.update().await;
        // Nobody subscribed: nothing was read or published.
        assert_eq!(state.latest.borrow().memory_usage, 0);
        assert!(state.previous_ticks.lock().await.is_none());

        let subscriber = state.subscribe();
        state.update().await;
        state.update().await;
        let sample = *subscriber.borrow();
        assert!(sample.memory_usage > 0);
        assert!(sample.memory_usage <= state.total_memory());
        assert!((0.0..=100.0).contains(&sample.cpu_usage));
        assert!(state.previous_ticks.lock().await.is_some());

        // The last subscriber leaving stops sampling and drops the tick baseline.
        drop(subscriber);
        state.update().await;
        assert!(state.previous_ticks.lock().await.is_none());
        assert_eq!(state.latest.borrow().memory_usage, sample.memory_usage);
    }

    /// A socket that connects after an idle period must not be handed the seed value
    /// or the figure from before the gap: nothing is published until CPU usage has been
    /// measured over a full interval while someone was subscribed.
    #[tokio::test]
    async fn the_first_sample_after_an_idle_period_is_measured_not_repeated() {
        let state = SystemInfoState::new();
        let mut subscriber = state.subscribe();

        state.update().await;
        assert!(matches!(subscriber.has_changed(), Ok(false)));

        state.update().await;
        assert!(matches!(subscriber.has_changed(), Ok(true)));
        let sample = *subscriber.borrow_and_update();
        assert!(sample.memory_usage > 0);
        assert!((0.0..=100.0).contains(&sample.cpu_usage));
    }
}
