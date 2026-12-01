use std::future::pending;
use std::time::Duration;

use crate::session_config::{SshProxyConfig, SshSessionConfig};
use crate::ssh_connection::timeouts::{connect_with_timeout, tunnel_startup_timeout};

fn proxy_config(protocol: &str) -> SshSessionConfig {
    SshSessionConfig {
        proxy: Some(SshProxyConfig {
            protocol: protocol.into(),
            host: String::new(),
            port: 0,
            command: Some("proxy-test".into()),
            username: None,
            password: None,
        }),
        ..Default::default()
    }
}

#[tokio::test(start_paused = true)]
async fn proxy_command_can_complete_browser_login_after_thirty_seconds() {
    let config = proxy_config("proxycommand");
    let started = tokio::time::Instant::now();
    let value = connect_with_timeout(&config, async {
        tokio::time::sleep(Duration::from_secs(45)).await;
        Ok(42)
    })
    .await
    .unwrap();
    assert_eq!(value, 42);
    assert_eq!(started.elapsed(), Duration::from_secs(45));
}

#[tokio::test(start_paused = true)]
async fn proxy_command_has_a_finite_three_minute_deadline() {
    let config = proxy_config("proxycommand");
    let started = tokio::time::Instant::now();
    let error = connect_with_timeout(&config, pending::<anyhow::Result<()>>())
        .await
        .unwrap_err();
    assert_eq!(started.elapsed(), Duration::from_secs(180));
    assert!(error.to_string().contains("external sign-in"));
    assert!(!error.to_string().contains("proxy-test"));
}

#[tokio::test(start_paused = true)]
async fn ordinary_transports_keep_their_thirty_second_deadline() {
    for config in [
        SshSessionConfig::default(),
        proxy_config("http"),
        proxy_config("socks5"),
    ] {
        let started = tokio::time::Instant::now();
        let error = connect_with_timeout(&config, pending::<anyhow::Result<()>>())
            .await
            .unwrap_err();
        assert_eq!(started.elapsed(), Duration::from_secs(30));
        assert_eq!(error.to_string(), "SSH connection timed out");
    }
}

#[tokio::test(start_paused = true)]
async fn cancelling_browser_login_does_not_wait_for_the_deadline() {
    let config = proxy_config("proxycommand");
    let cancel = config.attempt.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(1)).await;
        cancel.cancel();
    });
    let started = tokio::time::Instant::now();
    assert!(
        config
            .attempt
            .until_cancelled(connect_with_timeout(
                &config,
                pending::<anyhow::Result<()>>()
            ))
            .await
            .is_err()
    );
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn tunnel_budget_follows_the_effective_route_and_connection_reuse() {
    let mut config = proxy_config("proxycommand");
    assert_eq!(
        tunnel_startup_timeout(&config, false),
        Duration::from_secs(210)
    );
    assert_eq!(
        tunnel_startup_timeout(&config, true),
        Duration::from_secs(30)
    );
    config.proxy_jump = Some(Box::new(SshSessionConfig::default()));
    assert_eq!(
        tunnel_startup_timeout(&config, false),
        Duration::from_secs(30)
    );
    config.proxy_jump = Some(Box::new(SshSessionConfig {
        proxy_jump: Some(Box::new(proxy_config("proxycommand"))),
        ..Default::default()
    }));
    assert_eq!(
        tunnel_startup_timeout(&config, false),
        Duration::from_secs(210)
    );
    assert_eq!(
        tunnel_startup_timeout(&config, true),
        Duration::from_secs(30)
    );
}
