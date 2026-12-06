//! Geo-IP lookup over packed IPv4 and IPv6 range tables.
//!
//! The tables load from the bundle files described in
//! `docs/architecture/be/geo-ip.md` and stay read-only for the process lifetime.

use std::{
    net::IpAddr,
    path::Path,
    time::{Duration, Instant},
};

use crate::features::geo::domain::geo_ip::IpInfo;

use super::geo_ip_bundle::{
    error::{BundleError, BundleFileError},
    reader::read_bundle,
    table::{LocationView, RangeTable},
};

/// Bundle files, relative to the backend's working directory. They differ from
/// the previous format's `new_bundle_ipv4.db` and `new_bundle_ipv6.db`, so a
/// checkout of either format finds its own files.
pub const IPV4_BUNDLE: &str = "geo_ipv4.db";
pub const IPV6_BUNDLE: &str = "geo_ipv6.db";

pub struct GeoIpDatabases {
    v4: RangeTable<u32>,
    v6: RangeTable<u128>,
}

impl GeoIpDatabases {
    pub fn new(v4: RangeTable<u32>, v6: RangeTable<u128>) -> Self {
        Self { v4, v6 }
    }

    /// Loads the bundles from the working directory and reports how long it took.
    pub fn load_default() -> anyhow::Result<(Self, Duration)> {
        let started = Instant::now();
        let databases = Self::load(Path::new(IPV4_BUNDLE), Path::new(IPV6_BUNDLE))?;
        Ok((databases, started.elapsed()))
    }

    /// Loads the bundles off the async runtime, since decompressing and
    /// validating them is CPU-bound for about a second, and logs the outcome.
    pub async fn load_at_startup() -> anyhow::Result<Self> {
        let (databases, elapsed) = tokio::task::spawn_blocking(Self::load_default).await??;
        tracing::info!(
            elapsed = ?elapsed,
            ipv4_ranges = databases.v4.piece_starts().len(),
            ipv6_ranges = databases.v6.piece_starts().len(),
            retained_bytes = databases.retained_bytes(),
            "Geo-IP databases loaded"
        );
        Ok(databases)
    }

    /// Loads both bundles, the IPv6 one on a second thread since the two are
    /// independent and each takes a noticeable part of startup.
    pub fn load(v4: &Path, v6: &Path) -> Result<Self, BundleFileError> {
        let (v4_table, v6_table) = std::thread::scope(|scope| {
            let v6_loader = scope.spawn(|| read_bundle::<u128>(v6));
            let v4_table = read_bundle::<u32>(v4);
            let v6_table = match v6_loader.join() {
                Ok(result) => result,
                Err(_) => Err(BundleFileError {
                    path: v6.to_path_buf(),
                    reason: BundleError::LoaderPanicked,
                }),
            };
            (v4_table, v6_table)
        });
        Ok(Self::new(v4_table?, v6_table?))
    }

    /// The location of `ip`. An IPv4-mapped IPv6 address (`::ffff:a.b.c.d`)
    /// is that IPv4 address written in IPv6 form, so the IPv4 table answers it;
    /// the IPv6 table keeps no ranges in that block.
    pub fn locate(&self, ip: IpAddr) -> Option<LocationView<'_>> {
        match ip {
            IpAddr::V4(address) => self.v4.lookup(u32::from(address)),
            IpAddr::V6(address) => match address.to_ipv4_mapped() {
                Some(mapped) => self.v4.lookup(u32::from(mapped)),
                None => self.v6.lookup(u128::from(address)),
            },
        }
    }

    /// The response for `ip`, which keeps the address as it was asked for.
    pub fn lookup(&self, ip: IpAddr) -> Option<IpInfo> {
        self.locate(ip).map(|location| IpInfo {
            ip: ip.to_string(),
            country_code: location.country_code.to_owned(),
            country_name: location.country_name.to_owned(),
            state: location.state.to_owned(),
            city: location.city.to_owned(),
            postal: location.postal.to_owned(),
            latitude: location.latitude.degrees(),
            longitude: location.longitude.degrees(),
        })
    }

    pub fn ipv4(&self) -> &RangeTable<u32> {
        &self.v4
    }

    pub fn ipv6(&self) -> &RangeTable<u128> {
        &self.v6
    }

    pub fn retained_bytes(&self) -> usize {
        self.v4.retained_bytes() + self.v6.retained_bytes()
    }
}

#[cfg(test)]
#[path = "geo_ip_database_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "geo_ip_database_report_tests.rs"]
mod report;
