//! Ağ erişimi için ortak HTTP aracı. Bazı ağlarda IPv6 bağlantısı sessizce
//! beklediği için adresler önce IPv4 olacak şekilde sıralanır.

use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

pub const USER_AGENT: &str = "VelaPlayer/1.0.0";

/// Adresi çözümler; IPv4 sonuçlarını IPv6'nın önüne koyar.
pub fn resolve_ipv4_first(netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
    let addresses: Vec<SocketAddr> = netloc.to_socket_addrs()?.collect();
    let (mut v4, v6): (Vec<SocketAddr>, Vec<SocketAddr>) = addresses.into_iter().partition(SocketAddr::is_ipv4);
    v4.extend(v6);
    Ok(v4)
}

pub fn agent(timeout_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(timeout_secs))
        .timeout_connect(Duration::from_secs(6))
        .user_agent(USER_AGENT)
        .resolver(resolve_ipv4_first)
        .build()
}

/// Yönlendirmeleri kendisi izlemeyen ajan; her adres adım adım doğrulanır.
pub fn agent_no_redirect(timeout_secs: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(timeout_secs))
        .timeout_connect(Duration::from_secs(6))
        .redirects(0)
        .user_agent(USER_AGENT)
        .resolver(resolve_ipv4_first)
        .build()
}
