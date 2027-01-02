use super::{Image, Network, Registry, RegistryAuth, digest};
use anyhow::{Result, anyhow, bail, ensure};
use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{Request, Response, body::Incoming, client::conn::http1};
use hyper_util::rt::TokioIo;
use nyaterm_transport::SshMultiplexHandle;
use serde_json::Value;
use std::time::Duration;
use tokio::sync::Mutex;
use tokio::time::timeout;
pub use tokio_util::sync::CancellationToken;

pub struct Pull {
    pub image: String,
    pub platform: Option<String>,

    pub auth: RegistryAuth,
}

pub struct Progress {
    pub message: Value,
}

pub struct Coordinator {
    pub(super) ssh: SshMultiplexHandle,
    pub(super) socket: String,
    active_registry: Mutex<Option<std::sync::Arc<Registry>>>,
    tag_locks: [Mutex<()>; 64],
    session: uuid::Uuid,
    config: Option<nyaterm_transport::SshSessionConfig>,
    network: Network,
    egress: Option<Box<dyn Fn() -> Option<Network> + Send + Sync>>,
    approved_registries: Vec<String>,
    slots: tokio::sync::Semaphore,
}

fn query(args: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs(args.iter().copied())
        .finish()
}

fn engine_error(message: &str) -> anyhow::Error {
    // Docker errors can include signed CDN URLs and registry credentials.
    let lower = message.to_ascii_lowercase();
    for (fragment, reason) in [
        ("unauthorized", "authentication required"),
        ("denied", "access denied"),
        ("manifest unknown", "manifest unknown"),
        ("not found", "image not found"),
        ("too many requests", "rate limited"),
        ("x509", "TLS certificate error"),
        ("https client", "HTTP registry unsupported"),
        (
            "context canceled",
            "Engine context canceled during image download",
        ),
        (
            "context cancelled",
            "Engine context cancelled during image download",
        ),
        ("cancel", "Engine aborted the image transfer"),
        ("unexpected eof", "incomplete upstream response"),
        ("no space left", "insufficient disk space"),
    ] {
        if lower.contains(fragment) {
            return anyhow!("Docker: {reason}");
        }
    }
    anyhow!("Docker rejected the image pull")
}

fn image_id(info: &Value) -> Result<&str> {
    info["Id"]
        .as_str()
        .filter(|v| digest(v))
        .ok_or_else(|| anyhow!("invalid Docker image ID"))
}

fn has_repo_digest(info: &Value, repo: &str, expected: &str) -> bool {
    // Docker Hub references may use familiar names such as postgres@sha256:…
    info["RepoDigests"].as_array().is_some_and(|refs| {
        refs.iter().filter_map(Value::as_str).any(|name| {
            let Some((name, pin)) = name.split_once('@') else {
                return false;
            };
            pin == expected
                && digest(pin)
                && Image::parse(name)
                    .is_ok_and(|image| format!("{}/{}", image.registry, image.repository) == repo)
        })
    })
}

impl Coordinator {
    pub fn with_egress(
        mut self,
        snapshot: impl Fn() -> Option<Network> + Send + Sync + 'static,
    ) -> Self {
        self.egress = Some(Box::new(snapshot));
        self
    }

    pub fn new(
        ssh: SshMultiplexHandle,
        socket: String,
        registry: Option<Registry>,
        network: Network,
    ) -> Self {
        Self {
            ssh,
            socket,
            active_registry: Mutex::new(registry.map(std::sync::Arc::new)),
            tag_locks: std::array::from_fn(|_| Mutex::new(())),
            session: uuid::Uuid::new_v4(),
            config: None,
            egress: None,
            network,
            approved_registries: Vec::new(),
            slots: tokio::sync::Semaphore::new(8),
        }
    }

    /// Specifies locally approved custom OCI registries that may be relayed.
    /// Entries are `host[:port]` for HTTPS, or `http://host[:port]` when the
    /// user explicitly opted into plain HTTP for that registry.
    pub fn with_approved_registries(mut self, approved: Vec<String>) -> Self {
        self.approved_registries = approved;
        self
    }

    pub fn approved_registries(&self) -> &[String] {
        &self.approved_registries
    }

    pub fn registry_port(&self) -> Option<u16> {
        self.active_registry
            .try_lock()
            .ok()?
            .as_ref()
            .map(|r| r.remote_port())
    }

    /// Running transfers hold their own Arc and can finish after disabling.
    pub fn release_registry(&self) {
        if let Ok(mut slot) = self.active_registry.try_lock() {
            slot.take();
        }
    }

    pub fn uses_connection(&self, ssh: &SshMultiplexHandle) -> bool {
        self.ssh.same_connection(ssh) && !self.ssh.is_closed()
    }

    pub(super) fn relay_enabled(&self) -> bool {
        self.egress.as_ref().is_none_or(|read| read().is_some())
    }

    pub fn matches(&self, ssh: &SshMultiplexHandle, network: &Network) -> bool {
        self.ssh.same_connection(ssh) && &self.network == network && !self.ssh.is_closed()
    }

    pub fn discover(target: &crate::host::HostTarget, network: Network) -> Result<Self> {
        let crate::host::HostTarget::Ssh {
            config,
            multiplex: Some(ssh),
        } = target
        else {
            bail!("Docker Relay requires a shared SSH connection")
        };
        target.ensure_probes_allowed()?;
        ssh.ensure_matches_config(config)?;
        let output = target.run_raw(
            r#"docker context inspect --format '{{.Endpoints.docker.Host}}'"#.into(),
            None,
            Duration::from_secs(10),
        )?;
        ensure!(
            output.exit_status == Some(0),
            "cannot resolve Docker context"
        );
        let endpoint = output
            .stdout
            .trim()
            .strip_prefix("unix://")
            .filter(|s| s.starts_with('/') && !s.contains(['\r', '\n', '\0']))
            .ok_or_else(|| anyhow!("Docker Relay requires a Unix socket context"))?;
        let mut coordinator = Self::new(ssh.clone(), endpoint.into(), None, network);
        coordinator.config = Some(config.clone());
        Ok(coordinator)
    }

    pub(super) async fn registry(&self) -> Result<std::sync::Arc<Registry>> {
        let mut slot = self.active_registry.lock().await;
        if let Some(registry) = slot.as_ref() {
            return Ok(registry.clone());
        }
        let config = self
            .config
            .clone()
            .ok_or_else(|| anyhow!("Docker Relay unavailable"))?;
        let ssh = self.ssh.clone();
        let registry = std::sync::Arc::new(
            tokio::task::spawn_blocking(move || Registry::start(config, ssh)).await??,
        );
        if self.relay_enabled() {
            *slot = Some(registry.clone());
        }
        Ok(registry)
    }

    async fn request(&self, method: &str, path: &str) -> Result<Response<Incoming>> {
        timeout(Duration::from_secs(30), async {
            let stream = self.ssh.open_unix_stream(&self.socket).await?;
            let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await?;
            tokio::spawn(async move {
                let _ = connection.await;
            });
            let request = Request::builder()
                .method(method)
                .uri(path)
                .header("host", "localhost")
                .header("connection", "close");

            let response = sender
                .send_request(request.body(Empty::<Bytes>::new())?)
                .await?;
            Ok::<_, anyhow::Error>(response)
        })
        .await
        .map_err(|_| anyhow!("Docker API connection timed out"))?
    }

    async fn json(&self, method: &str, path: &str) -> Result<Value> {
        let response = self.request(method, path).await?;
        let status = response.status();
        ensure!(status.is_success(), "Docker API returned {status}");
        let data = timeout(
            Duration::from_secs(15),
            Limited::new(response.into_body(), 2 * 1024 * 1024).collect(),
        )
        .await?
        .map_err(|_| anyhow!("invalid Docker response"))?
        .to_bytes();
        if data.is_empty() {
            Ok(Value::Null)
        } else {
            Ok(serde_json::from_slice(&data)?)
        }
    }

    fn admitted_network(&self) -> Result<Network> {
        match &self.egress {
            Some(read) => read().ok_or_else(|| anyhow!("Docker Relay disabled")),
            None => Ok(self.network.clone()),
        }
    }

    // The terminal runs the privileged CLI itself. This path only leases
    // registry data and never opens an elevated Engine connection.
    pub(super) async fn cli_mapping(
        &self,
        raw: &str,
    ) -> Result<(std::sync::Arc<Registry>, super::Mapping, String)> {
        let network = self.admitted_network()?;
        let image = Image::parse(raw)?;
        ensure!(
            !digest(&image.reference),
            "digest pulls require native Docker"
        );
        let registry = self.registry().await?;
        let mapping = registry.map(
            raw,
            &network,
            RegistryAuth::Anonymous,
            &self.approved_registries,
        )?;
        Ok((registry, mapping, image.reference))
    }

    pub async fn probe(&self) -> Result<String> {
        let info = self.json("GET", "/version").await?;
        Ok(info["ApiVersion"]
            .as_str()
            .ok_or_else(|| anyhow!("missing Docker API version"))?
            .to_owned())
    }

    async fn inspect(&self, name: &str) -> Result<String> {
        let info = self.json("GET", &format!("/images/{name}/json")).await?;
        Ok(image_id(&info)?.to_owned())
    }

    // Probe native behavior instead of guessing from a version or storage driver.
    // GET image inspect is local to the Engine and cannot initiate another pull.
    async fn check_repo_digest(
        &self,
        repo: &str,
        original: &str,
        id: &str,
        root: &super::RootDigest,
    ) -> &'static str {
        let super::RootDigest::Observed(pin) = root else {
            return "unknown_root";
        };
        let Ok(tagged) = self.json("GET", &format!("/images/{original}/json")).await else {
            return "inspect_failed";
        };
        if image_id(&tagged).ok() != Some(id) {
            return "tag_changed";
        }
        if !has_repo_digest(&tagged, repo, pin) {
            return "missing";
        }
        if tagged["Descriptor"]["digest"]
            .as_str()
            .is_some_and(|d| d != pin)
        {
            return "descriptor_mismatch";
        }
        match self.inspect(&format!("{repo}@{pin}")).await {
            Ok(actual) if actual == id => "verified",
            Ok(_) => "id_mismatch",
            Err(_) => "unresolved",
        }
    }

    async fn download(
        &self,
        repo: &str,
        reference: &str,
        platform: Option<&str>,

        progress: &mut (impl FnMut(Progress) -> Result<()> + Send),
    ) -> Result<()> {
        let mut args = vec![("fromImage", repo), ("tag", reference)];
        if let Some(platform) = platform {
            args.push(("platform", platform));
        }
        let path = format!("/images/create?{}", query(&args));
        let response = self.request("POST", &path).await?;
        if !response.status().is_success() {
            let status = response.status();
            if status.is_server_error() {
                let bytes = timeout(
                    Duration::from_secs(8),
                    Limited::new(response.into_body(), 65536).collect(),
                )
                .await?
                .map_err(|_| anyhow!("Docker API failure"))?
                .to_bytes();
                if let Ok(value) = serde_json::from_slice::<Value>(&bytes)
                    && let Some(message) = value["message"].as_str()
                {
                    return Err(engine_error(message));
                }
            }
            bail!("Docker pull HTTP {status}")
        }
        let mut body = response.into_body();
        let mut line = Vec::new();
        let mut seen = false;
        while let Some(frame) = timeout(Duration::from_secs(90), body.frame())
            .await
            .map_err(|_| anyhow!("Docker Engine progress stream idle for 90s"))?
        {
            let Ok(bytes) = frame?.into_data() else {
                continue;
            };
            for part in bytes.split_inclusive(|b| *b == b'\n') {
                ensure!(
                    line.len() + part.len() <= 256 * 1024,
                    "oversized Docker progress message"
                );
                line.extend_from_slice(part);
                if !line.ends_with(b"\n") {
                    continue;
                }
                if line.iter().all(u8::is_ascii_whitespace) {
                    line.clear();
                    continue;
                }
                let message: Value = serde_json::from_slice(&line)?;
                line.clear();
                if !message["error"].is_null() || !message["errorDetail"].is_null() {
                    return Err(engine_error(
                        message["error"]
                            .as_str()
                            .or_else(|| message["errorDetail"]["message"].as_str())
                            .unwrap_or_default(),
                    ));
                }
                let status = message["status"].as_str().unwrap_or_default();
                seen |= !status.is_empty();
                if !status.starts_with("Status:")
                    && !status.contains(repo)
                    && !status.contains("nyaterm/")
                {
                    progress(Progress { message })?;
                }
            }
        }
        ensure!(
            seen && line.iter().all(u8::is_ascii_whitespace),
            "incomplete Docker pull response"
        );
        Ok(())
    }

    pub async fn pull(
        &self,
        pull: Pull,
        cancel: CancellationToken,
        mut progress: impl FnMut(Progress) -> Result<()> + Send,
    ) -> Result<()> {
        use std::hash::{DefaultHasher, Hash, Hasher};
        // Freeze the chosen egress at admission so disabling never redirects an active pull.
        let network = self.admitted_network()?;
        let image = Image::parse(&pull.image)?;
        let repo = format!("{}/{}", image.registry, image.repository);
        let pin = digest(&image.reference);
        let original = format!("{repo}{}{}", if pin { "@" } else { ":" }, image.reference);
        let mut hash = DefaultHasher::new();
        original.hash(&mut hash);
        let _lock = tokio::select! {
            _ = cancel.cancelled() => bail!("caller cancelled while waiting for image lock"),
            guard = self.tag_locks[hash.finish() as usize % self.tag_locks.len()].lock() => guard,
        };
        let _slot = tokio::select! {
            _ = cancel.cancelled() => bail!("caller cancelled while waiting for pull slot"),
            slot = self.slots.acquire() => slot?,
        };
        let task = uuid::Uuid::new_v4();
        let explicit_proxy = matches!(network, Network::Proxy(_));
        tracing::info!(%task, session=%self.session, explicit_proxy, image_id=hash.finish(), stage="start", "Docker pull");
        ensure!(!pin, "RepoDigest restoration unsupported; use direct pull");
        let registry = self.registry().await?;
        ensure!(
            !cancel.is_cancelled(),
            "caller cancelled during tunnel setup"
        );
        let mapping = registry.map(&pull.image, &network, pull.auth, &self.approved_registries)?;
        let temporary = format!("{}:{}", mapping.repository, image.reference);
        let mut downloaded = false;
        let result = async {
            tokio::select!{
                _=cancel.cancelled()=>bail!("relay transfer interrupted by caller"),
                result=self.download(&mapping.repository,&image.reference,pull.platform.as_deref(),&mut progress)=>result?
            }
            downloaded = true;
            let id = self.inspect(&temporary).await?;
            ensure!(!cancel.is_cancelled(),"caller cancelled before tag restoration");
            let path=format!("/images/{id}/tag?{}",query(&[("repo",&repo),("tag",&image.reference)]));
            self.json("POST",&path).await?;
            ensure!(self.inspect(&original).await?==id,"Docker tag verification failed");
            Ok::<_,anyhow::Error>(id)
        }.await;
        let result = result.map_err(|error| {
            let first = mapping
                .failure
                .0
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .clone();
            match first {
                Some(reason) if !cancel.is_cancelled() => anyhow!("{reason}; {error}"),
                _ => error,
            }
        });
        if result.is_err() {
            tracing::warn!(%task, stage="relay", caller_cancelled=cancel.is_cancelled(), "Docker transfer failed");
        }
        if downloaded && result.is_err() && !cancel.is_cancelled() {
            // A verified permanent tag is the handover point. Keep the only
            // reference if tagging or subsequent inspection failed.
            return result
                .map(|_| ())
                .map_err(|error| anyhow!("{error}; downloaded image retained as {temporary}"));
        }
        let cleanup = self
            .request(
                "DELETE",
                &format!("/images/{temporary}?force=false&noprune=true"),
            )
            .await;
        let removed = cleanup.is_ok_and(|r| r.status().is_success() || r.status() == 404);
        if !removed {
            bail!(
                "{}; temporary image cleanup failed",
                result
                    .err()
                    .map_or_else(|| "Image tagged".to_owned(), |e| e.to_string())
            )
        }
        let id = result?;
        let root = mapping
            .root
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone();
        drop(mapping);
        // A classic store may only retain the tag. Never undo a successful
        // handover, synthesize references or retry against the original registry.
        let outcome = tokio::select! {
            _ = cancel.cancelled() => "cancelled",
            status = timeout(Duration::from_secs(3),self.check_repo_digest(&repo,&original,&id,&root)) =>
                status.unwrap_or("timeout"),
        };
        tracing::info!(%task, stage="repo_digest", outcome, "Docker native digest lookup");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn native_digest_must_match_original_repository_and_top_level_digest() {
        let root = format!("sha256:{}", "a".repeat(64));
        let child = format!("sha256:{}", "b".repeat(64));
        let repo = "docker.io/library/postgres";
        for name in ["postgres", "library/postgres", repo] {
            let info = serde_json::json!({"RepoDigests":[format!("{name}@{root}")]});
            assert!(super::has_repo_digest(&info, repo, &root));
            assert!(!super::has_repo_digest(&info, repo, &child));
        }
        let info = serde_json::json!({"RepoDigests":[format!("127.0.0.1:1234/temp@{root}"),format!("postgres@{child}")],"Id":root});
        assert!(!super::has_repo_digest(&info, repo, &root));
        assert!(!super::has_repo_digest(
            &serde_json::json!({"RepoDigests":[]}),
            repo,
            &root
        ));
    }
    use super::engine_error;
    #[test]
    fn engine_cancellation_retains_its_source_without_signed_urls() {
        let message =
            engine_error("Get https://cdn.test/foo?secret=abc: context canceled").to_string();
        assert!(message.contains("Engine context canceled"));
        assert!(!message.contains("secret"));
    }
}
