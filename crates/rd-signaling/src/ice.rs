//! STUN and TURN servers that devices should use.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::prelude::{Engine, BASE64_STANDARD};
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;

use crate::protocol::IceServer;
use crate::Config;

/// Long enough for a session to finish; a device gets new ones for each connection
const LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

pub fn servers(config: &Config, peer_id: &str) -> Vec<IceServer> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut servers = Vec::new();
    if !config.stun_urls.is_empty() {
        servers.push(IceServer { urls: config.stun_urls.clone(), ..Default::default() });
    }
    if !config.turn_urls.is_empty() {
        let username = format!("{}:{}", (now + LIFETIME).as_secs(), peer_id);
        let credential = credential(&config.turn_secret, &username);
        servers.push(IceServer { urls: config.turn_urls.clone(), username, credential });
    }
    servers
}

/// As coturn expects it with `use-auth-secret`
fn credential(secret: &str, username: &str) -> String {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret.as_bytes()).expect("any key length works");
    mac.update(username.as_bytes());
    BASE64_STANDARD.encode(mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_matches_coturn() {
        // printf '1700000000:ABC123' | openssl dgst -sha1 -hmac north -binary | base64
        assert_eq!(credential("north", "1700000000:ABC123"), "bWb04YraLxtYOrBSK3hNa8Cc8+U=");
    }

    #[test]
    fn only_configured_servers_are_offered() {
        assert!(servers(&Config::default(), "A").is_empty());
        let config =
            Config { turn_urls: vec!["turn:t:3478".into()], turn_secret: "north".into(), ..Default::default() };
        let [turn] = &servers(&config, "A")[..] else { panic!() };
        assert!(turn.username.ends_with(":A") && !turn.credential.is_empty());
    }
}
