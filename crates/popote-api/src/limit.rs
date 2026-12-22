//! Per-address rate limit, and the address it applies to.
//!
//! Each address has a bucket of tokens that refills steadily. A request costs
//! one token or more; without enough tokens it is refused (429). This stops
//! robots and runaway scripts, not a distributed attack that saturates the
//! internet connection before reaching the API.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use axum::http::HeaderMap;

/// Addresses tracked at once: bounds the memory used during an attack.
const MAX_TRACKED: usize = 50_000;

struct Bucket {
    tokens: f64,
    seen: Instant,
}

pub struct Limiter {
    burst: f64,
    per_second: f64,
    buckets: Mutex<HashMap<IpAddr, Bucket>>,
}

impl Limiter {
    /// `burst` tokens at most, `per_minute` given back each minute. A rate of
    /// 0 disables the limit.
    pub fn new(burst: u32, per_minute: u32) -> Self {
        Self {
            burst: f64::from(burst.max(1)),
            per_second: f64::from(per_minute) / 60.0,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Take `cost` tokens, or tell how long to wait.
    pub fn take(&self, ip: IpAddr, cost: f64, now: Instant) -> Result<(), Duration> {
        if self.per_second <= 0.0 {
            return Ok(());
        }
        let cost = cost.min(self.burst);
        let mut buckets = self.buckets.lock().expect("limiter poisoned");
        if buckets.len() >= MAX_TRACKED {
            // A bucket that had time to refill says nothing any more.
            let full = Duration::from_secs_f64(self.burst / self.per_second);
            buckets.retain(|_, b| now.saturating_duration_since(b.seen) < full);
            if buckets.len() >= MAX_TRACKED {
                buckets.clear();
            }
        }
        let b = buckets.entry(bucket_key(ip)).or_insert(Bucket {
            tokens: self.burst,
            seen: now,
        });
        let elapsed = now.saturating_duration_since(b.seen).as_secs_f64();
        b.tokens = (b.tokens + elapsed * self.per_second).min(self.burst);
        b.seen = now;
        if b.tokens >= cost {
            b.tokens -= cost;
            Ok(())
        } else {
            Err(Duration::from_secs_f64((cost - b.tokens) / self.per_second))
        }
    }
}

/// An IPv6 subscriber owns a whole /64: count it as one address.
fn bucket_key(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let s = v6.segments();
            IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
        }
        v4 => v4,
    }
}

/// A network, as `192.168.0.0/16` or a single address.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Network {
    addr: IpAddr,
    prefix: u8,
}

impl FromStr for Network {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let (addr, prefix) = s.trim().split_once('/').unwrap_or((s.trim(), ""));
        let addr: IpAddr = addr
            .parse()
            .map_err(|_| format!("adresse invalide : `{s}`"))?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        let prefix = match prefix {
            "" => max,
            p => p
                .parse()
                .ok()
                .filter(|p| *p <= max)
                .ok_or_else(|| format!("préfixe invalide : `{s}`"))?,
        };
        Ok(Self { addr, prefix })
    }
}

impl Network {
    fn contains(&self, ip: IpAddr) -> bool {
        let bits = |ip: IpAddr| match ip {
            IpAddr::V4(a) => (u128::from(a.to_bits()) << 96, true),
            IpAddr::V6(a) => (a.to_bits(), false),
        };
        let ((a, a4), (b, b4)) = (bits(self.addr), bits(ip));
        a4 == b4 && (self.prefix == 0 || (a ^ b) >> (128 - u32::from(self.prefix)) == 0)
    }
}

/// Address of the visitor. The headers are written by the visitor as much as
/// by the proxy, so they are believed only when the connection comes from a
/// trusted proxy, reading `X-Forwarded-For` from the end: each proxy appends
/// the address it saw.
pub fn client_ip(peer: IpAddr, headers: &HeaderMap, trusted: &[Network]) -> IpAddr {
    let trusts = |ip: IpAddr| trusted.iter().any(|n| n.contains(ip));
    let peer = peer.to_canonical();
    if !trusts(peer) {
        return peer;
    }
    let mut ip = peer;
    let mut forwarded = false;
    let values: Vec<&str> = headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .collect();
    for v in values.iter().rev() {
        let Ok(next) = v.trim().parse::<IpAddr>() else {
            break;
        };
        forwarded = true;
        ip = next.to_canonical();
        if !trusts(ip) {
            break;
        }
    }
    if !forwarded
        && let Some(real) = headers
            .get("x-real-ip")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<IpAddr>().ok())
    {
        ip = real.to_canonical();
    }
    ip
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn bucket_empties_then_refills() {
        let l = Limiter::new(10, 60);
        let t = Instant::now();
        for _ in 0..2 {
            assert!(l.take(ip("1.2.3.4"), 5.0, t).is_ok());
        }
        let wait = l.take(ip("1.2.3.4"), 5.0, t).unwrap_err();
        assert_eq!(wait.as_secs(), 5);
        assert!(l.take(ip("1.2.3.5"), 5.0, t).is_ok(), "other address");
        assert!(l.take(ip("1.2.3.4"), 5.0, t + wait).is_ok());
        // One IPv6 subscriber cannot multiply its quota.
        for n in 0..2 {
            assert!(l.take(ip(&format!("2001:db8::{n}")), 5.0, t).is_ok());
        }
        assert!(l.take(ip("2001:db8::9"), 5.0, t).is_err());
    }

    #[test]
    fn forged_headers_do_not_change_the_address() {
        let trusted: Vec<Network> = ["172.16.0.0/12", "192.168.0.0/16"]
            .iter()
            .map(|n| n.parse().unwrap())
            .collect();
        let headers = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert("x-forwarded-for", v.parse().unwrap());
            h
        };
        // Direct visitor: its header is ignored.
        let h = headers("9.9.9.9");
        assert_eq!(client_ip(ip("8.8.8.8"), &h, &trusted), ip("8.8.8.8"));
        // Through the proxy, which appended the real address.
        let h = headers("9.9.9.9, 8.8.8.8");
        assert_eq!(client_ip(ip("172.17.0.1"), &h, &trusted), ip("8.8.8.8"));
        // Through two trusted hops, then from the local network only.
        let h = headers("8.8.8.8, 192.168.1.2");
        assert_eq!(client_ip(ip("172.17.0.1"), &h, &trusted), ip("8.8.8.8"));
        let h = headers("192.168.1.50");
        assert_eq!(
            client_ip(ip("172.17.0.1"), &h, &trusted),
            ip("192.168.1.50")
        );
        assert!("10.0.0.0/33".parse::<Network>().is_err());
    }
}
