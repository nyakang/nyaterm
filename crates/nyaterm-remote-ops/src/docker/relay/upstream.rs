use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, ensure};
use hyper::{HeaderMap, Method};
use reqwest::{Client, Proxy, Response, Url, redirect::Policy};
use zeroize::Zeroizing;

use super::Image;

/// Pins the addresses actually used for each connection so a later DNS answer
/// cannot rebind an approved hostname to a different IP mid-pull.
struct RegistryDns {
    proxy_host: Option<String>,
    allow_private: bool,
    cache: Arc<Mutex<HashMap<String, Arc<Vec<SocketAddr>>>>>,
}

fn allowed_ip(ip: IpAddr, allow_private: bool) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) if allow_private => {
            !ip.is_unspecified() && !ip.is_multicast() && !ip.is_broadcast()
        }
        IpAddr::V4(ip) => {
            !ip.is_private()
                && !ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_multicast()
                && !ip.is_broadcast()
                && !ip.is_documentation()
                && ip.octets()[0] != 0
                && ip.octets()[0] < 224
                && !(ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
        }
        IpAddr::V6(ip) if allow_private => !ip.is_unspecified() && !ip.is_multicast(),
        IpAddr::V6(ip) => ip.segments()[0] & 0xe000 == 0x2000,
    }
}

impl reqwest::dns::Resolve for RegistryDns {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let allow_private = self.allow_private || self.proxy_host.as_deref() == Some(name.as_str());
        let cache = Arc::clone(&self.cache);
        Box::pin(async move {
            let key = name.as_str().to_owned();
            if let Some(pinned) = cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(&key)
                .cloned()
            {
                return Ok(Box::new((*pinned).clone().into_iter()) as reqwest::dns::Addrs);
            }
            let addresses = tokio::net::lookup_host((key.as_str(), 0))
                .await?
                .filter(|address| allowed_ip(address.ip(), allow_private))
                .collect::<Vec<_>>();
            let pinned = Arc::new(addresses);
            let mut guard = cache
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if guard.len() < 64 {
                guard.insert(key, Arc::clone(&pinned));
            }
            Ok(Box::new((*pinned).clone().into_iter()) as reqwest::dns::Addrs)
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Network {
    System,
    Direct,
    Proxy(Zeroizing<String>),
}

/// Validate a settings draft without resolving a host or sending a request.
pub fn valid_proxy_setting(address: &str) -> bool {
    address.trim().is_empty() || parse_proxy(address.trim()).is_ok()
}

fn parse_proxy(address: &str) -> Result<Proxy> {
    ensure!(
        address.contains("://")
            && !address.chars().any(char::is_whitespace)
            && !address.ends_with(':'),
        "invalid proxy address"
    );
    let proxy = Url::parse(address).map_err(|_| anyhow::anyhow!("invalid proxy address"))?;
    ensure!(
        matches!(proxy.scheme(), "http" | "https" | "socks5h" | "socks5"),
        "invalid proxy protocol"
    );
    ensure!(
        proxy.host_str().is_some()
            && proxy.query().is_none()
            && proxy.fragment().is_none()
            && proxy.path().trim_matches('/').is_empty(),
        "invalid proxy address"
    );
    let addr = if proxy.scheme().eq_ignore_ascii_case("socks5") {
        format!("socks5h:{}", &proxy.as_str()[proxy.scheme().len() + 1..])
    } else {
        proxy.to_string()
    };
    ensure!(proxy.port() != Some(0), "invalid proxy port");
    Proxy::all(addr).map_err(|_| anyhow::anyhow!("invalid proxy"))
}

pub enum RegistryAuth {
    Anonymous,
    Basic(String, Zeroizing<String>),
    Bearer(Zeroizing<String>),
}

pub(super) struct Upstream {
    client: Client,
    explicit_proxy: bool,
    origin: Url,
    custom: bool,
    auth: RegistryAuth,
    token: tokio::sync::Mutex<Option<Zeroizing<String>>>,
}

fn approved_host_matches(entry: &str, host: &str) -> bool {
    let trimmed = entry
        .trim()
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_end_matches('/');
    trimmed.eq_ignore_ascii_case(host)
}

fn allowed_redirect(origin: &Url, url: &Url, custom: bool) -> bool {
    if url.scheme() != origin.scheme()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    if url.origin() == origin.origin() {
        return true;
    }
    if custom || url.scheme() != "https" || url.port().is_some() {
        return false;
    }
    let host = url.host_str().unwrap_or_default();
    match origin.host_str() {
        Some("registry-1.docker.io") => matches!(
            host,
            "production.cloudflare.docker.com"
                | "production.cloudfront.docker.com"
                | "docker-images-prod.6aa30f8b08e16409b46e0173d6de2f56.r2.cloudflarestorage.com"
        ),
        Some("ghcr.io") => host == "pkg-containers.githubusercontent.com",
        Some("quay.io") => host.ends_with(".quay.io") && host.starts_with("cdn"),
        _ => false,
    }
}

fn challenge_field<'a>(fields: &'a str, key: &str) -> Option<&'a str> {
    fields.split(',').find_map(|p| {
        let (k, v) = p.trim().split_once('=')?;
        k.eq_ignore_ascii_case(key).then(|| v.trim_matches('"'))
    })
}

impl Upstream {
    // A custom registry must be part of trusted local configuration. Never
    // construct the allowlist from a remote Docker API request.
    pub(super) fn new(
        image: &Image,
        network: &Network,
        auth: RegistryAuth,
        approved: &[String],
    ) -> Result<Self> {
        let (origin, custom) = match image.registry.as_str() {
            "docker.io" => (Url::parse("https://registry-1.docker.io/")?, false),
            "ghcr.io" | "quay.io" => (Url::parse(&format!("https://{}/", image.registry))?, false),
            other => {
                let entry = approved
                    .iter()
                    .find(|item| approved_host_matches(item, other))
                    .ok_or_else(|| anyhow::anyhow!("registry requires local approval"))?;
                let raw = if entry.starts_with("http://") || entry.starts_with("https://") {
                    entry.trim().to_owned()
                } else {
                    format!("https://{}", entry.trim())
                };
                let url = Url::parse(&raw)?;
                let host_with_port = match (url.host_str(), url.port()) {
                    (Some(host), Some(port)) => format!("{host}:{port}"),
                    (Some(host), None) => host.to_owned(),
                    _ => String::new(),
                };
                ensure!(
                    host_with_port.eq_ignore_ascii_case(other)
                        && url.path() == "/"
                        && url.query().is_none()
                        && url.username().is_empty()
                        && url.password().is_none(),
                    "invalid approved registry"
                );
                (url, true)
            }
        };
        let builder = Client::builder()
            .dns_resolver(Arc::new(RegistryDns {
                proxy_host: match network {
                    Network::Proxy(address) => Url::parse(address)
                        .ok()
                        .and_then(|url| url.host_str().map(str::to_owned)),
                    _ => None,
                },
                allow_private: custom,
                cache: Arc::new(Mutex::new(HashMap::new())),
            }))
            .https_only(origin.scheme() == "https")
            .redirect(Policy::none())
            .connect_timeout(Duration::from_secs(12))
            .read_timeout(Duration::from_secs(45))
            .no_gzip()
            .no_brotli()
            .no_zstd()
            .no_deflate();
        let builder = match network {
            // OS routing (including TUN) still applies. Do not silently adopt
            // environment proxies or a desktop PAC configuration.
            Network::Direct | Network::System => builder.no_proxy(),
            Network::Proxy(address) => builder.no_proxy().proxy(parse_proxy(address)?),
        };
        let client = builder
            .build()
            .map_err(|_| anyhow::anyhow!("cannot create registry client"))?;
        Ok(Self {
            client,
            explicit_proxy: matches!(network, Network::Proxy(_)),
            origin,
            custom,
            auth,
            token: Default::default(),
        })
    }

    async fn exchange(&self, image: &Image, fields: &str) -> Result<Zeroizing<String>> {
        let realm = challenge_field(fields, "realm")
            .ok_or_else(|| anyhow::anyhow!("missing token realm"))?;
        let mut url = Url::parse(realm).map_err(|_| anyhow::anyhow!("invalid token realm"))?;
        ensure!(
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && (url.origin() == self.origin.origin()
                    || (image.registry == "docker.io"
                        && url.as_str() == "https://auth.docker.io/token")),
            "untrusted token service"
        );
        if let Some(service) = challenge_field(fields, "service") {
            url.query_pairs_mut().append_pair("service", service);
        }
        url.query_pairs_mut()
            .append_pair("scope", &format!("repository:{}:pull", image.repository));
        let mut request = self.client.get(url);
        if let RegistryAuth::Basic(user, password) = &self.auth {
            request = request.basic_auth(user, Some(password.as_str()));
        }
        let mut response = request
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|_| anyhow::anyhow!("token service unavailable"))?;
        ensure!(
            response.status().is_success(),
            "token service rejected authentication"
        );
        let mut bytes = Zeroizing::new(Vec::new());
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| anyhow::anyhow!("token read failed"))?
        {
            ensure!(
                bytes.len() + chunk.len() <= 65536,
                "oversized token response"
            );
            bytes.extend_from_slice(&chunk);
        }
        #[derive(serde::Deserialize)]
        struct Grant {
            token: Option<String>,
            access_token: Option<String>,
        }
        let grant: Grant =
            serde_json::from_slice(&bytes).map_err(|_| anyhow::anyhow!("invalid token reply"))?;
        Ok(Zeroizing::new(
            grant
                .token
                .or(grant.access_token)
                .filter(|t| !t.is_empty())
                .ok_or_else(|| anyhow::anyhow!("missing token"))?,
        ))
    }

    pub(super) async fn fetch(
        &self,
        image: &Image,
        kind: &str,
        reference: &str,
        method: &Method,
        headers: &HeaderMap,
    ) -> Result<Response> {
        let mut url = self
            .origin
            .join(&format!("v2/{}/{kind}/{reference}", image.repository))?;
        let mut token = self.token.lock().await.clone();
        let mut challenged = false;
        let mut retries = 0;
        let mut redirects = 0;
        loop {
            let mut request = self.client.request(method.clone(), url.clone());
            for key in ["accept", "range", "if-range", "if-none-match"] {
                for value in headers.get_all(key) {
                    request = request.header(key, value);
                }
            }
            if url.origin() == self.origin.origin() {
                if let Some(value) = &token {
                    request = request.bearer_auth(value.as_str());
                } else {
                    match &self.auth {
                        RegistryAuth::Anonymous => (),
                        RegistryAuth::Basic(user, password) if challenged => {
                            request = request.basic_auth(user, Some(password.as_str()))
                        }
                        RegistryAuth::Basic(..) => (),
                        RegistryAuth::Bearer(value) => {
                            request = request.bearer_auth(value.as_str())
                        }
                    }
                }
            }
            let result = request.send().await;
            if retries < 2
                && match &result {
                    Err(e) => e.is_connect() || e.is_timeout(),
                    Ok(r) => matches!(r.status().as_u16(), 502..=504),
                }
            {
                retries += 1;
                tokio::time::sleep(Duration::from_millis(200 * retries)).await;
                continue;
            }
            let response = result.map_err(|error| {
                let reason = if error.is_timeout() {
                    "upstream timeout"
                } else if self.explicit_proxy {
                    "explicit proxy or proxied TLS connection failed"
                } else {
                    "registry connection failed"
                };
                anyhow::anyhow!(reason)
            })?;
            match response.status().as_u16() {
                401 if !challenged && redirects == 0 => {
                    let Some((scheme, fields)) = response
                        .headers()
                        .get("www-authenticate")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.split_once(' '))
                    else {
                        return Ok(response);
                    };
                    challenged = true;
                    if scheme.eq_ignore_ascii_case("bearer") {
                        let mut shared = self.token.lock().await;
                        if *shared == token {
                            *shared = Some(self.exchange(image, fields).await?);
                        }
                        token = shared.clone();
                    } else if !scheme.eq_ignore_ascii_case("basic")
                        || !matches!(&self.auth, RegistryAuth::Basic(..))
                    {
                        return Ok(response);
                    }
                }
                301 | 302 | 303 | 307 | 308 => {
                    ensure!(redirects < 5, "too many redirects");
                    let next = response
                        .headers()
                        .get("location")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| url.join(v).ok())
                        .ok_or_else(|| anyhow::anyhow!("invalid redirect"))?;
                    ensure!(
                        allowed_redirect(&self.origin, &next, self.custom),
                        "untrusted redirect"
                    );
                    redirects += 1;
                    url = next;
                }
                _ => return Ok(response),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Image, Network, RegistryAuth, Upstream, allowed_ip, allowed_redirect};
    use reqwest::Url;

    #[test]
    fn proxy_settings_validate_before_commit() {
        for valid in [
            "",
            "  ",
            " https://proxy.example:8443 ",
            "http://localhost:8080",
            "socks5://[::1]:1080",
        ] {
            assert!(super::valid_proxy_setting(valid));
        }
        for invalid in [
            "http:",
            "http:proxy",
            "http://proxy:",
            "socks5://",
            "http://proxy:0",
            "http://proxy/path",
            "https://host?query",
            "ftp://proxy",
        ] {
            assert!(!super::valid_proxy_setting(invalid));
        }
    }

    #[test]
    fn invalid_explicit_proxy_is_never_treated_as_direct() {
        let image = Image::parse("hello-world").unwrap();
        for url in [
            "ftp://localhost:80",
            "https://localhost:80/not-a-proxy",
            "broken",
        ] {
            let proxy = Network::Proxy(url.to_owned().into());
            assert!(Upstream::new(&image, &proxy, RegistryAuth::Anonymous, &[]).is_err());
        }
    }

    #[test]
    fn custom_registry_requires_explicit_local_approval() {
        let image = Image::parse("registry.internal:5000/team/app:v1").unwrap();
        assert!(Upstream::new(&image, &Network::Direct, RegistryAuth::Anonymous, &[]).is_err());
        let client = Upstream::new(
            &image,
            &Network::Direct,
            RegistryAuth::Anonymous,
            &["registry.internal:5000".into()],
        )
        .unwrap();
        assert_eq!(client.origin.as_str(), "https://registry.internal:5000/");
        assert!(client.custom);
        assert!(client.origin.username().is_empty());
    }

    #[test]
    fn insecure_http_requires_explicit_opt_in() {
        let image = Image::parse("registry.internal:5000/team/app:v1").unwrap();
        let client = Upstream::new(
            &image,
            &Network::Direct,
            RegistryAuth::Anonymous,
            &["http://registry.internal:5000".into()],
        )
        .unwrap();
        assert_eq!(client.origin.as_str(), "http://registry.internal:5000/");
        // Built-in registries cannot be downgraded to HTTP via the approval list.
        let hub = Image::parse("nginx").unwrap();
        let hub_client = Upstream::new(
            &hub,
            &Network::Direct,
            RegistryAuth::Anonymous,
            &["http://registry-1.docker.io".into()],
        )
        .unwrap();
        assert_eq!(hub_client.origin.scheme(), "https");
        assert!(!hub_client.custom);
    }

    #[test]
    fn redirects_stay_within_approved_origins() {
        let origin = Url::parse("https://registry-1.docker.io/").unwrap();
        assert!(allowed_redirect(
            &origin,
            &Url::parse("https://production.cloudflare.docker.com/blob").unwrap(),
            false
        ));
        assert!(!allowed_redirect(
            &origin,
            &Url::parse("http://production.cloudflare.docker.com/blob").unwrap(),
            false
        ));
        assert!(!allowed_redirect(
            &origin,
            &Url::parse("https://evil.example/blob").unwrap(),
            false
        ));
        let custom = Url::parse("https://registry.internal:5000/").unwrap();
        assert!(allowed_redirect(
            &custom,
            &Url::parse("https://registry.internal:5000/v2/next").unwrap(),
            true
        ));
        assert!(!allowed_redirect(
            &custom,
            &Url::parse("https://other.internal/v2/next").unwrap(),
            true
        ));
        assert!(!allowed_redirect(
            &custom,
            &Url::parse("http://registry.internal:5000/v2/next").unwrap(),
            true
        ));
    }

    #[test]
    fn private_dns_is_only_allowed_for_approved_registries() {
        let private = "127.0.0.1".parse().unwrap();
        let lan = "10.10.0.4".parse().unwrap();
        let public = "1.1.1.1".parse().unwrap();
        assert!(!allowed_ip(private, false));
        assert!(!allowed_ip(lan, false));
        assert!(allowed_ip(public, false));
        assert!(allowed_ip(private, true));
        assert!(allowed_ip(lan, true));
        assert!(!allowed_ip("0.0.0.0".parse().unwrap(), true));
        assert!(!allowed_ip("224.0.0.1".parse().unwrap(), true));
    }
}
