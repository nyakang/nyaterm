mod engine;
mod proxy;
pub use proxy::{ApiProxy, ForwardFailed};
mod upstream;
pub use engine::{CancellationToken, Coordinator, Progress, Pull};

use std::collections::HashMap;
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use anyhow::{Result, ensure};
use bytes::Bytes;
use futures::TryStreamExt;
use http_body_util::{BodyExt, Full, StreamBody, combinators::UnsyncBoxBody};
use hyper::{
    Method, Request, Response,
    body::{Frame, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use nyaterm_transport::{
    SshMultiplexHandle, SshSessionConfig, SshTunnelConfig, SshTunnelManager, SshTunnelMode,
};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use uuid::Uuid;

pub use upstream::{Network, RegistryAuth, valid_proxy_setting};

type Body = UnsyncBoxBody<Bytes, std::io::Error>;
type Routes = Mutex<HashMap<String, Arc<Route>>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub registry: String,
    pub repository: String,
    pub reference: String,
}

fn digest(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|hex| {
        hex.len() == 64
            && hex
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    })
}

fn tag(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with(['.', '-'])
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
}

impl Image {
    pub fn parse(raw: &str) -> Result<Self> {
        ensure!(raw.len() <= 512, "image name too long");
        let (name, pin) = match raw.split_once('@') {
            Some((name, d)) => {
                ensure!(digest(d), "invalid image digest");
                (name, Some(d))
            }
            None => (raw, None),
        };
        let (name, version) = match name.rsplit_once(':') {
            Some((name, t)) if !t.contains('/') => {
                ensure!(tag(t), "invalid tag");
                (name, t)
            }
            _ => (name, "latest"),
        };
        let (host, repo) = match name.split_once('/') {
            Some((h, r))
                if h.contains(['.', ':'])
                    || h == "localhost"
                    || h.bytes().any(|b| b.is_ascii_uppercase()) =>
            {
                (h, r)
            }
            _ => ("docker.io", name),
        };
        ensure!(
            !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-:".contains(&b)),
            "invalid registry"
        );
        let url = url::Url::parse(&format!("https://{host}/"))?;
        ensure!(
            url.host_str().is_some() && !host.ends_with(':') && url.port() != Some(0),
            "invalid registry"
        );
        let mut registry = host.to_ascii_lowercase();
        if matches!(
            registry.as_str(),
            "index.docker.io" | "registry-1.docker.io"
        ) {
            registry = "docker.io".into();
        }
        ensure!(
            repo.len() <= 255
                && repo.split('/').all(|part| {
                    let mut chars = part.bytes().peekable();
                    loop {
                        if !chars
                            .next()
                            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                        {
                            return false;
                        }
                        while chars
                            .next_if(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                            .is_some()
                        {}
                        match chars.next() {
                            None => return true,
                            Some(b'.') => (),
                            Some(b'_') => {
                                chars.next_if_eq(&b'_');
                            }
                            Some(b'-') => while chars.next_if_eq(&b'-').is_some() {},
                            _ => return false,
                        }
                    }
                }),
            "invalid repository"
        );
        let repository = if registry == "docker.io" && !repo.contains('/') {
            format!("library/{repo}")
        } else {
            repo.to_owned()
        };
        Ok(Self {
            registry,
            repository,
            reference: pin.unwrap_or(version).to_owned(),
        })
    }
}

#[derive(Default)]
struct TransferFailure(Mutex<Option<String>>);
impl TransferFailure {
    fn record(&self, stage: &str, detail: &str) {
        let mut first = self.0.lock().unwrap_or_else(|e| e.into_inner());
        first.get_or_insert_with(|| format!("Registry {stage}: {detail}"));
    }
}

// A tag can move between HEAD and GET. Never choose between conflicting
// observations, or substitute a child manifest for its parent index.
#[derive(Default, PartialEq, Debug, Clone)]
enum RootDigest {
    #[default]
    Unknown,
    Observed(String),
    Conflict,
}

impl RootDigest {
    fn observe(&mut self, value: &str) {
        if digest(value) {
            match self {
                Self::Unknown => *self = Self::Observed(value.into()),
                Self::Observed(previous) if previous != value => *self = Self::Conflict,
                _ => {}
            }
        }
    }
}

struct Route {
    root: Arc<Mutex<RootDigest>>,
    failure: Arc<TransferFailure>,
    image: Image,
    client: upstream::Upstream,
}

pub struct Mapping {
    root: Arc<Mutex<RootDigest>>,
    failure: Arc<TransferFailure>,
    routes: Weak<Routes>,
    key: String,
    pub repository: String,
}

impl Drop for Mapping {
    fn drop(&mut self) {
        if let Some(routes) = self.routes.upgrade() {
            routes.lock().unwrap().remove(&self.key);
        }
    }
}

pub struct Registry {
    id: String,
    port: u16,
    routes: Arc<Routes>,
    task: JoinHandle<()>,
    tunnels: SshTunnelManager,
}

impl Registry {
    /// Runs on a blocking worker, as tunnel setup waits for the SSH reply.
    pub fn start(config: SshSessionConfig, ssh: SshMultiplexHandle) -> Result<Self> {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        listener.set_nonblocking(true)?;
        let local = listener.local_addr()?.port();
        let id = Uuid::new_v4().simple().to_string();
        let tunnels = SshTunnelManager::new();
        let runtime = ssh.runtime_handle();
        let info = tunnels.open_with_multiplex(
            SshTunnelConfig {
                id: id.clone(),
                ssh_config: config,
                mode: SshTunnelMode::Remote,
                bind_host: "127.0.0.1".into(),
                listen_port: 0,
                target_host: Some("127.0.0.1".into()),
                target_port: Some(local),
            },
            ssh.clone(),
        )?;
        ensure!(info.listen_port != 0, "server did not allocate a port");
        let routes = Arc::new(Routes::default());
        let state = routes.clone();
        let task=runtime.spawn(async move {
            if let Ok(listener)=TcpListener::from_std(listener){
                tokio::select!{
                    _=serve(listener,state)=>(),
                    _=async {while !ssh.is_closed(){tokio::time::sleep(Duration::from_secs(1)).await;}}=>()
                }
            }
        });
        Ok(Self {
            id,
            port: info.listen_port,
            routes,
            task,
            tunnels,
        })
    }

    pub fn remote_port(&self) -> u16 {
        self.port
    }

    pub fn map(
        &self,
        raw: &str,
        network: &Network,
        auth: RegistryAuth,
        approved: &[String],
    ) -> Result<Mapping> {
        ensure!(
            !self.task.is_finished() && self.tunnels.is_open(&self.id)?,
            "registry offline"
        );
        let image = Image::parse(raw)?;
        let client = upstream::Upstream::new(&image, network, auth, approved)?;
        let key = format!("nyaterm/{}/{}", self.id, Uuid::new_v4().simple());
        let mut routes = self.routes.lock().unwrap();
        ensure!(routes.len() < 64, "too many active pulls");
        let failure = Arc::<TransferFailure>::default();
        let root = Arc::default();
        routes.insert(
            key.clone(),
            Arc::new(Route {
                root: Arc::clone(&root),
                image,
                client,
                failure: failure.clone(),
            }),
        );
        Ok(Mapping {
            root,
            failure,
            routes: Arc::downgrade(&self.routes),
            repository: format!("127.0.0.1:{}/{key}", self.port),
            key,
        })
    }
}

impl Drop for Registry {
    fn drop(&mut self) {
        self.task.abort();
        // Dropping the manager releases its shutdown sender. Joining its
        // blocking worker here would stall GPUI or a Tokio executor.
    }
}

fn answer(status: u16, body: &'static str) -> Response<Body> {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("docker-distribution-api-version", "registry/2.0")
        .body(
            Full::new(Bytes::from_static(body.as_bytes()))
                .map_err(|never| match never {})
                .boxed_unsync(),
        )
        .unwrap()
}

async fn serve(listener: TcpListener, routes: Arc<Routes>) {
    let mut jobs = JoinSet::new();
    loop {
        tokio::select! {
            _=jobs.join_next(),if !jobs.is_empty()=>{},
            result=listener.accept(),if jobs.len()<48=>{
                let Ok((stream,_))=result else{break};
                let routes=routes.clone();
                jobs.spawn(async move{
                    let service=service_fn(move |request| {
                        let routes=routes.clone();
                        async move {
                            let response=handle(request,&routes).await.unwrap_or_else(|_|answer(502,r#"{"errors":[{"code":"UNKNOWN","message":"Registry upstream unavailable"}]}"#));
                            Ok::<_,std::convert::Infallible>(response)
                        }
                    });
                    let _=http1::Builder::new().timer(hyper_util::rt::TokioTimer::new()).header_read_timeout(Duration::from_secs(15)).max_buf_size(32768).serve_connection(TokioIo::new(stream),service).await;
                });
            }
        }
    }
}

async fn handle(req: Request<Incoming>, routes: &Routes) -> Result<Response<Body>> {
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        return Ok(answer(405, ""));
    }
    let path = req.uri().path();
    if path == "/v2/" {
        return Ok(answer(200, "{}"));
    }
    let missing = || {
        answer(
            404,
            r#"{"errors":[{"code":"NAME_UNKNOWN","message":"Unknown image mapping"}]}"#,
        )
    };
    let Some((key, kind, reference)) = path
        .strip_prefix("/v2/")
        .and_then(|s| s.rsplit_once('/'))
        .and_then(|(s, r)| s.rsplit_once('/').map(|(k, t)| (k, t, r)))
    else {
        return Ok(missing());
    };
    let route = routes.lock().unwrap().get(key).cloned();
    let Some(route) = route else {
        return Ok(missing());
    };
    if !match kind {
        "blobs" => digest(reference),
        "manifests" => reference == route.image.reference || digest(reference),
        _ => false,
    } {
        return Ok(missing());
    }
    let response = route
        .client
        .fetch(&route.image, kind, reference, req.method(), req.headers())
        .await
        .inspect_err(|error| {
            // Never include upstream URLs, authentication challenges or signed queries.
            let detail = match error.to_string().as_str() {
                "explicit proxy or proxied TLS connection failed" => {
                    "explicit proxy or proxied TLS connection failed"
                }
                "upstream timeout" => "upstream timeout",
                "token service unavailable" => "token service unavailable",
                "token service rejected authentication" => "token service rejected authentication",
                "untrusted redirect" => "untrusted CDN redirect",
                _ => "upstream request failed",
            };
            route.failure.record(kind, detail);
        })?;
    let status = response.status();
    if status.as_u16() == 200
        && kind == "manifests"
        && reference == route.image.reference
        && let Some(value) = response
            .headers()
            .get("docker-content-digest")
            .and_then(|v| v.to_str().ok())
    {
        route
            .root
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .observe(value);
    }
    if status.is_server_error() || matches!(status.as_u16(), 401 | 403 | 407 | 429) {
        route.failure.record(kind, &status.to_string());
    }
    let mut out = Response::builder().status(status);
    for key in [
        "content-type",
        "content-length",
        "content-range",
        "accept-ranges",
        "docker-content-digest",
        "docker-distribution-api-version",
        "etag",
        "retry-after",
        "content-encoding",
    ] {
        if let Some(v) = response.headers().get(key) {
            out = out.header(key, v);
        }
    }
    let stream = response
        .bytes_stream()
        .map_ok(Frame::data)
        .map_err(move |_| {
            route.failure.record("body", "upstream stream interrupted");
            std::io::Error::other("registry stream interrupted")
        });
    Ok(out.body(StreamBody::new(stream).boxed_unsync())?)
}

#[cfg(test)]
mod tests;
