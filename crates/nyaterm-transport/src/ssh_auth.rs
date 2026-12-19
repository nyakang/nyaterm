//! SSH authentication: key, password, keyboard-interactive and OTP prompts.
//!
//! Authentication selections remain scoped to one dial attempt. Persistence is
//! notified only after all required authentication factors have succeeded.

mod messages;
use messages::display_text;
pub(crate) use messages::{AuthReceiver, AuthSession};

use std::sync::Arc;
use std::time::{Duration, Instant};

use russh::keys::PrivateKeyWithHashAlg;
use russh::{MethodKind, client};

use super::{
    SshAgentPrompt, SshAgentPromptAction, SshAgentPromptPhase, SshAgentPromptRequest,
    SshClientHandler, SshCredentialPrompt, SshCredentialPromptKind, SshCredentialPromptReason,
    SshKeyAuthConfig, SshKeyboardInteractivePrompt, SshKeyboardInteractiveRequest,
    SshSessionConfig,
};
use crate::ssh_agent::connect_agent_client_with_environment_until;
use crate::ssh_authentication::{
    SshAuthenticationMaterial, SshAuthenticationMethod, SshAuthenticationRequest,
    SshAuthenticationResponse, SshAuthenticationStage,
};
use crate::{ShellEnvironmentCache, ssh_agent::AGENT_CONNECTION_TIMEOUT};

/// 标记用户选择了重试，调用方需要重新建立 SSH 传输。
#[derive(Debug)]
pub(super) struct SshAgentRetry;

impl std::fmt::Display for SshAgentRetry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("SSH Agent authentication retry requested")
    }
}

impl std::error::Error for SshAgentRetry {}

pub(super) fn is_agent_retry(error: &anyhow::Error) -> bool {
    error.downcast_ref::<SshAgentRetry>().is_some()
}

struct AgentPromptFinishGuard(Arc<dyn SshAgentPromptRequest>);

impl Drop for AgentPromptFinishGuard {
    fn drop(&mut self) {
        // 传输 Future 被取消时也必须完成 UI 请求，避免界面永久等待。
        self.0.finish();
    }
}

struct AuthenticationFinishGuard {
    provider: Option<Arc<dyn crate::SshCredentialProvider>>,
    responses: Vec<String>,
    selected_password: bool,
    succeeded: bool,
}

impl Drop for AuthenticationFinishGuard {
    fn drop(&mut self) {
        if let Some(provider) = &self.provider {
            provider.authentication_finished(self.succeeded.then_some(self.responses.as_slice()));
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("SSH authentication rejected by server")]
struct AuthenticationRejected {
    methods: Vec<MethodKind>,
    password_accepted: bool,
    password_sent: bool,
}

pub(super) async fn authenticate_ssh(
    handle: &mut client::Handle<SshClientHandler>,
    auth: &AuthSession<'_>,
    agent_attempt: u32,
    shell_environment: Arc<ShellEnvironmentCache>,
) -> anyhow::Result<()> {
    let config = auth.config;
    let mut completion = AuthenticationFinishGuard {
        provider: config.credential_provider.clone(),
        responses: Vec::new(),
        selected_password: false,
        succeeded: false,
    };
    let result = if config.agent_auth {
        authenticate_ssh_agent(handle, auth, agent_attempt, shell_environment).await
    } else {
        authenticate_with_selection(handle, auth, &mut completion).await
    };
    if let Err(error) = result {
        if !config.attempt.is_cancelled()
            && !is_agent_retry(&error)
            && let Some(provider) = &completion.provider
        {
            let messages = auth.take_messages();
            if !messages.is_empty() {
                provider.authentication_failed(&config.host, config.port, messages);
            }
        }
        return Err(error);
    }
    // Never persist an obsolete primary password. A key used before a
    // password change on a separate factor remains eligible for saving.
    if completion.selected_password && auth.changing_password() {
        completion.responses.clear();
    }
    config.attempt.check().map_err(anyhow::Error::msg)?;
    completion.succeeded = true;
    Ok(())
}

fn offered_methods(methods: &[MethodKind]) -> Vec<SshAuthenticationMethod> {
    methods
        .iter()
        .filter_map(|method| match method {
            MethodKind::Password => Some(SshAuthenticationMethod::Password),
            MethodKind::PublicKey => Some(SshAuthenticationMethod::Publickey),
            MethodKind::KeyboardInteractive => Some(SshAuthenticationMethod::KeyboardInteractive),
            _ => None,
        })
        .collect()
}

#[derive(Default)]
struct AuthenticationScope<'a> {
    stage: SshAuthenticationStage,
    accepted_response_ids: &'a [String],
}

fn request_authentication(
    auth: &AuthSession<'_>,
    kind: SshCredentialPromptKind,
    reason: SshCredentialPromptReason,
    attempt: u32,
    methods: Vec<SshAuthenticationMethod>,
    key_response_id: Option<String>,
    scope: AuthenticationScope<'_>,
) -> anyhow::Result<SshAuthenticationResponse> {
    let config = auth.config;
    config.attempt.check().map_err(anyhow::Error::msg)?;
    let provider = config
        .credential_provider
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("SSH runtime credential prompt is unavailable"))?;
    let response = provider
        .request_authentication(&SshAuthenticationRequest {
            server: auth.take_messages(),
            prompt: SshCredentialPrompt {
                host: config.host.clone(),
                port: config.port,
                username: config.username.clone(),
                connection_name: config.name.clone(),
                kind,
                reason,
                attempt,
                prompt_text: None,
                echo: false,
            },
            available_methods: methods,
            stage: scope.stage,
            accepted_response_ids: scope.accepted_response_ids.to_vec(),
            key_response_id,
        })
        .map_err(|error| anyhow::anyhow!("SSH credential prompt failed: {error}"))?
        .ok_or_else(|| anyhow::anyhow!("SSH authentication cancelled"))?;
    config.attempt.check().map_err(anyhow::Error::msg)?;
    Ok(response)
}

async fn authenticate_with_selection(
    handle: &mut client::Handle<SshClientHandler>,
    auth: &AuthSession<'_>,
    completion: &mut AuthenticationFinishGuard,
) -> anyhow::Result<()> {
    let successful_responses = &mut completion.responses;
    let config = auth.config;
    let mut completed_factors = 0;
    let mut selection = config
        .key_auth
        .clone()
        .map(SshAuthenticationMaterial::Key)
        .or_else(|| {
            config
                .password
                .clone()
                .filter(|p| !p.is_empty())
                .map(SshAuthenticationMaterial::Password)
        });
    let mut methods = Vec::new();
    // Probe `none` unless a key is configured. A configured password then knows
    // whether the server offers keyboard-interactive before it is submitted.
    if !matches!(selection, Some(SshAuthenticationMaterial::Key(_))) {
        let probe = tokio::time::timeout(
            Duration::from_secs(30),
            handle.authenticate_none(config.username.clone()),
        )
        .await
        .map_err(|_| anyhow::anyhow!("SSH none authentication timed out"))??;
        match probe {
            client::AuthResult::Success => return Ok(()),
            client::AuthResult::Failure {
                remaining_methods,
                partial_success,
            } => {
                methods = remaining_methods.iter().copied().collect();
                if partial_success {
                    advance_authentication_factor(&mut completed_factors)?;
                    return finish_additional_authentication(
                        handle,
                        auth,
                        methods,
                        successful_responses,
                        &mut completed_factors,
                        0,
                    )
                    .await;
                }
                if config.allow_none_auth {
                    if methods.contains(&MethodKind::KeyboardInteractive) {
                        return finish_keyboard_interactive(
                            handle,
                            auth,
                            None,
                            &mut completed_factors,
                        )
                        .await
                        .map(|_| ());
                    }
                    anyhow::bail!("SSH none authentication rejected by server");
                }
            }
        }
    }
    let mut reason = if methods.contains(&MethodKind::PublicKey)
        && !methods
            .iter()
            .any(|m| matches!(m, MethodKind::Password | MethodKind::KeyboardInteractive))
    {
        SshCredentialPromptReason::PublickeyRequired
    } else {
        SshCredentialPromptReason::MissingPassword
    };
    for attempt in 1..=3 {
        config.attempt.check().map_err(anyhow::Error::msg)?;
        successful_responses.clear();
        let (material, response_id) = match selection.take() {
            Some(material) => (material, None),
            None => {
                let available = offered_methods(&methods);
                if available.is_empty() {
                    anyhow::bail!("Server offers no supported SSH authentication methods");
                }
                let response = request_authentication(
                    auth,
                    SshCredentialPromptKind::Password,
                    reason,
                    attempt,
                    available.clone(),
                    None,
                    AuthenticationScope::default(),
                )?;
                let allowed = match &response.material {
                    SshAuthenticationMaterial::Password(password) => {
                        !password.is_empty()
                            && available.iter().any(|m| {
                                matches!(
                                    m,
                                    SshAuthenticationMethod::Password
                                        | SshAuthenticationMethod::KeyboardInteractive
                                )
                            })
                    }
                    SshAuthenticationMaterial::Key(_) => {
                        available.contains(&SshAuthenticationMethod::Publickey)
                    }
                    SshAuthenticationMaterial::KeyPassphrase(_) => false,
                };
                if !allowed {
                    anyhow::bail!("Invalid SSH authentication selection");
                }
                (response.material, response.response_id)
            }
        };
        if let Some(id) = &response_id {
            successful_responses.push(id.clone());
        }
        let used_key = matches!(&material, SshAuthenticationMaterial::Key(_));
        let password = match &material {
            SshAuthenticationMaterial::Password(p) => Some(p.as_ref()),
            _ => None,
        };
        completion.selected_password = password.is_some();
        // Like OpenSSH, send a password through keyboard-interactive when the
        // server offers it, also when it offers the password method. Some PAM
        // stacks (password plus a TOTP code) close the connection right after a
        // keyboard-interactive login that follows a rejected password attempt.
        let interactive_first =
            password.is_some() && methods.contains(&MethodKind::KeyboardInteractive);
        let result = match &material {
            SshAuthenticationMaterial::Password(_) if interactive_first => None,
            SshAuthenticationMaterial::Password(password) => {
                Some(authenticate_password(handle, auth, password).await?)
            }
            SshAuthenticationMaterial::Key(key) => {
                let key = decode_ssh_key_with_prompt(
                    auth,
                    key,
                    response_id.clone(),
                    successful_responses,
                )?;
                Some(
                    authenticate_ssh_key(
                        handle,
                        config,
                        key,
                        match &material {
                            SshAuthenticationMaterial::Key(k) => k.cert_data.as_deref(),
                            _ => None,
                        },
                    )
                    .await?,
                )
            }
            SshAuthenticationMaterial::KeyPassphrase(_) => {
                anyhow::bail!("Expected password or SSH key")
            }
        };
        let mut remaining = match result {
            None => methods.clone(),
            Some(client::AuthResult::Success) => return Ok(()),
            Some(client::AuthResult::Failure {
                remaining_methods,
                partial_success,
            }) => {
                let remaining = remaining_methods.iter().copied().collect::<Vec<_>>();
                if partial_success {
                    advance_authentication_factor(&mut completed_factors)?;
                    return finish_additional_authentication(
                        handle,
                        auth,
                        remaining,
                        successful_responses,
                        &mut completed_factors,
                        0,
                    )
                    .await;
                }
                remaining
            }
        };
        if remaining.contains(&MethodKind::KeyboardInteractive) {
            let rejection =
                match finish_keyboard_interactive(handle, auth, password, &mut completed_factors)
                    .await
                {
                    Ok(password_used) => {
                        // A rejected credential is eligible only if the successful
                        // interactive fallback actually used it.
                        if used_key || !password_used {
                            successful_responses.clear();
                        }
                        return Ok(());
                    }
                    Err(error) => error.downcast::<AuthenticationRejected>()?,
                };
            remaining = rejection.methods;
            let mut password_attempts = 0;
            // An OTP can complete before the first password submission. Keep
            // the original response ID pending until that password is tried.
            if interactive_first
                && !auth.changing_password()
                && !rejection.password_sent
                && remaining.contains(&MethodKind::Password)
                && let Some(password) = password
            {
                config.attempt.check().map_err(anyhow::Error::msg)?;
                match authenticate_password(handle, auth, password).await? {
                    client::AuthResult::Success => return Ok(()),
                    client::AuthResult::Failure {
                        remaining_methods,
                        partial_success,
                    } => {
                        remaining = remaining_methods.iter().copied().collect();
                        if partial_success {
                            advance_authentication_factor(&mut completed_factors)?;
                        } else {
                            successful_responses.clear();
                            password_attempts = 1;
                        }
                    }
                }
            } else if used_key || !rejection.password_accepted {
                successful_responses.clear();
            }
            if completed_factors > 0 {
                return finish_additional_authentication(
                    handle,
                    auth,
                    remaining,
                    successful_responses,
                    &mut completed_factors,
                    password_attempts,
                )
                .await;
            }
        }
        methods = remaining;
        reason = if used_key {
            SshCredentialPromptReason::PublickeyRejected
        } else {
            SshCredentialPromptReason::PasswordRejected
        };
    }
    anyhow::bail!("SSH authentication rejected after three attempts")
}

async fn authenticate_ssh_agent(
    handle: &mut client::Handle<SshClientHandler>,
    auth: &AuthSession<'_>,
    attempt: u32,
    shell_environment: Arc<ShellEnvironmentCache>,
) -> anyhow::Result<()> {
    let config = auth.config;
    // Dismiss the signing prompt before requesting an additional factor. The
    // desktop has a single prompt slot, and finishing also releases its waiter.
    match authenticate_ssh_agent_primary(handle, config, attempt, shell_environment).await? {
        client::AuthResult::Success => Ok(()),
        client::AuthResult::Failure {
            remaining_methods,
            partial_success: true,
        } => {
            let mut completed_factors = 0;
            advance_authentication_factor(&mut completed_factors)?;
            finish_additional_authentication(
                handle,
                auth,
                remaining_methods.iter().copied().collect(),
                &[],
                &mut completed_factors,
                0,
            )
            .await
        }
        client::AuthResult::Failure { .. } => {
            anyhow::bail!("SSH Agent authentication rejected by server")
        }
    }
}

const MAX_ADDITIONAL_AUTHENTICATION_STAGES: u32 = 8;

fn advance_authentication_factor(completed_factors: &mut u32) -> anyhow::Result<()> {
    anyhow::ensure!(
        *completed_factors < MAX_ADDITIONAL_AUTHENTICATION_STAGES,
        "SSH additional authentication exceeded eight stage transitions"
    );
    *completed_factors += 1;
    Ok(())
}

async fn finish_additional_authentication(
    handle: &mut client::Handle<SshClientHandler>,
    auth: &AuthSession<'_>,
    mut methods: Vec<MethodKind>,
    accepted_response_ids: &[String],
    completed_factors: &mut u32,
    mut password_attempt: u32,
) -> anyhow::Result<()> {
    let config = auth.config;
    let mut interactive_attempted = false;
    loop {
        config.attempt.check().map_err(anyhow::Error::msg)?;
        if !interactive_attempted && methods.contains(&MethodKind::KeyboardInteractive) {
            let previous_factors = *completed_factors;
            match finish_keyboard_interactive(handle, auth, None, completed_factors).await {
                Ok(_) => return Ok(()),
                Err(error) => match error.downcast::<AuthenticationRejected>() {
                    Ok(rejection) => methods = rejection.methods,
                    Err(error) => return Err(error),
                },
            }
            if *completed_factors != previous_factors {
                password_attempt = 0;
            }
            interactive_attempted = true;
        }
        if !methods.contains(&MethodKind::Password) {
            if methods.contains(&MethodKind::KeyboardInteractive) {
                anyhow::bail!("SSH additional authentication factor rejected after three attempts");
            }
            anyhow::bail!("SSH requires an unsupported additional authentication factor");
        }
        anyhow::ensure!(
            password_attempt < 3,
            "SSH additional password authentication rejected after three attempts"
        );
        password_attempt += 1;
        let response = request_authentication(
            auth,
            SshCredentialPromptKind::Password,
            if password_attempt == 1 {
                SshCredentialPromptReason::AdditionalPasswordRequired
            } else {
                SshCredentialPromptReason::PasswordRejected
            },
            password_attempt,
            vec![SshAuthenticationMethod::Password],
            None,
            AuthenticationScope {
                stage: SshAuthenticationStage::AdditionalFactor,
                accepted_response_ids,
            },
        )?;
        let SshAuthenticationMaterial::Password(password) = response.material else {
            anyhow::bail!("Expected additional SSH account password");
        };
        anyhow::ensure!(
            !password.is_empty(),
            "Additional SSH account password is empty"
        );
        match authenticate_password(handle, auth, &password).await? {
            client::AuthResult::Success => return Ok(()),
            client::AuthResult::Failure {
                remaining_methods,
                partial_success,
            } => {
                methods = remaining_methods.iter().copied().collect();
                if partial_success {
                    advance_authentication_factor(completed_factors)?;
                    password_attempt = 0;
                    interactive_attempted = false;
                }
            }
        }
        // Additional passwords are session-only. Their response IDs never grant
        // permission to rewrite the connection's primary authentication mode.
    }
}

async fn authenticate_ssh_agent_primary(
    handle: &mut client::Handle<SshClientHandler>,
    config: &SshSessionConfig,
    attempt: u32,
    shell_environment: Arc<ShellEnvironmentCache>,
) -> anyhow::Result<client::AuthResult> {
    let Some(provider) = config.agent_prompt_provider.as_ref() else {
        return authenticate_ssh_agent_once(handle, config, shell_environment)
            .await
            .map_err(|failure| failure.error);
    };

    let pending_prompt = SshAgentPrompt {
        host: config.host.clone(),
        port: config.port,
        username: config.username.clone(),
        connection_name: config.name.clone(),
        phase: SshAgentPromptPhase::Sign,
        attempt,
        message: String::new(),
    };
    let request = provider
        .begin_request(&pending_prompt)
        .map_err(|error| anyhow::anyhow!("SSH Agent prompt failed: {error}"))?;

    let Some(request) = request else {
        match authenticate_ssh_agent_once(handle, config, shell_environment.clone()).await {
            Ok(result) => return Ok(result),
            Err(failure) => {
                let action = provider
                    .request_action(&SshAgentPrompt {
                        host: config.host.clone(),
                        port: config.port,
                        username: config.username.clone(),
                        connection_name: config.name.clone(),
                        phase: failure.phase,
                        attempt,
                        message: failure.error.to_string(),
                    })
                    .map_err(|error| anyhow::anyhow!("SSH Agent prompt failed: {error}"))?;
                match action {
                    SshAgentPromptAction::Retry => return Err(SshAgentRetry.into()),
                    SshAgentPromptAction::Cancel => {
                        anyhow::bail!("SSH Agent authentication was cancelled")
                    }
                }
            }
        }
    };

    let _prompt_guard = AgentPromptFinishGuard(Arc::clone(&request));
    let waiter = Arc::clone(&request);
    let mut action_task = tokio::task::spawn_blocking(move || waiter.wait_action());
    tokio::select! {
        result = authenticate_ssh_agent_once(handle, config, shell_environment.clone()) => {
            match result {
                Ok(result) => {
                    request.finish();
                    let _ = action_task.await;
                    Ok(result)
                }
                Err(failure) => {
                    let failed_prompt = SshAgentPrompt {
                        host: config.host.clone(),
                        port: config.port,
                        username: config.username.clone(),
                        connection_name: config.name.clone(),
                        phase: failure.phase,
                        attempt,
                        message: failure.error.to_string(),
                    };
                    if let Err(error) = request.mark_failed(&failed_prompt) {
                        request.finish();
                        return Err(anyhow::anyhow!("SSH Agent prompt failed: {error}"));
                    }
                    let action = match action_task.await {
                        Ok(Ok(action)) => action,
                        Ok(Err(error)) => {
                            request.finish();
                            return Err(anyhow::anyhow!("SSH Agent prompt failed: {error}"));
                        }
                        Err(error) => {
                            request.finish();
                            return Err(anyhow::anyhow!("SSH Agent prompt task failed: {error}"));
                        }
                    };
                    request.finish();
                    match action {
                        SshAgentPromptAction::Retry => Err(SshAgentRetry.into()),
                        SshAgentPromptAction::Cancel => {
                            anyhow::bail!("SSH Agent authentication was cancelled")
                        }
                    }
                }
            }
        }
        action = &mut action_task => {
            request.finish();
            let action = match action {
                Ok(result) => result
                    .map_err(|error| anyhow::anyhow!("SSH Agent prompt failed: {error}"))?,
                Err(error) => {
                    return Err(anyhow::anyhow!("SSH Agent prompt task failed: {error}"));
                }
            };
            match action {
                SshAgentPromptAction::Retry => Err(SshAgentRetry.into()),
                SshAgentPromptAction::Cancel => {
                    anyhow::bail!("SSH Agent authentication was cancelled")
                }
            }
        }
    }
}

struct SshAgentFailure {
    phase: SshAgentPromptPhase,
    error: anyhow::Error,
}

async fn authenticate_ssh_agent_once(
    handle: &mut client::Handle<SshClientHandler>,
    config: &SshSessionConfig,
    shell_environment: Arc<ShellEnvironmentCache>,
) -> Result<client::AuthResult, SshAgentFailure> {
    config
        .agent_auth_policy
        .validate()
        .map_err(|_| SshAgentFailure {
            phase: SshAgentPromptPhase::SelectIdentities,
            error: anyhow::anyhow!("Invalid SSH Agent login identity allowlist"),
        })?;
    let deadline = Instant::now() + AGENT_CONNECTION_TIMEOUT;
    let mut agent = tokio::time::timeout(
        AGENT_CONNECTION_TIMEOUT,
        connect_agent_client_with_environment_until(
            &config.agent_endpoint,
            Some(shell_environment),
            deadline,
        ),
    )
    .await
    .map_err(|_| SshAgentFailure {
        phase: SshAgentPromptPhase::Connect,
        error: anyhow::anyhow!("SSH Agent connection timed out"),
    })?
    .map_err(|error| SshAgentFailure {
        phase: SshAgentPromptPhase::Connect,
        error,
    })?;
    let identities = tokio::time::timeout(Duration::from_secs(5), agent.request_identities())
        .await
        .map_err(|_| SshAgentFailure {
            phase: SshAgentPromptPhase::ListIdentities,
            error: anyhow::anyhow!("SSH Agent identity request timed out"),
        })?
        .map_err(|error| SshAgentFailure {
            phase: SshAgentPromptPhase::ListIdentities,
            error: error.into(),
        })?;
    if identities.is_empty() {
        return Err(SshAgentFailure {
            phase: SshAgentPromptPhase::ListIdentities,
            error: anyhow::anyhow!("SSH Agent has no identities"),
        });
    }
    let identities: Vec<_> = identities
        .into_iter()
        .filter(|identity| {
            config.agent_auth_policy.allows(
                &identity
                    .public_key()
                    .fingerprint(russh::keys::HashAlg::Sha256)
                    .to_string(),
            )
        })
        .collect();
    if identities.is_empty() {
        return Err(SshAgentFailure {
            phase: SshAgentPromptPhase::SelectIdentities,
            error: anyhow::anyhow!(
                "None of the selected login identities are available in the current SSH Agent"
            ),
        });
    }
    for identity in identities {
        let key = identity.public_key().into_owned();
        let hash_alg =
            tokio::time::timeout(Duration::from_secs(30), handle.best_supported_rsa_hash())
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .flatten();
        let result = tokio::time::timeout(
            Duration::from_secs(60),
            handle.authenticate_publickey_with(config.username.clone(), key, hash_alg, &mut agent),
        )
        .await
        .map_err(|_| SshAgentFailure {
            phase: SshAgentPromptPhase::Sign,
            error: anyhow::anyhow!(
                "SSH Agent signing timed out after 60 seconds. Confirm the hardware key, enter its PIN, or approve the request in your SSH Agent, then retry."
            ),
        })?
        .map_err(|error| SshAgentFailure {
            phase: SshAgentPromptPhase::Sign,
            error: if matches!(
                &error,
                russh::AgentAuthError::Key(russh::keys::Error::AgentFailure)
            ) {
                anyhow::anyhow!(
                    "SSH Agent rejected the signing request. Confirm the hardware key, PIN, or SSH Agent approval, then retry."
                )
            } else {
                anyhow::anyhow!("SSH Agent signing failed: {error}")
            },
        })?;
        match result {
            client::AuthResult::Success
            | client::AuthResult::Failure {
                partial_success: true,
                ..
            } => return Ok(result),
            client::AuthResult::Failure { .. } => {}
        }
    }
    Err(SshAgentFailure {
        phase: SshAgentPromptPhase::Sign,
        error: anyhow::anyhow!("SSH Agent identities were rejected by the server"),
    })
}

async fn authenticate_ssh_key(
    handle: &mut client::Handle<SshClientHandler>,
    config: &SshSessionConfig,
    key: russh::keys::PrivateKey,
    cert_data: Option<&str>,
) -> anyhow::Result<client::AuthResult> {
    let hash_alg = tokio::time::timeout(Duration::from_secs(30), handle.best_supported_rsa_hash())
        .await
        .map_err(|_| anyhow::anyhow!("SSH RSA hash negotiation timed out"))??
        .flatten();
    let cert = cert_data
        .map(russh::keys::Certificate::from_openssh)
        .transpose()?;
    if crate::security_key::is_security_key(&key) {
        if let Some(cert) = &cert {
            anyhow::ensure!(
                cert.public_key() == key.public_key().key_data(),
                "SSH certificate does not match the security key"
            );
        }
        let service = config
            .security_keys
            .clone()
            .ok_or(crate::security_key::SecurityKeyError::Unavailable)?;
        let mut signer = crate::security_key::HardwareSigner {
            config,
            key: &key,
            service,
        };
        return tokio::time::timeout(Duration::from_secs(300), async {
            if let Some(cert) = cert {
                handle
                    .authenticate_certificate_with(config.username.clone(), cert, None, &mut signer)
                    .await
            } else {
                handle
                    .authenticate_publickey_with(
                        config.username.clone(),
                        key.public_key().clone(),
                        None,
                        &mut signer,
                    )
                    .await
            }
        })
        .await
        .map_err(|_| crate::security_key::SecurityKeyError::TimedOut)?;
    }
    let result = if let Some(cert) = cert {
        tokio::time::timeout(
            Duration::from_secs(30),
            handle.authenticate_openssh_cert(
                config.username.clone(),
                PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg),
                cert,
            ),
        )
        .await
    } else {
        tokio::time::timeout(
            Duration::from_secs(30),
            handle.authenticate_publickey(
                config.username.clone(),
                PrivateKeyWithHashAlg::new(Arc::new(key), hash_alg),
            ),
        )
        .await
    };
    result
        .map_err(|_| anyhow::anyhow!("SSH public-key authentication timed out"))?
        .map_err(anyhow::Error::from)
}

async fn authenticate_password(
    handle: &mut client::Handle<SshClientHandler>,
    auth: &AuthSession<'_>,
    password: &str,
) -> anyhow::Result<client::AuthResult> {
    let config = auth.config;
    let mut reply = tokio::time::timeout(
        Duration::from_secs(30),
        handle.authenticate_password(&config.username, password),
    )
    .await
    .map_err(|_| anyhow::anyhow!("SSH password authentication timed out"))?;
    let mut round = 0;
    while let Err(russh::Error::PasswordChangeRequired(request)) = reply {
        auth.begin_password_change();
        auth.remember("", &request.prompt);
        anyhow::ensure!(
            round < 3,
            "SSH password change rejected after three attempts"
        );
        round += 1;
        let replacement = request_password_change(auth, round)?;
        config.attempt.check().map_err(anyhow::Error::msg)?;
        reply = tokio::time::timeout(
            Duration::from_secs(30),
            handle.authenticate_password_change(
                &config.username,
                password,
                replacement.into_secret(),
            ),
        )
        .await
        .map_err(|_| anyhow::anyhow!("SSH password change timed out"))?;
    }
    reply.map_err(anyhow::Error::from)
}

fn request_password_change(
    auth: &AuthSession<'_>,
    round: u32,
) -> anyhow::Result<nyaterm_core::SecretString> {
    let config = auth.config;
    config.attempt.check().map_err(anyhow::Error::msg)?;
    let Some(provider) = &config.credential_provider else {
        anyhow::bail!("SSH password change required");
    };
    let request = SshKeyboardInteractiveRequest {
        server: auth.take_messages(),
        password_change: true,
        host: config.host.clone(),
        port: config.port,
        username: config.username.clone(),
        connection_name: config.name.clone(),
        name: String::new(),
        instructions: String::new(),
        round,
        prompts: ["New password", "Confirm new password"]
            .map(|prompt| SshKeyboardInteractivePrompt {
                prompt: prompt.into(),
                echo: false,
            })
            .into(),
        otp_id: None,
    };
    let responses = provider
        .request_keyboard_interactive(&request)
        .map_err(|_| anyhow::anyhow!("SSH password change prompt failed"))?
        .ok_or_else(|| anyhow::anyhow!("SSH password change cancelled"))?;
    let mut responses = zeroize::Zeroizing::new(responses);
    anyhow::ensure!(
        matches!(responses.as_slice(), [new, confirm] if !new.is_empty() && new == confirm),
        "SSH password confirmation does not match"
    );
    Ok(std::mem::take(&mut responses[0]).into())
}

async fn finish_keyboard_interactive(
    handle: &mut client::Handle<SshClientHandler>,
    auth: &AuthSession<'_>,
    mut current_password: Option<&str>,
    completed_factors: &mut u32,
) -> anyhow::Result<bool> {
    let config = auth.config;
    let mut step = tokio::time::timeout(
        Duration::from_secs(30),
        handle.authenticate_keyboard_interactive_start(config.username.clone(), None),
    )
    .await
    .map_err(|_| anyhow::anyhow!("SSH keyboard-interactive authentication timed out"))??;
    let mut round = 0_u32;
    let mut password_used = false;
    let mut password_sent = false;
    let mut password_accepted = false;
    let mut rejection_count = 0_u32;

    loop {
        config.attempt.check().map_err(anyhow::Error::msg)?;
        match step {
            client::KeyboardInteractiveAuthResponse::Success => {
                return Ok(password_accepted || password_used);
            }
            client::KeyboardInteractiveAuthResponse::Failure {
                remaining_methods,
                partial_success,
            } => {
                if partial_success {
                    advance_authentication_factor(completed_factors)?;
                    password_accepted |= password_used;
                }
                let retry_rejected_factor =
                    *completed_factors > 0 && !partial_success && rejection_count < 2;
                if (partial_success || retry_rejected_factor)
                    && remaining_methods.contains(&MethodKind::KeyboardInteractive)
                {
                    // A completed factor must never supply the next factor's answer.
                    current_password = None;
                    password_used = false;
                    if partial_success {
                        rejection_count = 0;
                    } else {
                        rejection_count += 1;
                    }
                    step = tokio::time::timeout(
                        Duration::from_secs(30),
                        handle
                            .authenticate_keyboard_interactive_start(config.username.clone(), None),
                    )
                    .await
                    .map_err(|_| anyhow::anyhow!("SSH keyboard-interactive restart timed out"))??;
                    continue;
                }

                return Err(AuthenticationRejected {
                    methods: remaining_methods.iter().copied().collect(),
                    password_accepted,
                    password_sent,
                }
                .into());
            }
            client::KeyboardInteractiveAuthResponse::InfoRequest {
                name,
                instructions,
                prompts,
            } => {
                round = round.saturating_add(1);
                let prompt_count = prompts.len();
                if password_change_hint(&name)
                    || password_change_hint(&instructions)
                    || prompts.iter().any(|p| password_change_hint(&p.prompt))
                {
                    auth.begin_password_change();
                }
                let automatic = if prompts.is_empty() {
                    Some(Vec::new())
                } else if auth.changing_password() {
                    None
                } else if let Some(password) = current_password
                    .filter(|_| !password_sent && should_auto_fill_password_prompts(&prompts))
                {
                    password_used = true;
                    password_sent = true;
                    Some(vec![password.to_string()])
                } else if config.auto_fill_otp && should_auto_fill_otp_prompts(&prompts) {
                    request_otp_response(config, prompt_count)?
                } else {
                    None
                };
                let responses = if let Some(responses) = automatic {
                    // Even a zero-field round can carry the only explanation from PAM.
                    auth.remember(&name, &instructions);
                    responses
                } else {
                    request_keyboard_interactive_responses(
                        auth,
                        &name,
                        &instructions,
                        prompts,
                        round,
                    )?
                };

                step = tokio::time::timeout(
                    Duration::from_secs(30),
                    handle.authenticate_keyboard_interactive_respond(responses),
                )
                .await
                .map_err(|_| anyhow::anyhow!("SSH keyboard-interactive response timed out"))??;
            }
        }
    }
}

fn request_keyboard_interactive_responses(
    auth: &AuthSession<'_>,
    name: &str,
    instructions: &str,
    prompts: Vec<client::Prompt>,
    round: u32,
) -> anyhow::Result<Vec<String>> {
    let config = auth.config;
    let prompt_count = prompts.len();
    let Some(provider) = config.credential_provider.as_ref() else {
        anyhow::bail!("SSH runtime credential prompt is unavailable");
    };
    let request = SshKeyboardInteractiveRequest {
        server: auth.take_messages(),
        password_change: false,
        host: config.host.clone(),
        port: config.port,
        username: config.username.clone(),
        connection_name: config.name.clone(),
        name: display_text(name),
        instructions: display_text(instructions),
        round,
        prompts: prompts
            .into_iter()
            .map(|prompt| SshKeyboardInteractivePrompt {
                prompt: display_text(&prompt.prompt),
                echo: prompt.echo && !auth.changing_password(),
            })
            .collect(),
        otp_id: if auth.changing_password() {
            None
        } else {
            config.otp_id.clone()
        },
    };
    let Some(responses) = provider
        .request_keyboard_interactive(&request)
        .map_err(|error| anyhow::anyhow!("SSH keyboard-interactive prompt failed: {error}"))?
    else {
        anyhow::bail!("SSH keyboard-interactive prompt was cancelled");
    };
    if responses.len() != prompt_count {
        anyhow::bail!(
            "SSH keyboard-interactive prompt returned {} responses for {prompt_count} prompts",
            responses.len()
        );
    }
    Ok(responses)
}

fn request_otp_response(
    config: &SshSessionConfig,
    prompt_count: usize,
) -> anyhow::Result<Option<Vec<String>>> {
    let Some(otp_id) = config.otp_id.as_deref().filter(|otp_id| !otp_id.is_empty()) else {
        return Ok(None);
    };
    let Some(provider) = config.otp_provider.as_ref() else {
        return Ok(None);
    };
    let Some(code) = provider
        .request_otp_code(otp_id)
        .map_err(|error| anyhow::anyhow!("SSH OTP auto-fill failed: {error}"))?
    else {
        return Ok(None);
    };
    Ok(Some(vec![code; prompt_count]))
}

pub(super) fn format_keyboard_interactive_prompt(
    name: &str,
    instructions: &str,
    prompt: &str,
    index: usize,
    prompt_count: usize,
) -> String {
    let mut parts = Vec::new();
    if !name.trim().is_empty() {
        parts.push(name.trim().to_string());
    }
    if !instructions.trim().is_empty() {
        parts.push(instructions.trim().to_string());
    }
    if !prompt.trim().is_empty() {
        parts.push(prompt.trim().to_string());
    } else if prompt_count > 1 {
        parts.push(format!("Response {} of {}", index + 1, prompt_count));
    } else {
        parts.push("Response".to_string());
    }
    parts.join("\n")
}

fn should_auto_fill_password_prompts(prompts: &[client::Prompt]) -> bool {
    prompts.len() == 1
        && !prompts[0].echo
        && is_password_keyboard_interactive_prompt(&prompts[0].prompt)
}

fn should_auto_fill_otp_prompts(prompts: &[client::Prompt]) -> bool {
    prompts.len() == 1 && is_otp_keyboard_interactive_prompt(&prompts[0].prompt)
}

fn is_otp_keyboard_interactive_prompt(prompt: &str) -> bool {
    let normalized = prompt.to_lowercase();
    let selection_markers = [
        "select",
        "choose",
        "choice",
        "option",
        "method",
        "delivery",
        "send to",
        "send via",
        "push",
        "sms/email",
        "sms or email",
        "email or sms",
        "选择",
        "请选择",
        "选项",
        "方式",
        "方法",
        "发送到",
        "发送至",
    ];
    if selection_markers
        .iter()
        .any(|marker| normalized.contains(marker))
    {
        return false;
    }

    [
        "otp",
        "totp",
        "hotp",
        "2fa",
        "mfa",
        "one-time",
        "one time",
        "verification code",
        "authentication code",
        "auth code",
        "authenticator",
        "passcode",
        "token",
        "验证码",
        "校验码",
        "动态码",
        "动态密码",
        "动态口令",
        "一次性",
        "令牌",
        "双因素",
        "二次",
        "两步",
    ]
    .iter()
    .any(|marker| normalized.contains(marker))
}

fn password_change_hint(text: &str) -> bool {
    let text = text.to_lowercase();
    ["password", "passphrase", "密码", "密碼", "口令"]
        .iter()
        .any(|m| text.contains(m))
        && [
            "current", "old ", "new ", "chang", "expir", "retype", "confirm", "reset", "again",
            "当前", "目前", "舊", "旧", "新", "更改", "修改", "过期", "過期", "确认", "確認",
            "再次",
        ]
        .iter()
        .any(|m| text.contains(m))
}

fn is_password_keyboard_interactive_prompt(prompt: &str) -> bool {
    // Only plain login prompts are eligible. A substring match would also
    // answer PAM's current, new and confirmation fields with the saved secret.
    let normalized = prompt
        .trim()
        .trim_end_matches([':', '：'])
        .trim()
        .to_lowercase();
    matches!(
        normalized.as_str(),
        "password"
            | "passphrase"
            | "密码"
            | "密碼"
            | "口令"
            | "enter password"
            | "enter your password"
            | "请输入密码"
            | "請輸入密碼"
    ) || normalized
        .strip_suffix("'s password")
        .is_some_and(|user| !user.is_empty() && !user.contains(char::is_whitespace))
}

fn decode_ssh_key_with_prompt(
    auth: &AuthSession<'_>,
    key_auth: &SshKeyAuthConfig,
    key_response_id: Option<String>,
    successful_responses: &mut Vec<String>,
) -> anyhow::Result<russh::keys::PrivateKey> {
    if let Ok(key) =
        russh::keys::decode_secret_key(&key_auth.key_data, key_auth.passphrase.as_deref())
    {
        return Ok(key);
    }
    for attempt in 1..=3 {
        let response = request_authentication(
            auth,
            SshCredentialPromptKind::KeyPassphrase,
            if attempt > 1 || key_auth.passphrase.is_some() {
                SshCredentialPromptReason::KeyPassphraseRejected
            } else {
                SshCredentialPromptReason::KeyPassphraseRequired
            },
            attempt,
            vec![SshAuthenticationMethod::Publickey],
            key_response_id.clone(),
            AuthenticationScope::default(),
        )?;
        let SshAuthenticationMaterial::KeyPassphrase(passphrase) = response.material else {
            anyhow::bail!("Expected SSH key passphrase");
        };
        if let Ok(key) = russh::keys::decode_secret_key(&key_auth.key_data, Some(&passphrase)) {
            if let Some(id) = response.response_id {
                successful_responses.push(id);
            }
            return Ok(key);
        }
    }
    anyhow::bail!("Failed to decode SSH private key after three attempts")
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use russh::client;

    use super::{
        SshCredentialPrompt, SshKeyboardInteractivePrompt, SshKeyboardInteractiveRequest,
        SshSessionConfig, request_keyboard_interactive_responses, should_auto_fill_otp_prompts,
        should_auto_fill_password_prompts,
    };
    use crate::SshCredentialProvider;

    #[derive(Default)]
    struct BatchKeyboardInteractiveProvider {
        requests: Mutex<Vec<SshKeyboardInteractiveRequest>>,
    }

    impl SshCredentialProvider for BatchKeyboardInteractiveProvider {
        fn request_secret(&self, _prompt: &SshCredentialPrompt) -> Result<Option<String>, String> {
            panic!("batch keyboard-interactive should not fall back to request_secret")
        }

        fn request_keyboard_interactive(
            &self,
            request: &SshKeyboardInteractiveRequest,
        ) -> Result<Option<Vec<String>>, String> {
            self.requests.lock().unwrap().push(request.clone());
            Ok(Some(vec!["alice".to_string(), "123456".to_string()]))
        }
    }

    #[derive(Default)]
    struct LegacyCredentialProvider {
        prompts: Mutex<Vec<SshCredentialPrompt>>,
    }

    impl SshCredentialProvider for LegacyCredentialProvider {
        fn request_secret(&self, prompt: &SshCredentialPrompt) -> Result<Option<String>, String> {
            self.prompts.lock().unwrap().push(prompt.clone());
            Ok(Some("response".to_string()))
        }
    }

    struct ShortKeyboardInteractiveProvider;

    impl SshCredentialProvider for ShortKeyboardInteractiveProvider {
        fn request_secret(&self, _prompt: &SshCredentialPrompt) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn request_keyboard_interactive(
            &self,
            _request: &SshKeyboardInteractiveRequest,
        ) -> Result<Option<Vec<String>>, String> {
            Ok(Some(vec!["only-one".to_string()]))
        }
    }

    #[test]
    fn password_change_requires_explicit_confirmation_and_does_not_offer_otp() {
        let provider = Arc::new(BatchKeyboardInteractiveProvider::default());
        let config = SshSessionConfig {
            credential_provider: Some(provider.clone()),
            otp_id: Some("configured".into()),
            ..Default::default()
        };
        let auth = super::AuthSession::new(&config);
        auth.remember("", "Password expired");
        // The fixture returns two different answers.
        assert!(super::request_password_change(&auth, 1).is_err());
        let requests = provider.requests.lock().unwrap();
        let request = &requests[0];
        assert!(request.password_change);
        assert_eq!(request.server.instructions, "Password expired");
        assert!(request.otp_id.is_none());
        assert_eq!(request.prompts.len(), 2);
        assert!(request.prompts.iter().all(|p| !p.echo));
        let legacy = LegacyCredentialProvider::default();
        assert!(
            legacy
                .request_keyboard_interactive(request)
                .unwrap()
                .is_none()
        );
        assert!(legacy.prompts.lock().unwrap().is_empty());
    }

    #[test]
    fn keyboard_interactive_prompt_classification_is_conservative() {
        let password_prompts = vec![client::Prompt {
            prompt: "Password: ".to_string(),
            echo: false,
        }];
        for prompt in [
            "Current password:",
            "New password:",
            "Retype new password:",
            "Confirm password:",
            "新密码：",
            "请再次输入密码",
            "Password expired",
            "OTP password:",
        ] {
            assert!(!should_auto_fill_password_prompts(&[client::Prompt {
                prompt: prompt.into(),
                echo: false
            }]));
        }
        assert!(should_auto_fill_password_prompts(&password_prompts));
        assert!(!should_auto_fill_otp_prompts(&password_prompts));

        let otp_prompts = vec![client::Prompt {
            prompt: "Verification code: ".to_string(),
            echo: false,
        }];
        assert!(should_auto_fill_otp_prompts(&otp_prompts));
        assert!(!should_auto_fill_password_prompts(&otp_prompts));

        let selection_prompts = vec![client::Prompt {
            prompt: "Choose MFA method: ".to_string(),
            echo: true,
        }];
        assert!(!should_auto_fill_otp_prompts(&selection_prompts));
        assert!(!should_auto_fill_password_prompts(&selection_prompts));
    }

    #[test]
    fn keyboard_interactive_requests_are_delivered_as_one_challenge() {
        let provider = Arc::new(BatchKeyboardInteractiveProvider::default());
        let config = SshSessionConfig {
            name: "Production".to_string(),
            host: "host.example.com".to_string(),
            port: 2222,
            username: "root".to_string(),
            otp_id: Some("otp-1".to_string()),
            credential_provider: Some(provider.clone()),
            ..SshSessionConfig::default()
        };
        let responses = request_keyboard_interactive_responses(
            &super::AuthSession::new(&config),
            "Login verification",
            "Complete both fields",
            vec![
                client::Prompt {
                    prompt: "Account:".to_string(),
                    echo: true,
                },
                client::Prompt {
                    prompt: "Code:".to_string(),
                    echo: false,
                },
            ],
            2,
        )
        .expect("keyboard-interactive responses");

        assert_eq!(responses, ["alice", "123456"]);
        let requests = provider.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        let request = &requests[0];
        assert_eq!(request.connection_name, "Production");
        assert_eq!(request.name, "Login verification");
        assert_eq!(request.instructions, "Complete both fields");
        assert_eq!(request.round, 2);
        assert_eq!(request.otp_id.as_deref(), Some("otp-1"));
        assert_eq!(request.prompts.len(), 2);
        assert!(request.prompts[0].echo);
        assert!(!request.prompts[1].echo);
    }

    #[test]
    fn keyboard_interactive_default_provider_keeps_single_prompt_compatibility() {
        let provider = LegacyCredentialProvider::default();
        let request = SshKeyboardInteractiveRequest {
            server: Default::default(),
            password_change: false,
            host: "host.example.com".to_string(),
            port: 22,
            username: "root".to_string(),
            connection_name: "Production".to_string(),
            name: "Verification".to_string(),
            instructions: "Use both factors".to_string(),
            round: 3,
            prompts: vec![
                SshKeyboardInteractivePrompt {
                    prompt: "Password:".to_string(),
                    echo: false,
                },
                SshKeyboardInteractivePrompt {
                    prompt: "Code:".to_string(),
                    echo: false,
                },
            ],
            otp_id: None,
        };

        let responses = provider
            .request_keyboard_interactive(&request)
            .expect("fallback responses")
            .expect("not cancelled");

        assert_eq!(responses, ["response", "response"]);
        let prompts = provider.prompts.lock().unwrap();
        assert_eq!(prompts.len(), 2);
        assert_eq!(prompts[0].attempt, 3);
        assert_eq!(
            prompts[0].prompt_text.as_deref(),
            Some("Verification\nUse both factors\nPassword:")
        );
    }

    #[test]
    fn keyboard_interactive_rejects_response_count_mismatches() {
        let config = SshSessionConfig {
            credential_provider: Some(Arc::new(ShortKeyboardInteractiveProvider)),
            ..SshSessionConfig::default()
        };
        let error = request_keyboard_interactive_responses(
            &super::AuthSession::new(&config),
            "Verification",
            "",
            vec![
                client::Prompt {
                    prompt: "First:".to_string(),
                    echo: true,
                },
                client::Prompt {
                    prompt: "Second:".to_string(),
                    echo: false,
                },
            ],
            1,
        )
        .expect_err("response count mismatch");

        assert!(error.to_string().contains("1 responses for 2 prompts"));
    }
}
