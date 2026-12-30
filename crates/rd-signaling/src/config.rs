use std::net::SocketAddr;

/// Settings, read from environment variables
#[derive(Debug, Clone)]
pub struct Config {
    /// `RD_BIND`: address to listen on
    pub bind: SocketAddr,
    /// `RD_TRUST_PROXY`: take the address of clients from `X-Forwarded-For`. Only turn this on
    /// behind a reverse proxy, or clients can make up an address and avoid the limits.
    pub trust_proxy: bool,
    /// `RD_MAX_CONNECTIONS_PER_IP`: devices that may be online behind one address
    pub max_connections_per_ip: u32,
    /// `RD_STUN_URLS`: comma-separated, such as `stun:turn.example.com:3478`
    pub stun_urls: Vec<String>,
    /// `RD_TURN_URLS`: comma-separated, such as `turn:turn.example.com:3478`
    pub turn_urls: Vec<String>,
    /// `RD_TURN_SECRET`: the `static-auth-secret` of coturn
    pub turn_secret: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: SocketAddr::from(([0, 0, 0, 0], 3030)),
            trust_proxy: false,
            max_connections_per_ip: 200,
            stun_urls: Vec::new(),
            turn_urls: Vec::new(),
            turn_secret: String::new(),
        }
    }
}

impl Config {
    pub fn from_env() -> Result<Self, String> {
        Self::read(|name| std::env::var(name).ok().filter(|v| !v.trim().is_empty()))
    }

    fn read(var: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        fn parse<T: std::str::FromStr>(name: &str, value: Option<String>, default: T) -> Result<T, String> {
            value.map_or(Ok(default), |v| v.trim().parse().map_err(|_| format!("{name} is not valid: {v}")))
        }
        let list = |name| -> Vec<String> {
            let value = var(name).unwrap_or_default();
            value.split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty()).collect()
        };
        let default = Self::default();
        let config = Self {
            bind: parse("RD_BIND", var("RD_BIND"), default.bind)?,
            trust_proxy: parse("RD_TRUST_PROXY", var("RD_TRUST_PROXY"), default.trust_proxy)?,
            max_connections_per_ip: parse(
                "RD_MAX_CONNECTIONS_PER_IP",
                var("RD_MAX_CONNECTIONS_PER_IP"),
                default.max_connections_per_ip,
            )?,
            stun_urls: list("RD_STUN_URLS"),
            turn_urls: list("RD_TURN_URLS"),
            turn_secret: var("RD_TURN_SECRET").unwrap_or_default().trim().to_string(),
        };
        if config.turn_urls.is_empty() != config.turn_secret.is_empty() {
            return Err("RD_TURN_URLS and RD_TURN_SECRET must be set together".into());
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(vars: &[(&str, &str)]) -> Result<Config, String> {
        Config::read(|name| vars.iter().find(|(n, _)| *n == name).map(|(_, v)| v.to_string()))
    }

    #[test]
    fn reads_settings_and_refuses_wrong_ones() {
        let config = read(&[]).unwrap();
        assert_eq!((config.bind.port(), config.trust_proxy), (3030, false));
        let config = read(&[
            ("RD_BIND", "127.0.0.1:80"),
            ("RD_TRUST_PROXY", "true"),
            ("RD_TURN_URLS", "turn:a:1, turn:b:2,"),
            ("RD_TURN_SECRET", "s"),
        ])
        .unwrap();
        assert_eq!(config.turn_urls, ["turn:a:1", "turn:b:2"]);
        assert!(config.trust_proxy && config.bind.port() == 80);

        assert!(read(&[("RD_BIND", "nonsense")]).is_err());
        assert!(read(&[("RD_TRUST_PROXY", "maybe")]).is_err());
        assert!(read(&[("RD_TURN_URLS", "turn:a:1")]).is_err());
    }
}
