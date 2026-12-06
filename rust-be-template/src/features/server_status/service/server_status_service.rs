//! Process-owned runtime/build/host status service.

use std::{
    net::IpAddr,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use crate::features::server_status::{
    domain::system_info::SystemInfo,
    repository::server_status_repository::ServerStatusRepository,
    service::{
        database_status::{DatabaseStatus, DatabaseStatusProbe, major_version},
        fastfetch::{FastFetchCache, FastfetchHtml},
        system_info_state::SystemInfoState,
    },
};
use crate::util::connection_limit::{ConnectionLimiter, ConnectionPermit, ConnectionRejection};

pub struct RuntimeStatus {
    pub uptime: tokio::time::Duration,
    pub responses_handled: u64,
    pub users_logged_in: usize,
}

pub struct ServerStateStatus {
    /// Major version only; the full version string identifies the packager and patch level.
    pub database_major_version: u32,
    pub database_latency: std::time::Duration,
    pub runtime: RuntimeStatus,
}

pub struct HostStats {
    pub cpu_usage: f32,
    pub memory_total: u64,
    pub memory_free: u64,
}

/// One socket's view of the host samples. Sampling runs while any feed is alive, so
/// a feed should live exactly as long as its socket.
pub struct HostStatsFeed {
    samples: tokio::sync::watch::Receiver<SystemInfo>,
    memory_total: u64,
    /// Whether a sample was published since this feed subscribed. The value held
    /// at subscription time may be the seed or a figure from before an idle period.
    measured: bool,
}

impl HostStatsFeed {
    /// The newest sample, or `None` until one has been measured for this feed.
    /// After that it repeats the previous sample until the next is taken.
    pub fn latest(&mut self) -> Option<HostStats> {
        if !self.measured {
            match self.samples.has_changed() {
                Ok(true) => self.measured = true,
                // A closed channel means the service is gone; there is nothing to send.
                Ok(false) | Err(_) => return None,
            }
        }
        let SystemInfo {
            cpu_usage,
            memory_usage,
        } = *self.samples.borrow_and_update();
        Some(HostStats {
            cpu_usage: cpu_usage as f32,
            memory_total: self.memory_total,
            memory_free: self.memory_total.saturating_sub(memory_usage),
        })
    }
}

impl HostStats {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(20);
        bytes.extend_from_slice(&self.cpu_usage.to_be_bytes());
        bytes.extend_from_slice(&self.memory_total.to_be_bytes());
        bytes.extend_from_slice(&self.memory_free.to_be_bytes());
        bytes
    }
}

pub struct ServerStatusService {
    repository: Arc<ServerStatusRepository>,
    system: SystemInfoState,
    fastfetch: FastFetchCache,
    database_status: DatabaseStatusProbe,
    app_name_version: Arc<str>,
    started_at: tokio::time::Instant,
    responses_handled: AtomicU64,
    host_stats_sockets: ConnectionLimiter,
}

/// Concurrent host-stats sockets; each costs one task and a sample per second.
pub const HOST_STATS_MAX_SOCKETS: usize = 256;
/// Per IPv4 address or IPv6 /64, enough for a few open tabs behind one NAT.
pub const HOST_STATS_MAX_SOCKETS_PER_CLIENT: usize = 4;

impl ServerStatusService {
    pub fn new(
        repository: Arc<ServerStatusRepository>,
        app_name_version: impl Into<Arc<str>>,
        started_at: tokio::time::Instant,
    ) -> Self {
        Self {
            repository,
            system: SystemInfoState::new(),
            fastfetch: FastFetchCache::new(),
            database_status: DatabaseStatusProbe::new(),
            app_name_version: app_name_version.into(),
            started_at,
            responses_handled: AtomicU64::new(0),
            host_stats_sockets: ConnectionLimiter::new(
                "host_stats_sockets",
                HOST_STATS_MAX_SOCKETS,
                HOST_STATS_MAX_SOCKETS_PER_CLIENT,
            ),
        }
    }

    /// Reserves a host-stats socket slot for `client_ip` until the permit is dropped.
    pub fn admit_host_stats_socket(
        &self,
        client_ip: IpAddr,
    ) -> Result<ConnectionPermit, ConnectionRejection> {
        self.host_stats_sockets.try_acquire(client_ip)
    }

    pub fn app_name_version(&self) -> &str {
        self.app_name_version.as_ref()
    }

    pub fn record_response(&self) {
        self.responses_handled.fetch_add(1, Ordering::Relaxed);
    }

    pub fn runtime(&self, users_logged_in: usize) -> RuntimeStatus {
        RuntimeStatus {
            uptime: self.started_at.elapsed(),
            responses_handled: self.responses_handled.load(Ordering::Relaxed),
            users_logged_in,
        }
    }

    pub async fn initialize(&self) {
        self.fastfetch.initialize().await;
    }

    /// Measures a fresh database query round trip for each admitted request.
    pub async fn state(&self, runtime: RuntimeStatus) -> anyhow::Result<ServerStateStatus> {
        let repository = Arc::clone(&self.repository);
        let database = self
            .database_status
            .measure(|| async move {
                let (version_num, latency) = repository.database_version_num().await?;
                let major_version = major_version(version_num).ok_or_else(|| {
                    anyhow::anyhow!("unexpected server_version_num {version_num}")
                })?;
                Ok(DatabaseStatus {
                    major_version,
                    latency,
                })
            })
            .await?;
        Ok(ServerStateStatus {
            database_major_version: database.major_version,
            database_latency: database.latency,
            runtime,
        })
    }

    pub async fn fastfetch(&self) -> Result<FastfetchHtml, crate::errors::code_error::CodeError> {
        self.fastfetch.value().await
    }

    pub async fn update_system_stats(&self) {
        self.system.update().await;
    }

    /// Subscribes one host-statistics socket to the sample stream.
    pub fn subscribe_host_stats(&self) -> HostStatsFeed {
        HostStatsFeed::new(&self.system)
    }
}

impl HostStatsFeed {
    fn new(system: &SystemInfoState) -> Self {
        Self {
            samples: system.subscribe(),
            memory_total: system.total_memory(),
            measured: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HostStatsFeed, SystemInfoState};

    #[tokio::test]
    async fn a_feed_offers_no_sample_until_one_is_measured_for_it() {
        let state = SystemInfoState::new();
        let mut feed = HostStatsFeed::new(&state);
        // The seed value is never offered.
        assert!(feed.latest().is_none());
        // The first reading only sets the CPU baseline.
        state.update().await;
        assert!(feed.latest().is_none());
        state.update().await;
        let first = feed.latest();
        assert!(first.is_some_and(|stats| stats.memory_free < stats.memory_total));
        // Between samples the newest one repeats.
        assert!(feed.latest().is_some());

        // A socket that joins a running stream waits for the next sample only.
        let mut late = HostStatsFeed::new(&state);
        assert!(late.latest().is_none());
        state.update().await;
        assert!(late.latest().is_some());
    }
}
