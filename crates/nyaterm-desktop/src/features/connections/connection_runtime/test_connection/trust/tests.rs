use nyaterm_remote_desktop::probe::ProbeError;
use nyaterm_remote_desktop::{RdpCertificatePolicy, RdpCertificateRequest, VncServerKeyRequest};
use nyaterm_store::{RdpCertificateMetadata, StoreDomain};
use nyaterm_transport::connection_attempt::ConnectionAttempt;

use super::{verify_rdp_certificate, verify_vnc_server_key};
use crate::test_support::{TestConfigDir, blocking_test_store};

fn rdp_request() -> RdpCertificateRequest {
    RdpCertificateRequest {
        request_id: "request".into(),
        host: "test.example".into(),
        port: 3389,
        sha256_fingerprint: "SHA256:A".into(),
        subject: None,
        issuer: None,
        valid_from: None,
        valid_to: None,
    }
}

#[test]
fn rdp_probe_preserves_policy_and_never_updates_trust_records() {
    let dir = TestConfigDir::new("nyaterm-connection-test-rdp-trust");
    let store = blocking_test_store(dir.path());
    let attempt = ConnectionAttempt::default();
    // Independent hosts ensure a first-use approval cannot prime the next case.
    for (index, policy) in [
        RdpCertificatePolicy::Prompt,
        RdpCertificatePolicy::TrustOnFirstUse,
        RdpCertificatePolicy::Strict,
        RdpCertificatePolicy::RejectChanged,
        RdpCertificatePolicy::Insecure,
    ]
    .into_iter()
    .enumerate()
    {
        let mut request = rdp_request();
        request.host = format!("test-{index}.example");
        let result = verify_rdp_certificate(&store, &attempt, policy, &request);
        match policy {
            RdpCertificatePolicy::Prompt => {
                assert!(matches!(result, Err(ProbeError::TrustRequired)))
            }
            RdpCertificatePolicy::Strict | RdpCertificatePolicy::RejectChanged => {
                assert!(matches!(result, Err(ProbeError::TrustRejected)))
            }
            _ => assert!(result.is_ok()),
        }
        let lookup = request.clone();
        assert!(matches!(
            store
                .request_fn(StoreDomain::Security, move |s| s.check_rdp_known_host(
                    &lookup.host,
                    lookup.port,
                    &lookup.sha256_fingerprint
                ))
                .unwrap(),
            nyaterm_store::RdpKnownHostCheck::UnknownHost
        ));
        let saved = request.clone();
        store
            .request_mutation_fn(StoreDomain::Security, move |s| {
                s.upsert_rdp_known_host(
                    &saved.host,
                    saved.port,
                    &saved.sha256_fingerprint,
                    RdpCertificateMetadata::default(),
                )
            })
            .unwrap();
        assert!(verify_rdp_certificate(&store, &attempt, policy, &request).is_ok());
        request.sha256_fingerprint = "SHA256:B".into();
        let result = verify_rdp_certificate(&store, &attempt, policy, &request);
        match policy {
            RdpCertificatePolicy::Insecure => assert!(result.is_ok()),
            RdpCertificatePolicy::Prompt => {
                assert!(matches!(result, Err(ProbeError::TrustRequired)))
            }
            _ => assert!(matches!(result, Err(ProbeError::TrustRejected))),
        }
        let host = request.host.clone();
        assert!(matches!(
            store
                .request_fn(StoreDomain::Security, move |s| s
                    .check_rdp_known_host(&host, 3389, "SHA256:A"))
                .unwrap(),
            nyaterm_store::RdpKnownHostCheck::Match
        ));
    }
    attempt.cancel();
    assert!(matches!(
        verify_rdp_certificate(
            &store,
            &attempt,
            RdpCertificatePolicy::Insecure,
            &rdp_request()
        ),
        Err(ProbeError::Cancelled)
    ));
}

#[test]
fn vnc_probe_accepts_only_matching_saved_keys_without_persisting() {
    let dir = TestConfigDir::new("nyaterm-connection-test-vnc-trust");
    let store = blocking_test_store(dir.path());
    let attempt = ConnectionAttempt::default();
    let mut request = VncServerKeyRequest {
        session_id: "session".into(),
        generation: 1,
        request_id: "request".into(),
        host: "test.example".into(),
        port: 5900,
        sha256_fingerprint: format!("SHA256:{}", "ab".repeat(32)),
        key_bits: 2048,
    };
    assert!(matches!(
        verify_vnc_server_key(&store, &attempt, &request),
        Err(ProbeError::TrustRequired)
    ));
    assert!(
        store
            .request_fn(StoreDomain::Security, |s| s
                .load_vnc_known_host("test.example", 5900))
            .unwrap()
            .is_none()
    );
    let saved = request.clone();
    store
        .request_mutation_fn(StoreDomain::Security, move |s| {
            s.remember_vnc_known_host_if_current(
                &saved.host,
                saved.port,
                &saved.sha256_fingerprint,
                None,
                &|| true,
            )
        })
        .unwrap();
    let before = store
        .request_fn(StoreDomain::Security, |s| {
            s.load_vnc_known_host("test.example", 5900)
        })
        .unwrap();
    request.sha256_fingerprint.make_ascii_uppercase();
    assert!(verify_vnc_server_key(&store, &attempt, &request).is_ok());
    request.sha256_fingerprint = format!("SHA256:{}", "cd".repeat(32));
    assert!(matches!(
        verify_vnc_server_key(&store, &attempt, &request),
        Err(ProbeError::TrustRequired)
    ));
    assert_eq!(
        before,
        store
            .request_fn(StoreDomain::Security, |s| s
                .load_vnc_known_host("test.example", 5900))
            .unwrap()
    );
    attempt.cancel();
    assert!(matches!(
        verify_vnc_server_key(&store, &attempt, &request),
        Err(ProbeError::Cancelled)
    ));
}
