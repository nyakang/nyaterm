use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nyaterm_core::DecryptedOtpEntry;
use nyaterm_core::diagnostics::log_host_port_id;

use crate::models::event_wake::{ANY_INTEREST, EventWake};
use nyaterm_store::{KnownHostCheck, StoreBlockingClient, StoreDomain};
use nyaterm_transport::{
    SshAgentPrompt, SshAgentPromptAction, SshAgentPromptProvider,
    SshAgentPromptRequest as TransportSshAgentPromptRequest, SshCredentialPrompt,
    SshCredentialProvider, SshHostKey, SshHostKeyDecision, SshHostKeyVerifier,
    SshKeyboardInteractiveRequest, SshOtpProvider,
};

use super::runtime_auth::{
    CredentialResponseSender, RuntimeAuthenticationContext, RuntimeAuthenticationForm,
};
use nyaterm_store::runtime_auth::{PreparedCredentialSave, RuntimeConnectionSnapshot};
use nyaterm_transport::ssh_authentication::{SshAuthenticationRequest, SshAuthenticationResponse};

use super::{credential_prompt_id, keyboard_interactive_prompt_id, uuid_like_prompt_id};

const MAX_SILENT_TOTP_REUSE_WAIT_SECS: u64 = 5;

pub(in crate::features) struct NativeHostKeyVerifier {
    pub(in crate::features) store: StoreBlockingClient,
    pub(in crate::features) policy: String,
    pub(in crate::features) prompt_broker: Arc<HostKeyPromptBroker>,
    /// False for a connection test: accept the key for this attempt only and
    /// never write or replace a known-hosts record.
    pub(in crate::features) persist_known_hosts: bool,
}

impl SshHostKeyVerifier for NativeHostKeyVerifier {
    fn for_attempt(
        &self,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    ) -> Option<Arc<dyn SshHostKeyVerifier>> {
        Some(Arc::new(Self {
            store: self.store.clone(),
            policy: self.policy.clone(),
            prompt_broker: Arc::new(self.prompt_broker.for_attempt(attempt)),
            persist_known_hosts: self.persist_known_hosts,
        }))
    }

    fn verify(&self, host_key: &SshHostKey) -> Result<SshHostKeyDecision, String> {
        let started = std::time::Instant::now();
        let decision = self.verify_inner(host_key);
        tracing::debug!(
            stage = "known_hosts_check",
            elapsed_ms = started.elapsed().as_millis(),
            target_id = %log_host_port_id(&host_key.host, host_key.port),
            accepted = matches!(decision, Ok(SshHostKeyDecision::Accept)),
            "SSH known_hosts verification completed (including prompt wait)"
        );
        decision
    }
}

impl NativeHostKeyVerifier {
    fn verify_inner(&self, host_key: &SshHostKey) -> Result<SshHostKeyDecision, String> {
        let line = format!(
            "{} {} {}",
            host_key.host_identifier, host_key.key_type, host_key.key_base64
        );
        let host_identifier = host_key.host_identifier.clone();
        let key_type = host_key.key_type.clone();
        let key_base64 = host_key.key_base64.clone();
        match self
            .store
            .request_fn(StoreDomain::Security, move |store| {
                store.check_known_host(&host_identifier, &key_type, &key_base64)
            })
            .map_err(|error| error.to_string())?
        {
            KnownHostCheck::Match => Ok(SshHostKeyDecision::Accept),
            KnownHostCheck::UnknownHost if self.policy == "strict" => {
                Ok(SshHostKeyDecision::Reject(format!(
                    "unknown SSH host key for {} ({})",
                    host_key.host_identifier, host_key.fingerprint
                )))
            }
            KnownHostCheck::UnknownHost if self.policy == "prompt" => {
                match self
                    .prompt_broker
                    .request_decision(host_key.clone(), HostKeyPromptIssue::Unknown)
                {
                    Ok(HostKeyPromptChoice::Accept) => {
                        if self.persist_known_hosts {
                            self.store
                                .request_mutation_fn(StoreDomain::Security, move |store| {
                                    store.upsert_known_host(&line)
                                })
                                .map_err(|error| error.to_string())?;
                        }
                        Ok(SshHostKeyDecision::Accept)
                    }
                    Ok(HostKeyPromptChoice::Reject) => Ok(SshHostKeyDecision::Reject(format!(
                        "unknown SSH host key rejected for {} ({})",
                        host_key.host_identifier, host_key.fingerprint
                    ))),
                    Err(error) => Ok(SshHostKeyDecision::Reject(error)),
                }
            }
            KnownHostCheck::UnknownHost => {
                if self.persist_known_hosts {
                    self.store
                        .request_mutation_fn(StoreDomain::Security, move |store| {
                            store.upsert_known_host(&line)
                        })
                        .map_err(|error| error.to_string())?;
                }
                Ok(SshHostKeyDecision::Accept)
            }
            KnownHostCheck::HostSeen if self.policy == "accept" => {
                if self.persist_known_hosts {
                    let host_identifier = host_key.host_identifier.clone();
                    self.store
                        .request_mutation_fn(StoreDomain::Security, move |store| {
                            store.replace_known_host_for_host(&host_identifier, &line)
                        })
                        .map_err(|error| error.to_string())?;
                }
                Ok(SshHostKeyDecision::Accept)
            }
            KnownHostCheck::HostSeen if self.policy == "prompt" => {
                match self
                    .prompt_broker
                    .request_decision(host_key.clone(), HostKeyPromptIssue::Changed)
                {
                    Ok(HostKeyPromptChoice::Accept) => {
                        if self.persist_known_hosts {
                            let host_identifier = host_key.host_identifier.clone();
                            self.store
                                .request_mutation_fn(StoreDomain::Security, move |store| {
                                    store.replace_known_host_for_host(&host_identifier, &line)
                                })
                                .map_err(|error| error.to_string())?;
                        }
                        Ok(SshHostKeyDecision::Accept)
                    }
                    Ok(HostKeyPromptChoice::Reject) => Ok(SshHostKeyDecision::Reject(format!(
                        "changed SSH host key rejected for {} ({})",
                        host_key.host_identifier, host_key.fingerprint
                    ))),
                    Err(error) => Ok(SshHostKeyDecision::Reject(error)),
                }
            }
            KnownHostCheck::HostSeen => Ok(SshHostKeyDecision::Reject(format!(
                "SSH host key changed for {} ({})",
                host_key.host_identifier, host_key.fingerprint
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TotpUseRecord {
    code: String,
    time_step: u64,
}

pub(in crate::features) struct NativeOtpProvider {
    store: StoreBlockingClient,
    used_totp_codes: Mutex<HashMap<String, TotpUseRecord>>,
}

impl NativeOtpProvider {
    pub(in crate::features) fn new(store: StoreBlockingClient) -> Self {
        Self {
            store,
            used_totp_codes: Mutex::new(HashMap::new()),
        }
    }

    fn load_entry(&self, otp_id: &str) -> Result<Option<DecryptedOtpEntry>, String> {
        let otp_id = otp_id.to_string();
        self.store
            .request_fn(StoreDomain::Security, move |store| {
                store.load_decrypted_otp_entry_by_id(&otp_id)
            })
            .map_err(|error| error.to_string())
    }

    fn generate_totp_code(&self, entry: &DecryptedOtpEntry, now: u64) -> Result<TotpCode, String> {
        let (algorithm, secret, digits) = otp_material(entry)?;
        let period = if entry.period > 0 { entry.period } else { 30 };
        let totp = nyaterm_otp::Totp::new(
            algorithm,
            entry.issuer.clone(),
            entry.username.clone(),
            digits,
            period,
            secret,
        );
        let raw = totp.generate_at(now);
        Ok(TotpCode {
            code: format!("{:0>width$}", raw, width = digits as usize),
            time_step: now / period,
            period,
        })
    }

    fn generate_hotp_code(&self, entry: &DecryptedOtpEntry) -> Result<String, String> {
        let (algorithm, secret, digits) = otp_material(entry)?;
        let mut hotp = nyaterm_otp::Hotp::new(
            algorithm,
            entry.issuer.clone(),
            entry.username.clone(),
            digits,
            entry.counter,
            secret,
        );
        let raw = hotp.generate();
        Ok(format!("{:0>width$}", raw, width = digits as usize))
    }

    fn increment_counter(&self, otp_id: &str) -> Result<(), String> {
        let otp_id = otp_id.to_string();
        self.store
            .request_mutation_fn(StoreDomain::Security, move |store| {
                store.increment_otp_counter(&otp_id)
            })
            .map_err(|error| error.to_string())
    }

    fn has_used_totp_code(&self, otp_id: &str, candidate: &TotpCode) -> Result<bool, String> {
        let used = self
            .used_totp_codes
            .lock()
            .map_err(|_| "TOTP use cache is poisoned".to_string())?;
        Ok(used.get(otp_id).is_some_and(|record| {
            record.code == candidate.code && record.time_step == candidate.time_step
        }))
    }

    fn record_totp_code(&self, otp_id: &str, candidate: &TotpCode) -> Result<(), String> {
        let mut used = self
            .used_totp_codes
            .lock()
            .map_err(|_| "TOTP use cache is poisoned".to_string())?;
        used.insert(
            otp_id.to_string(),
            TotpUseRecord {
                code: candidate.code.clone(),
                time_step: candidate.time_step,
            },
        );
        Ok(())
    }
}

impl fmt::Debug for NativeOtpProvider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let used_code_count = self
            .used_totp_codes
            .lock()
            .map(|codes| codes.len())
            .unwrap_or_default();
        formatter
            .debug_struct("NativeOtpProvider")
            .field("used_code_count", &used_code_count)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
struct TotpCode {
    code: String,
    time_step: u64,
    period: u64,
}

#[derive(Debug, Clone)]
pub(in crate::features) struct NativeOtpCodePreview {
    pub(in crate::features) code: String,
    pub(in crate::features) otp_type: String,
    pub(in crate::features) period: u64,
    pub(in crate::features) time_step: Option<u64>,
}

impl NativeOtpCodePreview {
    pub(in crate::features) fn is_current_at(&self, now: u64) -> bool {
        if self.otp_type.eq_ignore_ascii_case("hotp") {
            return true;
        }
        self.period > 0 && self.time_step == Some(now / self.period)
    }
}

impl NativeOtpProvider {
    pub(in crate::features) fn preview_otp_code(
        &self,
        otp_id: &str,
    ) -> Result<Option<NativeOtpCodePreview>, String> {
        let Some(entry) = self.load_entry(otp_id)? else {
            return Ok(None);
        };
        if entry.otp_type.eq_ignore_ascii_case("hotp") {
            let code = self.generate_hotp_code(&entry)?;
            self.increment_counter(otp_id)?;
            return Ok(Some(NativeOtpCodePreview {
                code,
                otp_type: "hotp".to_string(),
                period: 0,
                time_step: None,
            }));
        }

        let now = unix_seconds_now();
        let code = self.generate_totp_code(&entry, now)?;
        Ok(Some(NativeOtpCodePreview {
            code: code.code,
            otp_type: "totp".to_string(),
            period: code.period,
            time_step: Some(code.time_step),
        }))
    }
}

impl SshOtpProvider for NativeOtpProvider {
    fn request_otp_code(&self, otp_id: &str) -> Result<Option<String>, String> {
        let Some(entry) = self.load_entry(otp_id)? else {
            return Ok(None);
        };
        if entry.otp_type.eq_ignore_ascii_case("hotp") {
            let code = self.generate_hotp_code(&entry)?;
            self.increment_counter(otp_id)?;
            return Ok(Some(code));
        }

        let mut now = unix_seconds_now();
        let mut code = self.generate_totp_code(&entry, now)?;
        if self.has_used_totp_code(otp_id, &code)? {
            let wait = seconds_until_next_totp_step(now, code.period);
            // A long silent wait leaves the connection looking stuck; returning no code
            // hands the round to the interactive prompt, which shows the countdown.
            if wait > MAX_SILENT_TOTP_REUSE_WAIT_SECS {
                return Ok(None);
            }
            std::thread::sleep(Duration::from_secs(wait));
            now = unix_seconds_now();
            code = self.generate_totp_code(&entry, now)?;
        }
        self.record_totp_code(otp_id, &code)?;
        Ok(Some(code.code))
    }
}

fn otp_material(
    entry: &DecryptedOtpEntry,
) -> Result<(nyaterm_otp::Algorithm, nyaterm_otp::Secret, u8), String> {
    let secret = entry
        .secret
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("OTP entry '{}' has no secret", entry.id))?;
    let algorithm = match entry.algorithm.as_str() {
        "SHA256" => nyaterm_otp::Algorithm::SHA256,
        "SHA512" => nyaterm_otp::Algorithm::SHA512,
        _ => nyaterm_otp::Algorithm::SHA1,
    };
    let secret = nyaterm_otp::Secret::from_base32(secret)
        .map_err(|error| format!("invalid OTP secret for '{}': {error:?}", entry.id))?;
    let digits = if entry.digits > 0 { entry.digits } else { 6 };
    Ok((algorithm, secret, digits))
}

pub(in crate::features) fn unix_seconds_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn seconds_until_next_totp_step(now: u64, period: u64) -> u64 {
    let period = period.max(1);
    let remaining = period - (now % period);
    remaining.max(1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum HostKeyPromptIssue {
    Unknown,
    Changed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum HostKeyPromptChoice {
    Accept,
    Reject,
}

#[derive(Debug, Clone)]
pub(in crate::features) struct HostKeyPromptRequest {
    pub(in crate::features) id: String,
    pub(in crate::features) host_key: SshHostKey,
    pub(in crate::features) issue: HostKeyPromptIssue,
    pub(in crate::features) response_tx: mpsc::Sender<HostKeyPromptChoice>,
}

#[derive(Debug, Default)]
pub(in crate::features) struct HostKeyPromptBroker {
    pending: Arc<Mutex<VecDeque<HostKeyPromptRequest>>>,
    cancelled: Arc<Mutex<Vec<String>>>,
    attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    /// Signalled after a transport thread enqueues, so activation does not
    /// have to be polled. `Option` because the brokers are `Default`-built,
    /// including in tests that drive them without a wake at all.
    wake: Arc<Mutex<Option<EventWake>>>,
}

impl HostKeyPromptBroker {
    pub(in crate::features) fn for_attempt(
        &self,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    ) -> Self {
        Self {
            pending: self.pending.clone(),
            cancelled: self.cancelled.clone(),
            wake: self.wake.clone(),
            attempt,
        }
    }
    pub(in crate::features) fn take_cancelled(&self) -> Vec<String> {
        self.cancelled
            .lock()
            .map(|mut ids| std::mem::take(&mut *ids))
            .unwrap_or_default()
    }
    fn receive<T>(&self, id: String, receiver: &mpsc::Receiver<T>) -> Result<T, String> {
        let result = self.attempt.receive(receiver, Duration::from_secs(300));
        if result.is_err() {
            if let Ok(mut pending) = self.pending.lock() {
                pending.retain(|request| request.id != id);
            }
            if let Ok(mut cancelled) = self.cancelled.lock() {
                cancelled.push(id);
            }
            self.signal_wake();
        }
        result
    }

    pub(in crate::features) fn set_wake(&self, wake: EventWake) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(wake);
        }
    }

    fn signal_wake(&self) {
        if let Ok(slot) = self.wake.lock()
            && let Some(wake) = slot.as_ref()
        {
            wake.signal(ANY_INTEREST);
        }
    }

    fn request_decision(
        &self,
        host_key: SshHostKey,
        issue: HostKeyPromptIssue,
    ) -> Result<HostKeyPromptChoice, String> {
        self.attempt.check()?;
        let id = format!(
            "{}-{}",
            uuid_like_prompt_id(&host_key),
            nyaterm_core::uuid()
        );
        let (response_tx, response_rx) = mpsc::channel();
        let request = HostKeyPromptRequest {
            id: id.clone(),
            host_key,
            issue,
            response_tx,
        };
        self.pending
            .lock()
            .map_err(|_| "host-key prompt queue is poisoned".to_string())?
            .push_back(request);
        self.signal_wake();

        self.receive(id, &response_rx)
    }

    pub(in crate::features) fn pop_pending(&self) -> Option<HostKeyPromptRequest> {
        self.pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.pop_front())
    }

    pub(in crate::features) fn has_pending(&self) -> bool {
        self.pending
            .lock()
            .ok()
            .is_some_and(|pending| !pending.is_empty())
    }
}

#[derive(Debug)]
pub(in crate::features) enum CredentialPromptRequest {
    Failed {
        id: String,
        host: String,
        port: u16,
        messages: nyaterm_transport::ssh_authentication::SshAuthMessages,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    },
    Authentication {
        id: String,
        request: SshAuthenticationRequest,
        context: Arc<RuntimeAuthenticationContext>,
        response_tx: mpsc::Sender<Option<SshAuthenticationResponse>>,
    },
    Authenticated {
        id: String,
        saves: Vec<PreparedCredentialSave>,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    },
    Secret {
        id: String,
        prompt: SshCredentialPrompt,
        response_tx: mpsc::Sender<Option<String>>,
    },
    KeyboardInteractive {
        id: String,
        request: SshKeyboardInteractiveRequest,
        response_tx: mpsc::Sender<Option<Vec<String>>>,
    },
}

impl CredentialPromptRequest {
    fn id(&self) -> &str {
        match self {
            Self::Failed { id, .. }
            | Self::Secret { id, .. }
            | Self::KeyboardInteractive { id, .. }
            | Self::Authentication { id, .. }
            | Self::Authenticated { id, .. } => id,
        }
    }
}

#[derive(Clone)]
pub(in crate::features) struct CredentialPromptState {
    pub(in crate::features) id: String,
    pub(in crate::features) prompt: SshCredentialPrompt,
    pub(in crate::features) response_tx: CredentialResponseSender,
    pub(in crate::features) authentication: Option<RuntimeAuthenticationForm>,
    pub(in crate::features) value: String,
}

impl std::fmt::Debug for CredentialPromptState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CredentialPromptState")
            .field("id", &self.id)
            .field("prompt", &self.prompt)
            .field("value", &"[REDACTED]")
            .finish_non_exhaustive()
    }
}

#[derive(Clone)]
pub(in crate::features) struct KeyboardInteractivePromptState {
    pub(in crate::features) id: String,
    pub(in crate::features) request: SshKeyboardInteractiveRequest,
    pub(in crate::features) response_tx: mpsc::Sender<Option<Vec<String>>>,
    pub(in crate::features) responses: Vec<String>,
    pub(in crate::features) focused_index: usize,
    pub(in crate::features) otp_code: Option<String>,
    pub(in crate::features) otp_type: Option<String>,
    pub(in crate::features) otp_period: u64,
    pub(in crate::features) otp_time_step: Option<u64>,
    pub(in crate::features) otp_error: Option<String>,
}

impl KeyboardInteractivePromptState {
    pub(in crate::features) fn can_submit(&self) -> bool {
        !self.request.password_change
            || matches!(self.responses.as_slice(),
            [new, confirmation] if !new.is_empty() && new == confirmation)
    }
}

impl std::fmt::Debug for KeyboardInteractivePromptState {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("KeyboardInteractivePromptState")
            .field("id", &self.id)
            .field("request", &self.request)
            .field("response_count", &self.responses.len())
            .field("focused_index", &self.focused_index)
            .field("otp_type", &self.otp_type)
            .field("otp_period", &self.otp_period)
            .field("otp_time_step", &self.otp_time_step)
            .field("otp_error", &self.otp_error)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub(in crate::features) struct CredentialPromptBroker {
    auth_context: Option<Arc<RuntimeAuthenticationContext>>,
    pending: Arc<Mutex<VecDeque<CredentialPromptRequest>>>,
    cancelled: Arc<Mutex<Vec<String>>>,
    attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    /// Signalled after a transport thread enqueues, so activation does not
    /// have to be polled. `Option` because the brokers are `Default`-built,
    /// including in tests that drive them without a wake at all.
    wake: Arc<Mutex<Option<EventWake>>>,
}

impl CredentialPromptBroker {
    pub(in crate::features) fn for_attempt(
        &self,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    ) -> Self {
        Self {
            auth_context: Some(Arc::new(
                self.auth_context
                    .as_deref()
                    .map(|context| context.for_attempt(attempt.clone()))
                    .unwrap_or_else(|| {
                        RuntimeAuthenticationContext::default().for_attempt(attempt.clone())
                    }),
            )),
            pending: self.pending.clone(),
            cancelled: self.cancelled.clone(),
            wake: self.wake.clone(),
            attempt,
        }
    }
    pub(in crate::features) fn for_connection(
        &self,
        snapshot: Option<RuntimeConnectionSnapshot>,
        account_id: Option<String>,
        key_id: Option<String>,
        key_material: Option<nyaterm_transport::SshKeyAuthConfig>,
    ) -> Self {
        let mut broker = self.for_attempt(self.attempt.clone());
        broker.auth_context = Some(Arc::new(RuntimeAuthenticationContext::new(
            snapshot,
            account_id,
            key_id,
            key_material,
            self.attempt.clone(),
        )));
        broker
    }

    pub(in crate::features) fn take_cancelled(&self) -> Vec<String> {
        self.cancelled
            .lock()
            .map(|mut ids| std::mem::take(&mut *ids))
            .unwrap_or_default()
    }
    fn receive<T>(&self, id: String, receiver: &mpsc::Receiver<T>) -> Result<T, String> {
        let result = self.attempt.receive(receiver, Duration::from_secs(300));
        if result.is_err() {
            if let Ok(mut pending) = self.pending.lock() {
                pending.retain(|request| request.id() != id);
            }
            if let Ok(mut cancelled) = self.cancelled.lock() {
                cancelled.push(id);
            }
            self.signal_wake();
        }
        result
    }

    pub(in crate::features) fn set_wake(&self, wake: EventWake) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(wake);
        }
    }

    fn signal_wake(&self) {
        if let Ok(slot) = self.wake.lock()
            && let Some(wake) = slot.as_ref()
        {
            wake.signal(ANY_INTEREST);
        }
    }

    fn request_secret(&self, prompt: SshCredentialPrompt) -> Result<Option<String>, String> {
        self.attempt.check()?;
        let id = format!("{}-{}", credential_prompt_id(&prompt), nyaterm_core::uuid());
        let (response_tx, response_rx) = mpsc::channel();
        let request = CredentialPromptRequest::Secret {
            id: id.clone(),
            prompt,
            response_tx,
        };
        self.pending
            .lock()
            .map_err(|_| "credential prompt queue is poisoned".to_string())?
            .push_back(request);
        self.signal_wake();

        self.receive(id, &response_rx)
    }

    fn request_keyboard_interactive(
        &self,
        request: SshKeyboardInteractiveRequest,
    ) -> Result<Option<Vec<String>>, String> {
        self.attempt.check()?;
        let id = format!(
            "{}-{}",
            keyboard_interactive_prompt_id(&request),
            nyaterm_core::uuid()
        );
        let (response_tx, response_rx) = mpsc::channel();
        let queued = CredentialPromptRequest::KeyboardInteractive {
            id: id.clone(),
            request,
            response_tx,
        };
        self.pending
            .lock()
            .map_err(|_| "credential prompt queue is poisoned".to_string())?
            .push_back(queued);
        self.signal_wake();

        self.receive(id, &response_rx)
    }

    pub(in crate::features) fn pop_completed(&self) -> Option<CredentialPromptRequest> {
        let mut pending = self.pending.lock().ok()?;
        let index = pending
            .iter()
            .position(|request| matches!(request, CredentialPromptRequest::Authenticated { .. }))?;
        pending.remove(index)
    }

    pub(in crate::features) fn pop_pending(&self) -> Option<CredentialPromptRequest> {
        self.pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.pop_front())
    }

    pub(in crate::features) fn has_pending(&self) -> bool {
        self.pending
            .lock()
            .ok()
            .is_some_and(|pending| !pending.is_empty())
    }
}

impl SshCredentialProvider for CredentialPromptBroker {
    fn for_attempt(
        &self,
        attempt: nyaterm_transport::connection_attempt::ConnectionAttempt,
    ) -> Option<Arc<dyn SshCredentialProvider>> {
        Some(Arc::new(CredentialPromptBroker::for_attempt(self, attempt)))
    }

    fn request_secret(&self, prompt: &SshCredentialPrompt) -> Result<Option<String>, String> {
        CredentialPromptBroker::request_secret(self, prompt.clone())
    }

    fn request_authentication(
        &self,
        request: &SshAuthenticationRequest,
    ) -> Result<Option<SshAuthenticationResponse>, String> {
        self.attempt.check()?;
        let context = self.auth_context.clone().unwrap_or_default();
        context.begin_request(
            request.key_response_id.as_deref(),
            &request.accepted_response_ids,
        );
        let id = nyaterm_core::uuid();
        let (response_tx, response_rx) = mpsc::channel();
        self.pending
            .lock()
            .map_err(|_| "credential prompt queue is poisoned")?
            .push_back(CredentialPromptRequest::Authentication {
                id: id.clone(),
                request: request.clone(),
                context,
                response_tx,
            });
        self.signal_wake();
        self.receive(id, &response_rx)
    }

    fn authentication_failed(
        &self,
        host: &str,
        port: u16,
        messages: nyaterm_transport::ssh_authentication::SshAuthMessages,
    ) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.push_back(CredentialPromptRequest::Failed {
                id: nyaterm_core::uuid(),
                host: host.to_owned(),
                port,
                messages,
                attempt: self.attempt.clone(),
            });
        }
        self.signal_wake();
    }

    fn authentication_finished(&self, responses: Option<&[String]>) {
        let Some(context) = &self.auth_context else {
            return;
        };
        let saves = context.finish(responses);
        if !saves.is_empty() {
            if let Ok(mut pending) = self.pending.lock() {
                pending.push_back(CredentialPromptRequest::Authenticated {
                    id: nyaterm_core::uuid(),
                    saves,
                    attempt: self.attempt.clone(),
                });
            }
            self.signal_wake();
        }
    }

    fn request_keyboard_interactive(
        &self,
        request: &SshKeyboardInteractiveRequest,
    ) -> Result<Option<Vec<String>>, String> {
        CredentialPromptBroker::request_keyboard_interactive(self, request.clone())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum AgentPromptState {
    Pending,
    Failed,
    Resolved,
}

#[derive(Debug, Clone)]
pub(in crate::features) struct AgentPromptSnapshot {
    pub(in crate::features) prompt: SshAgentPrompt,
    pub(in crate::features) state: AgentPromptState,
}

#[derive(Debug, Clone)]
pub(in crate::features) struct AgentPromptRequest {
    pub(in crate::features) id: String,
    pub(in crate::features) prompt: SshAgentPrompt,
    pub(in crate::features) response_tx: mpsc::Sender<SshAgentPromptAction>,
    _ui_lease: AgentPromptUiLease,
    pub(in crate::features) native_parent: Arc<std::sync::atomic::AtomicUsize>,
    state: Arc<Mutex<AgentPromptSnapshot>>,
}

/// 记录 UI 侧请求是否仍有所有者。
///
/// 传输侧会保留一个 `Sender`，用于认证成功或取消时唤醒等待线程；仅依赖
/// `Sender` 断开无法发现 UI 已销毁请求。因此每个 UI 请求克隆共享一个引用计数，
/// 最后一个 UI 所有者释放时主动发送取消动作，确保后台认证不会悬挂到超时。
#[derive(Debug)]
struct AgentPromptUiLease {
    owners: Arc<std::sync::atomic::AtomicUsize>,
    cancel_tx: mpsc::Sender<SshAgentPromptAction>,
}

impl AgentPromptUiLease {
    fn new(cancel_tx: &mpsc::Sender<SshAgentPromptAction>) -> Self {
        Self {
            owners: Arc::new(std::sync::atomic::AtomicUsize::new(1)),
            cancel_tx: cancel_tx.clone(),
        }
    }
}

impl Clone for AgentPromptUiLease {
    fn clone(&self) -> Self {
        self.owners.fetch_add(1, Ordering::Relaxed);
        Self {
            owners: Arc::clone(&self.owners),
            cancel_tx: self.cancel_tx.clone(),
        }
    }
}

impl Drop for AgentPromptUiLease {
    fn drop(&mut self) {
        if self.owners.fetch_sub(1, Ordering::AcqRel) == 1 {
            let _ = self.cancel_tx.send(SshAgentPromptAction::Cancel);
        }
    }
}

impl AgentPromptRequest {
    pub(in crate::features) fn snapshot(&self) -> AgentPromptSnapshot {
        self.state
            .lock()
            .map(|state| state.clone())
            .unwrap_or_else(|_| AgentPromptSnapshot {
                prompt: self.prompt.clone(),
                // 锁已中毒时无法再安全地等待用户操作，按已解决处理以
                // 关闭提示并阻止认证请求永久悬挂。
                state: AgentPromptState::Resolved,
            })
    }

    pub(in crate::features) fn is_resolved(&self) -> bool {
        self.snapshot().state == AgentPromptState::Resolved
    }

    pub(in crate::features) fn target(&self) -> String {
        format!(
            "{}@{}:{}",
            self.prompt.username, self.prompt.host, self.prompt.port
        )
    }
}

pub(in crate::features) struct AgentPromptSession {
    id: String,
    pending: Weak<Mutex<VecDeque<AgentPromptRequest>>>,
    state: Arc<Mutex<AgentPromptSnapshot>>,
    response_tx: mpsc::Sender<SshAgentPromptAction>,
    response_rx: Mutex<mpsc::Receiver<SshAgentPromptAction>>,
    changed: Arc<AtomicBool>,
    wake: Option<EventWake>,
    finished: AtomicBool,
    native_parent: Arc<std::sync::atomic::AtomicUsize>,
}

impl AgentPromptSession {
    fn wait_action_with_timeout(&self, timeout: Duration) -> Result<SshAgentPromptAction, String> {
        self.response_rx
            .lock()
            .map_err(|_| "SSH Agent prompt response is poisoned".to_string())?
            .recv_timeout(timeout)
            .map_err(|_| "SSH Agent prompt timed out".to_string())
    }
}

impl TransportSshAgentPromptRequest for AgentPromptSession {
    fn try_action(&self) -> Result<Option<SshAgentPromptAction>, String> {
        match self
            .response_rx
            .lock()
            .map_err(|_| "prompt response poisoned".to_string())?
            .try_recv()
        {
            Ok(action) => Ok(Some(action)),
            Err(mpsc::TryRecvError::Empty) => Ok(None),
            Err(mpsc::TryRecvError::Disconnected) => Ok(Some(SshAgentPromptAction::Cancel)),
        }
    }
    fn native_parent_window(&self) -> Option<usize> {
        let handle = self.native_parent.load(Ordering::Acquire);
        (handle != 0).then_some(handle)
    }
    fn update_pending(&self, prompt: &SshAgentPrompt) -> Result<(), String> {
        let mut state = self
            .state
            .lock()
            .map_err(|_| "prompt state poisoned".to_string())?;
        if !self.finished.load(Ordering::Acquire) && state.state != AgentPromptState::Resolved {
            state.prompt = prompt.clone();
            self.changed.store(true, Ordering::Release);
            if let Some(wake) = &self.wake {
                wake.signal(ANY_INTEREST);
            }
        }
        Ok(())
    }

    fn wait_action(&self) -> Result<SshAgentPromptAction, String> {
        self.wait_action_with_timeout(Duration::from_secs(300))
    }

    fn mark_failed(&self, prompt: &SshAgentPrompt) -> Result<(), String> {
        if self.finished.load(Ordering::Acquire) {
            return Ok(());
        }
        let mut state = self
            .state
            .lock()
            .map_err(|_| "SSH Agent prompt state is poisoned".to_string())?;
        if state.state != AgentPromptState::Resolved {
            state.prompt = prompt.clone();
            state.state = AgentPromptState::Failed;
            self.changed.store(true, Ordering::Release);
            if let Some(wake) = self.wake.as_ref() {
                wake.signal(ANY_INTEREST);
            }
        }
        Ok(())
    }

    fn finish(&self) {
        if self.finished.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Ok(mut state) = self.state.lock() {
            state.state = AgentPromptState::Resolved;
        }
        if let Some(pending) = self.pending.upgrade()
            && let Ok(mut pending) = pending.lock()
        {
            pending.retain(|request| request.id != self.id);
        }
        self.changed.store(true, Ordering::Release);
        if let Some(wake) = self.wake.as_ref() {
            wake.signal(ANY_INTEREST);
        }
        let _ = self.response_tx.send(SshAgentPromptAction::Cancel);
    }
}

impl Drop for AgentPromptSession {
    fn drop(&mut self) {
        // 丢弃传输侧请求时也必须清理队列，避免界面残留无法响应的提示。
        self.finish();
    }
}

#[derive(Debug)]
pub(in crate::features) struct AgentPromptBroker {
    pending: Arc<Mutex<VecDeque<AgentPromptRequest>>>,
    changed: Arc<AtomicBool>,
    /// Signalled after a transport thread enqueues, so activation does not
    /// have to be polled. `Option` because the brokers are `Default`-built,
    /// including in tests that drive them without a wake at all.
    wake: Mutex<Option<EventWake>>,
}

impl Default for AgentPromptBroker {
    fn default() -> Self {
        Self {
            pending: Arc::new(Mutex::new(VecDeque::new())),
            changed: Arc::new(AtomicBool::new(false)),
            wake: Mutex::new(None),
        }
    }
}

impl AgentPromptBroker {
    pub(in crate::features) fn set_wake(&self, wake: EventWake) {
        if let Ok(mut slot) = self.wake.lock() {
            *slot = Some(wake);
        }
    }

    fn wake_snapshot(&self) -> Option<EventWake> {
        self.wake.lock().ok().and_then(|wake| wake.clone())
    }

    fn signal_wake(&self) {
        if let Some(wake) = self.wake_snapshot() {
            wake.signal(ANY_INTEREST);
        }
    }

    fn request_action(&self, prompt: SshAgentPrompt) -> Result<SshAgentPromptAction, String> {
        self.request_action_with_timeout(prompt, Duration::from_secs(300))
    }

    fn request_action_with_timeout(
        &self,
        prompt: SshAgentPrompt,
        timeout: Duration,
    ) -> Result<SshAgentPromptAction, String> {
        let session = self.begin_prompt(&prompt)?;
        let result = session.wait_action_with_timeout(timeout);
        session.finish();
        result
    }

    pub(in crate::features) fn begin_prompt(
        &self,
        prompt: &SshAgentPrompt,
    ) -> Result<Arc<AgentPromptSession>, String> {
        let (response_tx, response_rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(AgentPromptSnapshot {
            prompt: prompt.clone(),
            state: AgentPromptState::Pending,
        }));
        let native_parent = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let request = AgentPromptRequest {
            id: agent_prompt_id(),
            prompt: prompt.clone(),
            response_tx: response_tx.clone(),
            _ui_lease: AgentPromptUiLease::new(&response_tx),
            native_parent: native_parent.clone(),
            state: Arc::clone(&state),
        };
        let id = request.id.clone();
        self.pending
            .lock()
            .map_err(|_| "SSH Agent prompt queue is poisoned".to_string())?
            .push_back(request);
        self.changed.store(true, Ordering::Release);
        self.signal_wake();
        Ok(Arc::new(AgentPromptSession {
            id,
            pending: Arc::downgrade(&self.pending),
            state,
            response_tx,
            response_rx: Mutex::new(response_rx),
            changed: Arc::clone(&self.changed),
            wake: self.wake_snapshot(),
            finished: AtomicBool::new(false),
            native_parent,
        }))
    }

    pub(in crate::features) fn has_ready(&self) -> bool {
        self.pending.lock().ok().is_some_and(|queue| {
            queue.iter().any(|request| {
                !request.is_resolved()
                    && request.snapshot().prompt.phase
                        != nyaterm_transport::SshAgentPromptPhase::SecurityKeyQueued
            })
        })
    }
    pub(in crate::features) fn requeue(&self, request: AgentPromptRequest) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.push_back(request);
        }
    }
    pub(in crate::features) fn pop_pending(&self) -> Option<AgentPromptRequest> {
        let mut pending = self.pending.lock().ok()?;
        loop {
            let index = pending
                .iter()
                .position(|request| {
                    !request.is_resolved()
                        && request.snapshot().prompt.phase
                            != nyaterm_transport::SshAgentPromptPhase::SecurityKeyQueued
                })
                .unwrap_or(0);
            let request = pending.remove(index)?;
            if !request.is_resolved() {
                return Some(request);
            }
        }
    }

    pub(in crate::features) fn has_pending(&self) -> bool {
        self.pending
            .lock()
            .ok()
            .is_some_and(|pending| pending.iter().any(|request| !request.is_resolved()))
    }

    pub(in crate::features) fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }
}

impl SshAgentPromptProvider for AgentPromptBroker {
    fn request_action(&self, prompt: &SshAgentPrompt) -> Result<SshAgentPromptAction, String> {
        AgentPromptBroker::request_action(self, prompt.clone())
    }

    fn begin_request(
        &self,
        prompt: &SshAgentPrompt,
    ) -> Result<Option<Arc<dyn TransportSshAgentPromptRequest>>, String> {
        Ok(Some(self.begin_prompt(prompt)?))
    }
}

fn agent_prompt_id() -> String {
    format!("agent-{}", nyaterm_core::uuid())
}

#[cfg(test)]
mod prompt_state_debug_tests {
    use super::{
        AgentPromptBroker, AgentPromptState, CredentialPromptState, KeyboardInteractivePromptState,
        NativeOtpCodePreview, NativeOtpProvider, TotpUseRecord, TransportSshAgentPromptRequest,
    };
    use nyaterm_transport::{
        SshAgentPrompt, SshAgentPromptAction, SshAgentPromptPhase, SshCredentialPrompt,
        SshCredentialPromptKind, SshCredentialPromptReason, SshKeyboardInteractivePrompt,
        SshKeyboardInteractiveRequest,
    };
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use crate::test_support::{TestConfigDir, blocking_test_store};

    #[test]
    fn otp_preview_validity_tracks_totp_boundaries_but_not_hotp_time() {
        let mut preview = NativeOtpCodePreview {
            code: String::new(),
            otp_type: "totp".into(),
            period: 30,
            time_step: Some(42),
        };
        assert!(preview.is_current_at(1260));
        assert!(preview.is_current_at(1289));
        assert!(!preview.is_current_at(1290));
        assert!(!preview.is_current_at(1259));
        preview.period = 0;
        assert!(!preview.is_current_at(1260));
        preview.otp_type = "hotp".into();
        preview.time_step = None;
        assert!(preview.is_current_at(u64::MAX));
    }

    fn agent_prompt() -> SshAgentPrompt {
        SshAgentPrompt {
            host: "example.com".to_string(),
            port: 22,
            username: "alice".to_string(),
            connection_name: "Example".to_string(),
            phase: SshAgentPromptPhase::Sign,
            attempt: 1,
            message: "approve hardware key".to_string(),
        }
    }

    #[test]
    fn agent_prompt_broker_delivers_retry_action() {
        let broker = Arc::new(AgentPromptBroker::default());
        let worker = {
            let broker = Arc::clone(&broker);
            std::thread::Builder::new()
                .name("nyaterm-agent-prompt-test".to_string())
                .spawn(move || broker.request_action(agent_prompt()))
                .expect("spawn agent prompt test worker")
        };
        let request = loop {
            if let Some(request) = broker.pop_pending() {
                break request;
            }
            std::thread::yield_now();
        };
        request
            .response_tx
            .send(SshAgentPromptAction::Retry)
            .expect("send retry action");
        assert_eq!(
            worker.join().expect("join prompt worker"),
            Ok(SshAgentPromptAction::Retry)
        );
    }

    #[test]
    fn agent_prompt_broker_removes_timed_out_request() {
        let broker = AgentPromptBroker::default();
        let result = broker.request_action_with_timeout(agent_prompt(), Duration::from_millis(1));
        assert_eq!(result, Err("SSH Agent prompt timed out".to_string()));
        assert!(!broker.has_pending());
    }

    #[test]
    fn agent_prompt_request_transitions_from_pending_to_failed_and_resolved() {
        let broker = AgentPromptBroker::default();
        let session = broker
            .begin_prompt(&agent_prompt())
            .expect("begin agent prompt");
        let request = broker.pop_pending().expect("pending agent prompt");
        assert_eq!(request.snapshot().state, AgentPromptState::Pending);

        let failed_prompt = SshAgentPrompt {
            phase: SshAgentPromptPhase::Sign,
            message: "SSH Agent signing failed".to_string(),
            ..agent_prompt()
        };
        session
            .mark_failed(&failed_prompt)
            .expect("mark agent prompt failed");
        assert_eq!(request.snapshot().state, AgentPromptState::Failed);
        session.finish();
        assert_eq!(request.snapshot().state, AgentPromptState::Resolved);
    }

    #[test]
    fn dropping_the_last_ui_request_cancels_the_transport_waiter() {
        let broker = AgentPromptBroker::default();
        let session = broker
            .begin_prompt(&agent_prompt())
            .expect("begin agent prompt");
        let request = broker.pop_pending().expect("pending agent prompt");
        std::thread::scope(|scope| {
            let waiter_session = Arc::clone(&session);
            let waiter = scope.spawn(move || waiter_session.wait_action());

            drop(request);

            assert_eq!(
                waiter.join().expect("join transport waiter"),
                Ok(SshAgentPromptAction::Cancel)
            );
        });
        session.finish();
    }

    #[test]
    fn identical_agent_prompts_receive_unique_ids() {
        let broker = AgentPromptBroker::default();
        let first_session = broker
            .begin_prompt(&agent_prompt())
            .expect("begin first prompt");
        let first = broker.pop_pending().expect("first pending prompt");
        let second_session = broker
            .begin_prompt(&agent_prompt())
            .expect("begin second prompt");
        let second = broker.pop_pending().expect("second pending prompt");

        assert_ne!(first.id, second.id);
        first_session.finish();
        second_session.finish();
        assert!(!broker.has_pending());
    }

    #[test]
    fn credential_prompt_debug_redacts_the_response() {
        let (response_tx, _) = mpsc::channel();
        let state = CredentialPromptState {
            id: "credential-1".to_string(),
            prompt: SshCredentialPrompt {
                host: "example.com".to_string(),
                port: 22,
                username: "alice".to_string(),
                connection_name: "Example".to_string(),
                kind: SshCredentialPromptKind::Password,
                reason: SshCredentialPromptReason::MissingPassword,
                attempt: 1,
                prompt_text: None,
                echo: false,
            },
            response_tx: response_tx.into(),
            authentication: None,
            value: "credential-secret".to_string(),
        };

        let debug = format!("{state:?}");
        assert!(!debug.contains("credential-secret"));
        assert!(debug.contains("[REDACTED]"));
    }

    #[test]
    fn keyboard_interactive_debug_redacts_responses_and_otp_codes() {
        let (response_tx, _) = mpsc::channel();
        let state = KeyboardInteractivePromptState {
            id: "interactive-1".to_string(),
            request: SshKeyboardInteractiveRequest {
                server: Default::default(),
                password_change: false,
                host: "example.com".to_string(),
                port: 22,
                username: "alice".to_string(),
                connection_name: "Example".to_string(),
                name: "Verification".to_string(),
                instructions: String::new(),
                round: 1,
                prompts: vec![SshKeyboardInteractivePrompt {
                    prompt: "Code:".to_string(),
                    echo: false,
                }],
                otp_id: None,
            },
            response_tx,
            responses: vec!["interactive-secret".to_string()],
            focused_index: 0,
            otp_code: Some("otp-secret".to_string()),
            otp_type: Some("totp".to_string()),
            otp_period: 30,
            otp_time_step: Some(42),
            otp_error: None,
        };

        let debug = format!("{state:?}");
        assert!(!debug.contains("interactive-secret"));
        assert!(!debug.contains("otp-secret"));
        assert!(debug.contains("response_count: 1"));
    }

    #[test]
    fn native_otp_provider_debug_redacts_used_codes() {
        let test_dir = TestConfigDir::new("nyaterm-otp-debug-test");
        let store = blocking_test_store(test_dir.path());
        let provider = NativeOtpProvider::new(store);
        provider
            .used_totp_codes
            .lock()
            .expect("lock used codes")
            .insert(
                "otp-1".to_string(),
                TotpUseRecord {
                    code: "123456".to_string(),
                    time_step: 42,
                },
            );

        let debug = format!("{provider:?}");
        assert!(debug.contains("used_code_count: 1"));
        assert!(!debug.contains("123456"));
        assert!(!debug.contains("otp-1"));
    }
}

#[cfg(test)]
mod attempt_cancellation_tests {
    use super::CredentialPromptBroker;
    use nyaterm_transport::connection_attempt::ConnectionAttempt;
    use nyaterm_transport::{
        SshCredentialPrompt, SshCredentialPromptKind, SshCredentialPromptReason,
    };
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[test]
    fn cancelling_one_attempt_removes_only_its_prompt_and_wakes_the_waiter() {
        let broker = Arc::new(CredentialPromptBroker::default());
        let attempt = ConnectionAttempt::default();
        let scoped = broker.for_attempt(attempt.clone());
        let (result_tx, result_rx) = std::sync::mpsc::channel();
        let worker = crate::thread_owner::spawn_joinable("prompt-cancel-test", move || {
            let result = scoped.request_secret(SshCredentialPrompt {
                host: "example.com".into(),
                port: 22,
                username: "test".into(),
                connection_name: "fixture".into(),
                kind: SshCredentialPromptKind::Password,
                reason: SshCredentialPromptReason::MissingPassword,
                attempt: 1,
                prompt_text: None,
                echo: false,
            });
            let _ = result_tx.send(result);
        })
        .unwrap();
        let deadline = Instant::now() + Duration::from_secs(2);
        while !broker.has_pending() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(broker.has_pending());
        attempt.cancel();
        worker.join().unwrap();
        assert!(result_rx.recv().unwrap().is_err());
        assert!(!broker.has_pending());
        assert_eq!(broker.take_cancelled().len(), 1);
    }
}

#[cfg(test)]
mod runtime_authentication_tests;

#[cfg(test)]
mod hardware_prompt_tests {
    use super::{AgentPromptBroker, AgentPromptState};
    use nyaterm_transport::{
        SshAgentPrompt, SshAgentPromptAction, SshAgentPromptPhase, SshAgentPromptRequest,
    };

    fn prompt(phase: SshAgentPromptPhase) -> SshAgentPrompt {
        SshAgentPrompt {
            host: "fixture.invalid".into(),
            port: 22,
            username: "fixture".into(),
            connection_name: "fixture".into(),
            phase,
            attempt: 1,
            message: String::new(),
        }
    }
    #[test]
    fn active_hardware_request_precedes_queued_requests_without_becoming_failed() {
        let broker = AgentPromptBroker::default();
        let queued = broker
            .begin_prompt(&prompt(SshAgentPromptPhase::SecurityKeyQueued))
            .unwrap();
        let active = broker
            .begin_prompt(&prompt(SshAgentPromptPhase::SecurityKeyQueued))
            .unwrap();
        active
            .update_pending(&prompt(SshAgentPromptPhase::SecurityKeyTouch))
            .unwrap();
        assert!(broker.has_ready());
        let visible = broker.pop_pending().unwrap();
        assert_eq!(
            visible.snapshot().prompt.phase,
            SshAgentPromptPhase::SecurityKeyTouch
        );
        assert_eq!(visible.snapshot().state, AgentPromptState::Pending);
        assert!(active.try_action().unwrap().is_none());
        visible
            .response_tx
            .send(SshAgentPromptAction::Cancel)
            .unwrap();
        assert_eq!(
            active.try_action().unwrap(),
            Some(SshAgentPromptAction::Cancel)
        );
        active.finish();
        assert!(visible.is_resolved());
        let visible_queued = broker.pop_pending().unwrap();
        queued.finish();
        assert!(visible_queued.is_resolved());
        assert!(!broker.has_pending());
    }

    #[test]
    fn closing_hardware_prompt_cancels_its_operation_and_finish_is_idempotent() {
        let broker = AgentPromptBroker::default();
        let request = broker
            .begin_prompt(&prompt(SshAgentPromptPhase::SecurityKeyTouch))
            .unwrap();
        drop(broker.pop_pending().unwrap());
        assert_eq!(
            request.try_action().unwrap(),
            Some(SshAgentPromptAction::Cancel)
        );
        request.finish();
        request.finish();
        assert!(!broker.has_pending());
    }
}
