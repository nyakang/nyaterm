//! Private, bounded parent/sidecar control channel, never an HTTP endpoint.
use serde::{Deserialize, Serialize};
pub const CONTROL_VERSION: u32 = 1;
pub const MAX_CONTROL_BYTES: usize = 64 * 1024;
#[derive(Serialize, Deserialize)]
pub struct HttpBootstrap {
    pub version: u32,
    pub port: u16,
    pub allowed_origins: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_fixed_token: Option<String>,
    pub bridge_port: u16,
    pub bridge_token: String,
    pub bridge_generation: String,
}
#[derive(Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HttpControlEvent {
    Ready {
        version: u32,
        port: u16,
        token: String,
    },
    Failed {
        version: u32,
        code: String,
    },
}
impl std::fmt::Debug for HttpBootstrap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HttpBootstrap([REDACTED])")
    }
}
impl std::fmt::Debug for HttpControlEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HttpControlEvent([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::HttpBootstrap;

    #[test]
    fn legacy_bootstrap_keeps_rotating_tokens_and_fixed_tokens_round_trip() {
        let legacy = serde_json::json!({
            "version": 1,
            "port": 8002,
            "allowed_origins": [],
            "bridge_port": 1,
            "bridge_token": "bridge-fixture",
            "bridge_generation": "generation-fixture",
        });
        let mut bootstrap: HttpBootstrap = serde_json::from_value(legacy.clone()).unwrap();
        assert!(bootstrap.http_fixed_token.is_none());
        assert_eq!(serde_json::to_value(&bootstrap).unwrap(), legacy);
        bootstrap.http_fixed_token = Some("a".repeat(64));
        let encoded = serde_json::to_vec(&bootstrap).unwrap();
        let decoded: HttpBootstrap = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.http_fixed_token, bootstrap.http_fixed_token);
        let debug = format!("{decoded:?}");
        assert!(!debug.contains("bridge-fixture"));
        assert!(!debug.contains(&"a".repeat(64)));
    }
}
