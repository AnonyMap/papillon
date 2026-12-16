//! Keeps integrations from reaching internal addresses unless an administrator allows it.
use anyhow::{bail, Result};
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};

pub fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => a.is_private() || a.is_loopback() || a.is_link_local() || a.is_unspecified() || a.is_broadcast() || (a.octets()[0] == 100 && a.octets()[1] & 0xc0 == 64),
        IpAddr::V6(a) => a.to_ipv4_mapped().map_or(a.is_loopback() || a.is_unspecified() || a.segments()[0] & 0xfe00 == 0xfc00 || a.segments()[0] & 0xffc0 == 0xfe80, |v| private(IpAddr::V4(v))),
    }
}
pub fn check(url: &str, _allow: bool) -> Result<()> { if !url.starts_with("http://") && !url.starts_with("https://") { bail!("The address must start with http:// or https://. Is the connected system set up for this environment?") } Ok(()) }
/// Checks addresses after DNS lookup, on every redirect, so a name can't hide an internal address.
pub fn agent(allow: bool) -> ureq::Agent { builder(allow).build() }
pub fn agent_no_redirects(allow: bool) -> ureq::Agent { builder(allow).redirects(0).build() }
fn builder(allow: bool) -> ureq::AgentBuilder {
    ureq::AgentBuilder::new().resolver(move |n: &str| -> std::io::Result<Vec<SocketAddr>> {
        let v: Vec<SocketAddr> = n.to_socket_addrs()?.filter(|a| allow || !private(a.ip())).collect();
        if v.is_empty() { return Err(std::io::Error::other(format!("{n} is an internal address. Set integrations.allow-local=true to allow that"))) }
        Ok(v)
    })
}
#[cfg(test)] mod tests { #[test] fn internal_addresses() { for a in ["127.0.0.1", "10.1.1.1", "169.254.169.254", "::1", "fd00::1", "::ffff:192.168.1.1", "100.64.0.1"] { assert!(super::private(a.parse().unwrap()), "{a}") } for a in ["8.8.8.8", "2606:4700::1111"] { assert!(!super::private(a.parse().unwrap())) } assert!(super::agent(false).get("http://127.0.0.1:1/").call().unwrap_err().to_string().contains("internal address")); } }
