//! Address widths a Geo-IP bundle stores.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// First and last address of the IPv4-mapped IPv6 block, `::ffff:0:0/96`.
///
/// An address there is an IPv4 address written in IPv6 form, so lookups in it
/// are answered from the IPv4 table and the IPv6 table keeps no ranges inside it.
/// The IP2Location IPv6 data repeats the whole IPv4 table in this block; dropping
/// the copy roughly halves the IPv6 table.
pub const IPV4_MAPPED_BLOCK: (u128, u128) = (0xffff_0000_0000, 0xffff_ffff_ffff);

/// A range bound of one address family: `u32` for IPv4 and `u128` for IPv6.
///
/// Range starts are stored as differences from the previous start, split into
/// byte planes (every first byte, then every second byte, and so on), because
/// sorted starts differ mostly in their low bytes and the planes of high bytes
/// then compress to almost nothing.
pub trait RangeAddress: Copy + Ord + std::fmt::Debug + Send + Sync + 'static {
    /// Address family byte in the bundle header.
    const FAMILY: u8;
    /// Bytes of one address, which is also the number of byte planes.
    const WIDTH: usize;
    const ZERO: Self;
    const ONE: Self;
    const MAX: Self;
    /// Inclusive block whose lookups another table answers; the builder drops it.
    const ROUTED_ELSEWHERE: Option<(Self, Self)>;

    fn checked_add(self, other: Self) -> Option<Self>;
    fn checked_sub(self, other: Self) -> Option<Self>;
    /// Byte `plane` of the little-endian representation; zero past the width.
    fn byte(self, plane: usize) -> u8;
    /// `self` with `byte` OR-ed in at byte `plane`; unchanged past the width.
    fn with_byte(self, plane: usize, byte: u8) -> Self;
    fn to_u128(self) -> u128;
    fn from_u128(value: u128) -> Option<Self>;
    fn ip(self) -> IpAddr;

    fn successor(self) -> Option<Self> {
        self.checked_add(Self::ONE)
    }

    fn predecessor(self) -> Option<Self> {
        self.checked_sub(Self::ONE)
    }
}

macro_rules! range_address {
    ($type:ty, $family:expr, $routed:expr, $ip:expr) => {
        impl RangeAddress for $type {
            const FAMILY: u8 = $family;
            const WIDTH: usize = size_of::<$type>();
            const ZERO: Self = 0;
            const ONE: Self = 1;
            const MAX: Self = <$type>::MAX;
            const ROUTED_ELSEWHERE: Option<(Self, Self)> = $routed;

            fn checked_add(self, other: Self) -> Option<Self> {
                <$type>::checked_add(self, other)
            }

            fn checked_sub(self, other: Self) -> Option<Self> {
                <$type>::checked_sub(self, other)
            }

            fn byte(self, plane: usize) -> u8 {
                match u32::try_from(plane.saturating_mul(8)) {
                    Ok(shift) => self.checked_shr(shift).map_or(0, |value| value as u8),
                    Err(_) => 0,
                }
            }

            fn with_byte(self, plane: usize, byte: u8) -> Self {
                let shifted = match u32::try_from(plane.saturating_mul(8)) {
                    Ok(shift) => <$type>::from(byte).checked_shl(shift).unwrap_or(0),
                    Err(_) => 0,
                };
                self | shifted
            }

            fn to_u128(self) -> u128 {
                u128::from(self)
            }

            fn from_u128(value: u128) -> Option<Self> {
                <$type>::try_from(value).ok()
            }

            fn ip(self) -> IpAddr {
                ($ip)(self)
            }
        }
    };
}

range_address!(u32, 4, None, |value: u32| IpAddr::V4(Ipv4Addr::from(value)));
range_address!(u128, 6, Some(IPV4_MAPPED_BLOCK), |value: u128| IpAddr::V6(
    Ipv6Addr::from(value)
));
