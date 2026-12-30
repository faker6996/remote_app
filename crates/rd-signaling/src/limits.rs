//! Limits that keep one client from slowing down the server or searching for online devices.

use std::net::{IpAddr, Ipv6Addr};
use std::sync::Arc;

use dashmap::DashMap;
use tokio::time::Instant;

/// Allows `burst` events at once and `per_second` in the long run
#[derive(Debug)]
pub struct Bucket {
    tokens: f64,
    burst: f64,
    per_second: f64,
    updated: Instant,
}

impl Bucket {
    pub fn new(burst: u32, per_second: f64) -> Self {
        Self { tokens: burst.into(), burst: burst.into(), per_second, updated: Instant::now() }
    }

    fn refill(&mut self) {
        let now = Instant::now();
        self.tokens = (self.tokens + (now - self.updated).as_secs_f64() * self.per_second).min(self.burst);
        self.updated = now;
    }

    pub fn take(&mut self) -> bool {
        self.refill();
        let allowed = self.tokens >= 1.0;
        if allowed {
            self.tokens -= 1.0;
        }
        allowed
    }

    fn is_empty(&mut self) -> bool {
        self.refill();
        self.tokens < 1.0
    }

    fn is_full(&mut self) -> bool {
        self.refill();
        self.tokens >= self.burst
    }
}

struct Client {
    connections: u32,
    attempts: Bucket,
    /// Offers to IDs that are not online
    misses: Bucket,
}

impl Client {
    fn new(max_connections: u32) -> Self {
        Self {
            connections: 0,
            // A whole office may come back at once after an outage
            attempts: Bucket::new(max_connections.max(20), 2.0),
            misses: Bucket::new(30, 0.2),
        }
    }
}

/// What the clients behind each address are doing
#[derive(Clone)]
pub struct Clients {
    by_ip: Arc<DashMap<IpAddr, Client>>,
    max_connections: u32,
}

impl Clients {
    pub fn new(max_connections: u32) -> Self {
        Self { by_ip: Arc::default(), max_connections }
    }

    /// Count a new connection for as long as the result lives. `None` if there are too many.
    pub fn connect(&self, ip: IpAddr) -> Option<Admission> {
        let ip = network(ip);
        let mut client = self.by_ip.entry(ip).or_insert_with(|| Client::new(self.max_connections));
        if client.connections >= self.max_connections || !client.attempts.take() {
            return None;
        }
        client.connections += 1;
        Some(Admission { clients: self.clone(), ip })
    }

    /// Forget addresses that did nothing for a while
    pub fn clean_up(&self) {
        self.by_ip.retain(|_, c| c.connections > 0 || !c.attempts.is_full() || !c.misses.is_full());
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.by_ip.len()
    }
}

/// One counted connection
pub struct Admission {
    clients: Clients,
    ip: IpAddr,
}

impl Admission {
    /// Whether this address asked for too many IDs that are not online
    pub fn is_guessing(&self) -> bool {
        self.clients.by_ip.get_mut(&self.ip).is_some_and(|mut c| c.misses.is_empty())
    }

    pub fn missed(&self) {
        if let Some(mut client) = self.clients.by_ip.get_mut(&self.ip) {
            client.misses.take();
        }
    }
}

impl Drop for Admission {
    fn drop(&mut self) {
        if let Some(mut client) = self.clients.by_ip.get_mut(&self.ip) {
            client.connections -= 1;
        }
    }
}

/// Every IPv6 customer gets at least a /64, so single addresses mean nothing there
fn network(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(v6) => {
            let prefix = u128::from(v6) & !u128::from(u64::MAX);
            IpAddr::V6(Ipv6Addr::from(prefix))
        }
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test(start_paused = true)]
    async fn bucket_allows_a_burst_and_refills() {
        let mut bucket = Bucket::new(3, 2.0);
        assert_eq!((0..5).filter(|_| bucket.take()).count(), 3);
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!((0..5).filter(|_| bucket.take()).count(), 2);
        tokio::time::advance(Duration::from_secs(60)).await;
        assert_eq!((0..5).filter(|_| bucket.take()).count(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn connections_are_counted_per_network_and_forgotten() {
        let clients = Clients::new(2);
        let a: IpAddr = "2001:db8::1".parse().unwrap();
        let same_network: IpAddr = "2001:db8::2:3".parse().unwrap();
        let other: IpAddr = "203.0.113.5".parse().unwrap();
        let first = clients.connect(a).unwrap();
        let _second = clients.connect(same_network).unwrap();
        assert!(clients.connect(a).is_none());
        assert!(clients.connect(other).is_some());
        drop(first);
        assert!(clients.connect(a).is_some());

        tokio::time::advance(Duration::from_secs(600)).await;
        clients.clean_up();
        assert_eq!(clients.len(), 1, "only the network that is still connected");
    }
}
