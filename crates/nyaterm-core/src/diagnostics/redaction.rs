use std::sync::OnceLock;

use hmac::{Hmac, KeyInit, Mac};
use rand::RngExt;
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

const LOG_ID_BYTES: usize = 6;

fn process_log_key() -> &'static [u8; 32] {
    static KEY: OnceLock<[u8; 32]> = OnceLock::new();
    KEY.get_or_init(|| rand::rng().random())
}

fn keyed_short_id(key: &[u8; 32], domain: &str, parts: &[&str]) -> String {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC-SHA256 accepts any key size");
    mac.update(&(domain.len() as u64).to_be_bytes());
    mac.update(domain.as_bytes());
    for part in parts {
        mac.update(&(part.len() as u64).to_be_bytes());
        mac.update(part.as_bytes());
    }
    let digest = mac.finalize().into_bytes();
    hex::encode(&digest[..LOG_ID_BYTES])
}

/// Returns a short, process-ephemeral anonymous correlation tag for a single
/// sensitive diagnostic value (such as a connection name, peer address, or
/// remote endpoint identifier).
///
/// The tag stays stable within a single process run so related log entries can
/// still be correlated, while a per-process random HMAC key prevents reversing
/// or dictionary-attacking small input spaces such as IPv4 addresses.
pub fn log_redacted_id(domain: &str, value: &str) -> String {
    keyed_short_id(process_log_key(), domain, &[value])
}

/// Returns a short, process-ephemeral anonymous correlation tag for a
/// `(host, port)` target without logging either value.
pub fn log_host_port_id(host: &str, port: u16) -> String {
    let port_text = port.to_string();
    keyed_short_id(process_log_key(), "host_port", &[host, port_text.as_str()])
}

#[cfg(test)]
mod tests {
    use super::{keyed_short_id, log_host_port_id, log_redacted_id};

    #[test]
    fn redacted_ids_are_short_hex_and_stable_within_process() {
        let first = log_redacted_id("sftp_endpoint", "alice@172.16.0.100:22");
        let second = log_redacted_id("sftp_endpoint", "alice@172.16.0.100:22");
        let other = log_redacted_id("sftp_endpoint", "bob@172.16.0.100:22");
        let other_domain = log_redacted_id("connection_name", "alice@172.16.0.100:22");

        assert_eq!(first, second);
        assert_eq!(first.len(), 12);
        assert!(
            first
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        );
        assert_ne!(first, other);
        assert_ne!(first, other_domain);
        assert!(!first.contains("172.16.0.100"));
        assert!(!first.contains("alice"));
    }

    #[test]
    fn host_port_id_distinguishes_host_and_port_without_leaking_them() {
        let ssh = log_host_port_id("172.16.0.100", 22);
        let ssh_again = log_host_port_id("172.16.0.100", 22);
        let alt_port = log_host_port_id("172.16.0.100", 2222);
        let alt_host = log_host_port_id("172.16.0.101", 22);

        assert_eq!(ssh, ssh_again);
        assert_eq!(ssh.len(), 12);
        assert_ne!(ssh, alt_port);
        assert_ne!(ssh, alt_host);
        assert!(!ssh.contains("172.16.0.100"));
        assert!(
            ssh.bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        );
    }

    #[test]
    fn keyed_short_id_depends_on_key_and_separates_part_boundaries() {
        let key_a = [0x11u8; 32];
        let key_b = [0x22u8; 32];

        assert_ne!(
            keyed_short_id(&key_a, "host_port", &["10.0.0.1", "22"]),
            keyed_short_id(&key_b, "host_port", &["10.0.0.1", "22"])
        );
        assert_ne!(
            keyed_short_id(&key_a, "host_port", &["ab", "c"]),
            keyed_short_id(&key_a, "host_port", &["a", "bc"])
        );
    }
}
