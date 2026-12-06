//! Address-family routing and the lookup response.

use std::net::IpAddr;

use super::GeoIpDatabases;
use crate::features::geo::repository::geo_ip_bundle::test_support::{TestResult, build, place};

fn databases() -> Result<GeoIpDatabases, Box<dyn std::error::Error>> {
    let v4 = build::<u32>(&[(
        0x0102_0300,
        0x0102_03ff,
        place("AU", "Brisbane", -27_467_940, 153_028_090),
    )])?;
    let unknown = place("-", "-", 0, 0);
    let v6 = build::<u128>(&[
        (0, 0xfffe_ffff_ffff, unknown),
        // The source repeats IPv4 data here; the builder drops it.
        (
            0xffff_0000_0000,
            0xffff_ffff_ffff,
            place("ZZ", "Stale", 1, 1),
        ),
        (0x1_0000_0000_0000, u128::MAX, unknown),
    ])?;
    Ok(GeoIpDatabases::new(v4, v6))
}

#[test]
fn answers_every_field_of_an_ipv4_address() -> TestResult {
    let info = databases()?
        .lookup("1.2.3.4".parse::<IpAddr>()?)
        .ok_or("1.2.3.4 is missing")?;
    assert_eq!(info.ip, "1.2.3.4");
    assert_eq!(
        (
            info.country_code.as_str(),
            info.country_name.as_str(),
            info.state.as_str(),
            info.city.as_str(),
            info.postal.as_str()
        ),
        ("AU", "AU", "State", "Brisbane", "-")
    );
    assert_eq!(info.latitude.to_bits(), (-27.46794_f64).to_bits());
    assert_eq!(info.longitude.to_bits(), 153.02809_f64.to_bits());
    Ok(())
}

#[test]
fn ipv4_mapped_addresses_are_answered_from_the_ipv4_table() -> TestResult {
    let databases = databases()?;
    let mapped = databases
        .lookup("::ffff:1.2.3.4".parse::<IpAddr>()?)
        .ok_or("the mapped address is missing")?;
    assert_eq!(mapped.city, "Brisbane");
    assert_eq!(
        mapped.ip, "::ffff:1.2.3.4",
        "the response keeps the address as asked"
    );
    assert!(
        databases
            .lookup("::ffff:9.9.9.9".parse::<IpAddr>()?)
            .is_none()
    );
    assert!(databases.lookup("9.9.9.9".parse::<IpAddr>()?).is_none());
    Ok(())
}

#[test]
fn other_ipv6_addresses_use_the_ipv6_table() -> TestResult {
    let databases = databases()?;
    for address in ["2001:db8::1", "::", "::1.2.3.4", "::1:0:0:0"] {
        let info = databases
            .lookup(address.parse::<IpAddr>()?)
            .ok_or(format!("{address} is missing"))?;
        assert_eq!(info.country_code, "-", "{address}");
    }
    Ok(())
}
