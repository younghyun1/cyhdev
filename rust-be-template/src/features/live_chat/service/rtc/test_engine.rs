//! A real engine for tests: production codecs and interceptors on a free
//! loopback port, so a test cannot collide with a running backend.

use std::net::{Ipv4Addr, UdpSocket};

use super::config::RtcConfig;
use super::engine::RtcEngine;

pub(super) async fn loopback_engine() -> anyhow::Result<RtcEngine> {
    let probe = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))?;
    let udp_port_start = probe.local_addr()?.port();
    drop(probe);
    RtcEngine::new(RtcConfig {
        enabled: true,
        public_ip: "127.0.0.1".to_owned(),
        udp_port_start,
        max_participants: 4,
        turn: None,
    })
    .await
}
