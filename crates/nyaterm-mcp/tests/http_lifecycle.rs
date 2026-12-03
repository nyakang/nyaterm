use nyaterm_mcp_protocol::http_control::{CONTROL_VERSION, HttpBootstrap, HttpControlEvent};
use std::{process::Stdio, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

async fn start(port: u16, fixed_token: Option<&str>) -> (tokio::process::Child, String) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_nyaterm-mcp"))
        .args(["--transport", "streamable-http", "--managed"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let bootstrap = HttpBootstrap {
        version: CONTROL_VERSION,
        port,
        allowed_origins: vec![],
        http_fixed_token: fixed_token.map(str::to_owned),
        bridge_port: 1,
        bridge_token: "fixture".into(),
        bridge_generation: "fixture".into(),
    };
    let mut bytes = serde_json::to_vec(&bootstrap).unwrap();
    bytes.push(b'\n');
    child
        .stdin
        .as_mut()
        .unwrap()
        .write_all(&bytes)
        .await
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut line = String::new();
    tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
        .await
        .unwrap()
        .unwrap();
    match serde_json::from_str(&line).unwrap() {
        HttpControlEvent::Ready {
            version,
            port: actual,
            token,
        } => {
            assert_eq!(version, CONTROL_VERSION);
            assert_eq!(actual, port);
            (child, token)
        }
        _ => panic!("helper did not become ready"),
    }
}
async fn stop(mut child: tokio::process::Child) {
    drop(child.stdin.take());
    assert!(
        tokio::time::timeout(Duration::from_secs(5), child.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
}

#[tokio::test]
async fn managed_helper_releases_port_on_eof_and_rotates_credentials() {
    let reserve = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = reserve.local_addr().unwrap().port();
    drop(reserve);
    let (first, old) = start(port, None).await;
    stop(first).await;
    let (second, new) = start(port, None).await;
    assert_ne!(old, new);
    let client = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{port}/mcp");
    assert_eq!(
        client
            .get(&url)
            .bearer_auth(old)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        client
            .get(&url)
            .bearer_auth(new)
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    stop(second).await;
    assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
}

#[tokio::test]
async fn managed_helper_keeps_fixed_credentials_across_restarts_and_revokes_replaced_tokens() {
    let reserve = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = reserve.local_addr().unwrap().port();
    drop(reserve);
    let fixed = "a".repeat(64);
    let (first, first_token) = start(port, Some(&fixed)).await;
    assert_eq!(first_token, fixed);
    stop(first).await;
    let (second, second_token) = start(port, Some(&fixed)).await;
    assert_eq!(second_token, first_token);
    let client = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{port}/mcp");
    assert_eq!(
        client
            .get(&url)
            .bearer_auth(&first_token)
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    stop(second).await;
    let replacement = "b".repeat(64);
    let (third, third_token) = start(port, Some(&replacement)).await;
    assert_eq!(third_token, replacement);
    assert_eq!(
        client
            .get(&url)
            .bearer_auth(&fixed)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        client
            .get(&url)
            .bearer_auth(&replacement)
            .send()
            .await
            .unwrap()
            .status(),
        400
    );
    stop(third).await;
    let (fourth, rotating_token) = start(port, None).await;
    assert_ne!(rotating_token, replacement);
    assert_eq!(
        client
            .get(&url)
            .bearer_auth(&replacement)
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    stop(fourth).await;
}

#[tokio::test]
async fn managed_helper_rejects_invalid_fixed_tokens_without_leaking_them() {
    for token in [
        "".to_owned(),
        "private-invalid-token".to_owned(),
        "g".repeat(64),
    ] {
        let reserve = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = reserve.local_addr().unwrap().port();
        drop(reserve);
        let config = serde_json::json!({
            "version": CONTROL_VERSION,
            "port": port,
            "allowed_origins": [],
            "bridge_port": 1,
            "bridge_token": "fixture",
            "bridge_generation": "fixture",
            "http_fixed_token": token,
        });
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_nyaterm-mcp"))
            .args(["--transport", "streamable-http", "--managed"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input
            .write_all(format!("{config}\n").as_bytes())
            .await
            .unwrap();
        // A rejected token must fail startup even while the parent keeps stdin open.
        assert!(
            !tokio::time::timeout(Duration::from_secs(5), child.wait())
                .await
                .unwrap()
                .unwrap()
                .success()
        );
        let output = child.wait_with_output().await.unwrap();
        let event: HttpControlEvent = serde_json::from_slice(&output.stdout).unwrap();
        assert!(matches!(event, HttpControlEvent::Failed { .. }));
        if !token.is_empty() {
            assert!(!String::from_utf8_lossy(&output.stdout).contains(&token));
            assert!(!String::from_utf8_lossy(&output.stderr).contains(&token));
        }
        assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok());
    }
}

#[tokio::test]
async fn managed_helper_rejects_occupied_port_and_malformed_bootstrap() {
    let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    for config in [serde_json::json!({"version":1,"port":occupied.local_addr().unwrap().port(),"allowed_origins":[],"bridge_port":1,"bridge_token":"fixture","bridge_generation":"fixture"}).to_string(),"{}".into()] {
        let mut child=tokio::process::Command::new(env!("CARGO_BIN_EXE_nyaterm-mcp"))
            .args(["--transport","streamable-http","--managed"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).kill_on_drop(true).spawn().unwrap();
        child.stdin.as_mut().unwrap().write_all(format!("{config}\n").as_bytes()).await.unwrap();
        // Keep stdin open: listener/validation failure must not hang in a Tokio stdin worker.
        assert!(!tokio::time::timeout(Duration::from_secs(5),child.wait()).await.unwrap().unwrap().success());
    }
}
