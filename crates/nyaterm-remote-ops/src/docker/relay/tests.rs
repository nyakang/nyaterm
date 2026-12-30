use super::{Image, Network, RegistryAuth, Route, Routes, serve, upstream::Upstream};
use std::sync::Arc;

#[test]
fn conflicting_root_digests_are_never_reported_as_verified() {
    let mut root = super::RootDigest::default();
    root.observe("sha256:bad");
    assert_eq!(root, super::RootDigest::Unknown);
    for hex in ["a", "a", "b", "a"] {
        root.observe(&format!("sha256:{}", hex.repeat(64)));
    }
    assert_eq!(root, super::RootDigest::Conflict);
}

#[test]
fn references_separate_ports_tags_and_pins() {
    let image = Image::parse("nginx").unwrap();
    assert_eq!(
        image,
        Image::parse("docker.io/library/nginx:latest").unwrap()
    );
    let custom = Image::parse("registry.example.com:5000/project/app:v2").unwrap();
    assert_eq!(custom.registry, "registry.example.com:5000");
    assert_eq!(custom.repository, "project/app");
    assert_eq!(custom.reference, "v2");
    assert!(Image::parse(&format!("nginx@sha256:{}", "a".repeat(64))).is_ok());
    for bad in [
        "x/../z",
        "a:",
        "x//z",
        "foo@bad",
        "nginx;id",
        "example.com/a?x",
        "/x",
        "bad..name",
    ] {
        assert!(Image::parse(bad).is_err(), "{bad}");
    }
}

#[tokio::test]
async fn registry_is_read_only_and_rejects_unknown_mappings() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v2/", listener.local_addr().unwrap());
    let worker = tokio::spawn(serve(listener, Arc::new(Routes::default())));
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    assert_eq!(client.get(&url).send().await.unwrap().status(), 200);
    assert_eq!(client.post(&url).send().await.unwrap().status(), 405);
    assert_eq!(
        client
            .get(format!("{url}a/b/manifests/latest"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    worker.abort();
}

#[tokio::test]
#[ignore = "requires Docker Hub network access"]
async fn public_registry_manifest_and_layer() {
    let image = Image::parse("hello-world").unwrap();
    let egress = std::env::var("NYATERM_TEST_RELAY_PROXY")
        .map(|url| Network::Proxy(url.into()))
        .unwrap_or(Network::Direct);
    let client = Upstream::new(&image, &egress, RegistryAuth::Anonymous, &[]).unwrap();
    let routes = Arc::new(Routes::default());
    let root = Arc::default();
    routes.lock().unwrap().insert(
        "fixture".into(),
        Arc::new(Route {
            root: Arc::clone(&root),
            image,
            client,
            failure: Default::default(),
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v2/fixture", listener.local_addr().unwrap());
    let worker = tokio::spawn(serve(listener, routes));
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let index=client.get(format!("{url}/manifests/latest")).header("accept","application/vnd.oci.image.index.v1+json, application/vnd.docker.distribution.manifest.list.v2+json").send().await.unwrap().error_for_status().unwrap().json::<serde_json::Value>().await.unwrap();
    let observed = root.lock().unwrap().clone();
    assert!(matches!(observed, super::RootDigest::Observed(_)));
    let pin = index["manifests"][0]["digest"].as_str().unwrap();
    let manifest=client.get(format!("{url}/manifests/{pin}")).header("accept","application/vnd.oci.image.manifest.v1+json, application/vnd.docker.distribution.manifest.v2+json").send().await.unwrap().error_for_status().unwrap().json::<serde_json::Value>().await.unwrap();
    let layer = &manifest["layers"][0];
    let blob = client
        .get(format!("{url}/blobs/{}", layer["digest"].as_str().unwrap()))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    assert_eq!(
        blob.bytes().await.unwrap().len() as u64,
        layer["size"].as_u64().unwrap()
    );
    assert_eq!(*root.lock().unwrap(), observed);
    worker.abort();
}
