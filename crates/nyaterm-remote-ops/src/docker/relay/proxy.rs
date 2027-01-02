use anyhow::{Context, Result, bail, ensure};
use base64::{
    Engine,
    engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD},
};
use bytes::Bytes;
use std::{convert::Infallible, sync::Arc, time::Duration};

use super::{Body, CancellationToken, Coordinator, Image, Pull, RegistryAuth, answer, digest};
use crate::host::HostTarget;
use http_body_util::{BodyExt, StreamBody};
use hyper::{
    Method, Request, Response,
    body::{Frame, Incoming},
    client::conn::http1 as client,
    server::conn::http1 as server,
    service::service_fn,
    upgrade,
};
use hyper_util::rt::TokioIo;
use tokio::{task::JoinSet, time::timeout};
use zeroize::Zeroizing;

#[derive(Debug)]
pub struct ForwardFailed;

impl std::fmt::Display for ForwardFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Docker Relay forwarding failed")
    }
}

pub struct ApiProxy {
    path: String,
    engine: String,
    coordinator: std::sync::Weak<Coordinator>,
    stop: CancellationToken,
    drain: CancellationToken,
    finished: CancellationToken,
}
impl ApiProxy {
    /// Close admission first. Existing HTTP streams retain their own leases.
    pub async fn drain(self) {
        self.drain.cancel();
        if let Some(coordinator) = self.coordinator.upgrade() {
            coordinator.release_registry()
        }
        self.finished.cancelled().await;
    }

    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn engine(&self) -> &str {
        &self.engine
    }
    pub fn remote_port(&self) -> Option<u16> {
        self.coordinator.upgrade()?.registry_port()
    }

    /// Call on a blocking worker. The only Docker API listener is a remote
    /// Unix socket under an atomically created, owner-only directory.
    pub fn start(target: HostTarget, coordinator: Arc<Coordinator>) -> Result<Self> {
        let HostTarget::Ssh {
            multiplex: Some(ssh),
            ..
        } = &target
        else {
            bail!("SSH required")
        };
        ensure!(
            ssh.same_connection(&coordinator.ssh),
            "stale SSH connection"
        );
        // Setup is already on a blocking worker. Publish Ready only once
        // both reverse forwards have been acknowledged.
        let warm = coordinator.clone();
        ssh.block_on(async move { warm.registry().await.map(|_| ()) })
            .context(ForwardFailed)?;
        ensure!(coordinator.relay_enabled(), "relay retired");
        // A sudo-only account cannot probe /version. Ordinary Docker requests
        // still connect to the Engine with the SSH user's own permissions.
        let dir = format!("/tmp/nyaterm-{}", uuid::Uuid::new_v4().simple());
        let path = format!("{dir}/docker.sock");
        let create = target.run_raw(
            format!("umask 077 && mkdir -m 700 -- {dir}"),
            None,
            Duration::from_secs(10),
        )?;
        ensure!(
            create.exit_status == Some(0),
            "cannot create private Docker Relay directory"
        );
        let owner = SocketOwner {
            target: target.clone(),
            dir,
        };
        let remote = ssh.clone();
        let requested = path.clone();
        let mut listener = ssh
            .block_on(async move {
                timeout(
                    Duration::from_secs(12),
                    remote.forward_unix_socket(requested),
                )
                .await?
            })
            .context(ForwardFailed)?;
        let checked=target.run_raw(format!("test -S {path} && test ! -L {path} && chmod 600 -- {path} && test \"$(stat -c %u {path})\" = \"$(id -u)\""),None,Duration::from_secs(10))?;
        ensure!(
            checked.exit_status == Some(0),
            "cannot secure Docker Relay socket"
        );
        let stop = CancellationToken::new();
        let engine = coordinator.socket.clone();
        let current = Arc::downgrade(&coordinator);
        let finished = CancellationToken::new();
        let done = finished.clone().drop_guard();
        let shutdown = stop.child_token();
        let drain = CancellationToken::new();
        let draining = drain.clone();
        ssh.runtime_handle().spawn(async move {
            let _done = done;
            let mut jobs = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    _ = shutdown.cancelled() => break,
                    _ = draining.cancelled() => break,
                    _ = jobs.join_next(), if !jobs.is_empty() => (),
                    channel = listener.accept(), if jobs.len() < 32 => {
                        let Some(channel) = channel else { break };
                        let coordinator = coordinator.clone();
                        let token = shutdown.clone();
                        jobs.spawn(serve_api(channel, draining.clone(), move |request| {
                            dispatch(request, coordinator.clone(), token.clone())
                        }));
                    }
                }
            }
            let _ = timeout(Duration::from_secs(10), listener.close()).await;
            tokio::task::spawn_blocking(move || drop(owner));
            if draining.is_cancelled() {
                while !jobs.is_empty() {
                    tokio::select! {
                        _ = shutdown.cancelled() => break,
                        _ = jobs.join_next() => ()
                    }
                }
            }
            shutdown.cancel();
            jobs.shutdown().await;
        });
        Ok(Self {
            path,
            engine,
            coordinator: current,
            drain,
            finished,
            stop,
        })
    }
}
async fn serve_api<S, F, Fut>(stream: S, drain: CancellationToken, handler: F)
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    F: Fn(Request<Incoming>) -> Fut,
    Fut: Future<Output = Result<Response<Body>>>,
{
    let service = service_fn(|request| async {
        let response = if drain.is_cancelled() {
            answer(503, r#"{"message":"Docker Relay retired"}"#)
        } else {
            handler(request)
                .await
                .unwrap_or_else(|_| answer(502, r#"{"message":"Docker Relay API unavailable"}"#))
        };
        Ok::<_, Infallible>(response)
    });
    let connection = server::Builder::new()
        .timer(hyper_util::rt::TokioTimer::new())
        .header_read_timeout(Duration::from_secs(20))
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades();
    tokio::pin!(connection);
    tokio::select! {
        _ = drain.cancelled() => {
            connection.as_mut().graceful_shutdown();
            let _ = connection.await;
        }
        _ = &mut connection => (),
    }
}

impl Drop for ApiProxy {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

struct SocketOwner {
    target: HostTarget,
    dir: String,
}
impl Drop for SocketOwner {
    fn drop(&mut self) {
        let dir = &self.dir;
        let _=self.target.run_raw(format!("test ! -L {dir} && test \"$(stat -c %u {dir})\" = \"$(id -u)\" && {{ if test -S {dir}/docker.sock; then rm -- {dir}/docker.sock; fi; rmdir -- {dir}; }}"),None,Duration::from_secs(10));
    }
}

fn is_create(path: &str) -> bool {
    if path == "/images/create" {
        return true;
    }
    let Some(version) = path
        .strip_prefix("/v")
        .and_then(|p| p.strip_suffix("/images/create"))
    else {
        return false;
    };
    version.split_once('.').is_some_and(|(major, minor)| {
        [major, minor]
            .iter()
            .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit()))
    })
}

fn parse_pull<B>(req: &Request<B>) -> Result<Option<Pull>> {
    if req.method() != Method::POST || !is_create(req.uri().path()) {
        return Ok(None);
    }
    let mut image = None;
    let mut tag = None;
    let mut platform = None;
    let mut unsupported = false;
    for (key, value) in
        url::form_urlencoded::parse(req.uri().query().unwrap_or_default().as_bytes())
    {
        match key.as_ref() {
            "fromImage" if image.is_none() => image = Some(value.into_owned()),
            "tag" if tag.is_none() => tag = Some(value.into_owned()),
            "platform" if platform.is_none() => platform = Some(value.into_owned()),
            _ => unsupported = true,
        }
    }
    let Some(mut image) = image else {
        return Ok(None);
    };
    // Unsupported pull options must not turn a forced relay into a native pull.
    if unsupported || image.is_empty() || tag.as_deref() == Some("") {
        bail!("unsupported relay request");
    }
    if let Some(tag) = tag {
        image.push(if digest(&tag) { '@' } else { ':' });
        image.push_str(&tag);
    }
    let parsed = Image::parse(&image)?;
    let mut engine_auth = req.headers().get("x-registry-auth").cloned();
    let mut auth = RegistryAuth::Anonymous;
    if let Some(value) = &mut engine_auth {
        value.set_sensitive(true);
        let bytes = Zeroizing::new(
            URL_SAFE
                .decode(value.as_bytes())
                .or_else(|_| URL_SAFE_NO_PAD.decode(value.as_bytes()))?,
        );
        #[derive(serde::Deserialize, Default)]
        #[serde(default)]
        struct Credentials {
            username: String,
            password: String,
            serveraddress: String,
            registrytoken: String,
            identitytoken: String,
        }
        let credentials: Credentials = serde_json::from_slice(&bytes)?;
        let address = credentials
            .serveraddress
            .trim_start_matches("https://")
            .trim_end_matches('/')
            .trim_end_matches("/v1");
        ensure!(
            address.is_empty()
                || address == parsed.registry
                || (parsed.registry == "docker.io"
                    && matches!(address, "index.docker.io" | "registry-1.docker.io")),
            "invalid registry credential scope"
        );
        ensure!(
            credentials.identitytoken.is_empty(),
            "identity token requires direct mode"
        );
        if !credentials.registrytoken.is_empty() {
            auth = RegistryAuth::Bearer(credentials.registrytoken.into())
        } else if !credentials.username.is_empty() {
            auth = RegistryAuth::Basic(credentials.username, credentials.password.into())
        }
    }
    Ok(Some(Pull {
        image,
        platform,

        auth,
    }))
}

fn cli_image(query: &str) -> Result<String> {
    ensure!(query.len() <= 1536, "invalid image");
    let mut fields = url::form_urlencoded::parse(query.as_bytes());
    let Some((name, value)) = fields.next() else {
        bail!("missing image")
    };
    ensure!(name == "image" && fields.next().is_none(), "invalid image");
    let image = Image::parse(&value)?;
    ensure!(
        !digest(&image.reference) && !value.starts_with('-'),
        "unsupported image"
    );
    Ok(value.into_owned())
}

async fn cli_response(query: &str, coordinator: &Coordinator) -> Result<Response<Body>> {
    let Ok(image) = cli_image(query) else {
        return Ok(answer(400, "invalid image"));
    };
    let (registry, mapping, tag) = coordinator.cli_mapping(&image).await?;
    let first = Bytes::from(format!("{}:{tag}\n", mapping.repository));
    // curl holds the stream open for the duration of the foreground CLI.
    // Heartbeats detect a closed pipe, including Ctrl-C and shell exit.
    let stream = futures::stream::unfold(
        (Some(first), registry, mapping),
        |(first, registry, mapping)| async move {
            let data = if let Some(line) = first {
                line
            } else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                Bytes::from_static(b"\n")
            };
            Some((
                Ok::<_, std::io::Error>(Frame::data(data)),
                (None, registry, mapping),
            ))
        },
    );
    Ok(Response::builder()
        .header("content-type", "text/plain")
        .header("cache-control", "no-store")
        .body(StreamBody::new(stream).boxed_unsync())?)
}

async fn dispatch(
    mut request: Request<Incoming>,
    coordinator: Arc<Coordinator>,

    stop: CancellationToken,
) -> Result<Response<Body>> {
    if !coordinator.relay_enabled() {
        return Ok(answer(503, r#"{"message":"Docker Relay retired"}"#));
    }
    if request.uri().path() == "/nyaterm/cli-map" {
        if request.method() != Method::GET {
            return Ok(answer(405, ""));
        }
        return cli_response(request.uri().query().unwrap_or_default(), &coordinator).await;
    }
    let pull = match parse_pull(&request) {
        Ok(v) => v,
        Err(_) => {
            return Ok(answer(
                400,
                r#"{"message":"Unsupported Docker Relay pull or registry credentials"}"#,
            ));
        }
    };
    if let Some(pull) = pull {
        let (tx, rx) = tokio::sync::mpsc::channel::<Bytes>(32);
        let cancel = stop.child_token();
        let session_stop = stop.clone();
        let disconnected = cancel.clone();
        let closed = tx.clone();
        let monitor = tokio::spawn(async move {
            closed.closed().await;
            disconnected.cancel()
        });
        tokio::spawn(async move {
            let events = tx.clone();
            let result = coordinator
                .pull(pull, cancel.clone(), move |event| {
                    let mut bytes = serde_json::to_vec(&event.message)?;
                    bytes.push(b'\n');
                    match events.try_send(bytes.into()) {
                        Ok(()) | Err(tokio::sync::mpsc::error::TrySendError::Full(_)) => Ok(()),
                        Err(_) => bail!("client disconnected"),
                    }
                })
                .await;
            let message = match result {
                Ok(()) => serde_json::json!({"status":"Pull complete"}),
                Err(_) if cancel.is_cancelled() => {
                    let reason = if session_stop.is_cancelled() {
                        "SSH relay session closed"
                    } else {
                        "Docker CLI disconnected"
                    };
                    tracing::info!(stage = "api_stream", reason, "Docker pull terminated");
                    serde_json::json!({"error":reason,"errorDetail":{"message":reason}})
                }
                Err(e) => {
                    serde_json::json!({"error":e.to_string(),"errorDetail":{"message":e.to_string()}})
                }
            };
            let _ = tx.send(format!("{message}\n").into()).await;
            monitor.abort();
        });
        let stream = futures::stream::unfold(rx, |mut rx| async move {
            rx.recv()
                .await
                .map(|data| (Ok::<_, std::io::Error>(Frame::data(data)), rx))
        });
        return Ok(Response::builder()
            .header("content-type", "application/json")
            .body(StreamBody::new(stream).boxed_unsync())?);
    }
    let stream = timeout(
        Duration::from_secs(15),
        coordinator.ssh.open_unix_stream(&coordinator.socket),
    )
    .await??;
    let (mut sender, connection) = client::handshake(TokioIo::new(stream)).await?;
    tokio::spawn(async move {
        let _ = connection.with_upgrades().await;
    });
    let incoming = upgrade::on(&mut request);
    let mut response = sender.send_request(request).await?;
    if response.status() == 101 {
        let outgoing = upgrade::on(&mut response);
        tokio::spawn(async move {
            if let Ok((a, b)) = tokio::try_join!(incoming, outgoing) {
                let mut a = TokioIo::new(a);
                let mut b = TokioIo::new(b);
                tokio::select! {
                    _=stop.cancelled()=>(),
                    _=tokio::io::copy_bidirectional(&mut a,&mut b)=>()
                }
            }
        });
    }
    Ok(response.map(|body| body.map_err(std::io::Error::other).boxed_unsync()))
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn relay_drain_finishes_admitted_response_and_closes_keep_alive() {
        use super::{CancellationToken, TokioIo, answer, client, serve_api};
        use http_body_util::{BodyExt, Empty};
        use std::sync::Arc;
        use std::sync::atomic::{AtomicUsize, Ordering};
        let drain = CancellationToken::new();
        let started = CancellationToken::new();
        let finish = CancellationToken::new();
        let count = Arc::new(AtomicUsize::new(0));
        let (a, b) = tokio::io::duplex(4096);
        let server = tokio::spawn(serve_api(a, drain.clone(), {
            let started = started.clone();
            let finish = finish.clone();
            let count = count.clone();
            move |_| {
                let finish = finish.clone();
                count.fetch_add(1, Ordering::SeqCst);
                started.cancel();
                async move {
                    finish.cancelled().await;
                    Ok(answer(200, "complete"))
                }
            }
        }));
        let (mut sender, connection) = client::handshake(TokioIo::new(b)).await.unwrap();
        tokio::spawn(connection);
        let request = || hyper::Request::new(Empty::<bytes::Bytes>::new());
        let first = sender.send_request(request());
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            started.cancelled().await;
            drain.cancel();
            finish.cancel();
            let body = first.await.unwrap().collect().await.unwrap().to_bytes();
            assert_eq!(body, "complete");
            server.await.unwrap();
            assert!(sender.send_request(request()).await.is_err());
            assert_eq!(count.load(Ordering::SeqCst), 1);
        })
        .await
        .unwrap();
    }

    #[test]
    fn cli_mapping_accepts_one_tag_and_rejects_digest_or_options() {
        assert_eq!(
            super::cli_image("image=library%2Falpine%3A3").unwrap(),
            "library/alpine:3"
        );
        for raw in [
            "image=--help",
            "image=alpine&image=busybox",
            "image=x%0A",
            "image=foo;id",
            "other=foo",
            "",
        ] {
            assert!(super::cli_image(raw).is_err());
        }
        assert!(super::cli_image(&format!("image=foo@sha256:{}", "a".repeat(64))).is_err());
    }

    use super::{Request, parse_pull};
    #[test]
    fn only_explicit_pulls_are_rewritten() {
        let parse = |url: &str| parse_pull(&Request::post(url).body(()).unwrap()).unwrap();
        let pull = parse(
            "/v1.48/images/create?fromImage=ghcr.io%2Fone%2Fapp&tag=v2&platform=linux%2Farm64",
        )
        .unwrap();
        assert_eq!(pull.image, "ghcr.io/one/app:v2");
        assert_eq!(pull.platform.as_deref(), Some("linux/arm64"));
        assert!(parse("/images/create?fromSrc=-&repo=test").is_none());
        assert!(parse("/v1.48/containers/create?fromImage=nginx").is_none());
        assert_eq!(
            parse("/images/create?fromImage=nginx").unwrap().image,
            "nginx"
        );
    }

    #[test]
    fn forced_relay_never_forwards_unhandled_pulls_to_the_engine() {
        for query in [
            "fromImage=nginx&tag=",
            "extra=1&fromImage=nginx",
            "fromSrc=-&fromImage=nginx",
            "fromImage=&fromImage=nginx",
        ] {
            let request = Request::post(format!("/images/create?{query}"))
                .body(())
                .unwrap();
            assert!(parse_pull(&request).is_err());
        }
    }
}
