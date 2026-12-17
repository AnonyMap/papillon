//! Address lists, such as who may read /metrics.
use anyhow::{bail, Result};
use std::net::IpAddr;

/// Whether an address is in a comma-separated list of addresses and networks, such as `10.0.0.0/8, 192.0.2.7, fd00::/8`.
pub fn listed(ip: &str, list: &str) -> bool {
    let Ok(ip) = ip.parse::<IpAddr>() else { return false };
    let ip = match ip { IpAddr::V6(a) => a.to_ipv4_mapped().map_or(ip, IpAddr::V4), v => v };
    list.split(',').map(str::trim).filter(|e| !e.is_empty()).any(|e| network(e).is_ok_and(|(net, bits)| match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => bits == 0 || u32::from(a) >> (32 - bits) == u32::from(n) >> (32 - bits),
        (IpAddr::V6(a), IpAddr::V6(n)) => bits == 0 || u128::from(a) >> (128 - bits) == u128::from(n) >> (128 - bits),
        _ => false,
    }))
}
/// Reads `address` or `address/bits`.
pub fn network(e: &str) -> Result<(IpAddr, u32)> {
    let (a, b) = e.split_once('/').map_or((e, None), |(a, b)| (a, Some(b)));
    let Ok(a) = a.trim().parse::<IpAddr>() else { bail!("{e} is not an address or network") };
    let max = if a.is_ipv4() { 32 } else { 128 };
    let bits = match b { None => max, Some(b) => match b.trim().parse::<u32>() { Ok(n) if n <= max => n, _ => bail!("{e} has a prefix length over {max}") } };
    Ok((a, bits))
}
#[cfg(test)] mod tests { use super::listed;
    #[test] fn networks() {
        assert!(listed("10.2.3.4", "192.0.2.1, 10.0.0.0/8")); assert!(!listed("11.0.0.1", "10.0.0.0/8"));
        assert!(listed("192.0.2.7", "192.0.2.7")); assert!(!listed("192.0.2.8", "192.0.2.7"));
        assert!(listed("::ffff:10.0.0.1", "10.0.0.0/8")); assert!(listed("fd00::5", "fd00::/8")); assert!(!listed("fe80::1", "fd00::/8"));
        assert!(!listed("10.0.0.1", "")); assert!(!listed("not an address", "0.0.0.0/0")); assert!(listed("203.0.113.9", "0.0.0.0/0"));
        assert!(super::network("10.0.0.0/33").is_err() && super::network("ten").is_err());
    }
}
