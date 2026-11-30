//! Read-only trust decisions for one editor test. The probe checks the target and
//! pending request again after this blocking lookup, before granting temporary trust.

use nyaterm_remote_desktop::probe::ProbeError;
use nyaterm_remote_desktop::{
    CertificateDecision, CertificateMatchState, RdpCertificatePolicy, RdpCertificateRequest,
    VncServerKeyRequest, evaluate_certificate_match,
};
use nyaterm_store::{RdpKnownHostCheck, StoreBlockingClient, StoreDomain};
use nyaterm_transport::connection_attempt::ConnectionAttempt;

pub(super) fn verify_rdp_certificate(
    store: &StoreBlockingClient,
    attempt: &ConnectionAttempt,
    policy: RdpCertificatePolicy,
    request: &RdpCertificateRequest,
) -> Result<(), ProbeError> {
    check_attempt(attempt)?;
    if policy == RdpCertificatePolicy::Insecure {
        return Ok(());
    }
    let host = request.host.clone();
    let port = request.port;
    let fingerprint = request.sha256_fingerprint.clone();
    let check = store
        .request_fn(StoreDomain::Security, move |store| {
            store.check_rdp_known_host(&host, port, &fingerprint)
        })
        .map_err(|_| ProbeError::TrustUnavailable)?;
    check_attempt(attempt)?;
    let state = match check {
        RdpKnownHostCheck::Match => CertificateMatchState::Match,
        RdpKnownHostCheck::UnknownHost => CertificateMatchState::FirstUse,
        RdpKnownHostCheck::Changed {
            remembered_fingerprint,
        } => CertificateMatchState::Changed {
            remembered_fingerprint,
        },
    };
    match evaluate_certificate_match(policy, state, &request.sha256_fingerprint).decision {
        // TOFU's first use is allowed for this attempt only. No record is written.
        CertificateDecision::Accept | CertificateDecision::AcceptAndRemember => Ok(()),
        CertificateDecision::Prompt => Err(ProbeError::TrustRequired),
        CertificateDecision::Reject => Err(ProbeError::TrustRejected),
    }
}

pub(super) fn verify_vnc_server_key(
    store: &StoreBlockingClient,
    attempt: &ConnectionAttempt,
    request: &VncServerKeyRequest,
) -> Result<(), ProbeError> {
    check_attempt(attempt)?;
    let host = request.host.clone();
    let port = request.port;
    let record = store
        .request_fn(StoreDomain::Security, move |store| {
            store.load_vnc_known_host(&host, port)
        })
        .map_err(|_| ProbeError::TrustUnavailable)?;
    check_attempt(attempt)?;
    if record.is_some_and(|record| {
        record
            .sha256_fingerprint
            .eq_ignore_ascii_case(&request.sha256_fingerprint)
    }) {
        Ok(())
    } else {
        Err(ProbeError::TrustRequired)
    }
}

fn check_attempt(attempt: &ConnectionAttempt) -> Result<(), ProbeError> {
    if attempt.is_cancelled() {
        Err(ProbeError::Cancelled)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests;
