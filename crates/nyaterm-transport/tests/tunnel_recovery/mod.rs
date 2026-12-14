//! Exercise real encrypted connections through a controllable loopback route.
use std::time::Duration;

use nyaterm_transport::{
    SshSessionConfig, SshTunnelConfig, SshTunnelManager, SshTunnelMode, SshTunnelStatus,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt, copy_bidirectional};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::peer;

const LOCAL: &str = "127.0.0.1";
const LIMIT: Duration = Duration::from_secs(5);

async fn route() -> (SshSessionConfig, CancellationToken, CancellationToken) {
    let listener = TcpListener::bind((LOCAL, 0)).await.unwrap();
    let (mut config, _, _) = peer().await;
    let first = config.port;
    config.port = listener.local_addr().unwrap().port();
    config.keep_alive_interval_secs = 0;
    let freeze = CancellationToken::new();
    let frozen = CancellationToken::new();
    let request = freeze.clone();
    let acknowledge = frozen.clone();
    tokio::spawn(async move {
        let (mut client, _) = listener.accept().await.unwrap();
        let mut server = TcpStream::connect((LOCAL, first)).await.unwrap();
        tokio::spawn(async move {
            tokio::select! {
                _ = copy_bidirectional(&mut client, &mut server) => (),
                _ = request.cancelled() => {
                    // Keep both old sockets open without delivering any more packets.
                    acknowledge.cancel();
                    std::future::pending::<()>().await;
                }
            }
        });
        let (mut next, _) = listener.accept().await.unwrap();
        let (new_peer, _, _) = peer().await;
        let mut replacement = TcpStream::connect((LOCAL, new_peer.port)).await.unwrap();
        let _ = copy_bidirectional(&mut next, &mut replacement).await;
    });
    (config, freeze, frozen)
}

fn local(ssh_config: SshSessionConfig, target: u16) -> SshTunnelConfig {
    SshTunnelConfig {
        id: "test".into(),
        mode: SshTunnelMode::Local,
        bind_host: LOCAL.into(),
        listen_port: 0,
        target_host: Some(LOCAL.into()),
        target_port: Some(target),
        ssh_config,
    }
}

async fn echo(port: u16) {
    timeout(LIMIT, async {
        let mut client = TcpStream::connect((LOCAL, port)).await.unwrap();
        client.write_all(b"x").await.unwrap();
        assert_eq!(client.read_u8().await.unwrap(), b'x');
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 3)]
async fn blackholed_jump_recovers_on_the_same_listener() {
    let (jump, freeze, frozen) = route().await;
    let (mut config, _, _) = route().await;
    config.proxy_jump = Some(Box::new(jump));
    let target = TcpListener::bind((LOCAL, 0)).await.unwrap();
    let target_port = target.local_addr().unwrap().port();
    tokio::spawn(async move {
        for _ in 0..2 {
            let (mut socket, _) = target.accept().await.unwrap();
            let byte = socket.read_u8().await.unwrap();
            socket.write_u8(byte).await.unwrap();
        }
    });
    let manager = SshTunnelManager::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let info = manager
        .open_observed(local(config, target_port), move |state| {
            tx.send(state).unwrap();
        })
        .unwrap();
    let port = info.listen_port;
    echo(port).await;
    freeze.cancel();
    timeout(LIMIT, frozen.cancelled()).await.unwrap();
    let mut stalled = TcpStream::connect((LOCAL, port)).await.unwrap();
    stalled.write_all(b"x").await.unwrap();
    assert_eq!(
        timeout(Duration::from_secs(20), rx.recv()).await.unwrap(),
        Some(SshTunnelStatus::Retrying)
    );
    assert!(manager.is_active(&info.id).unwrap());
    assert!(!manager.is_open(&info.id).unwrap());
    assert!(TcpListener::bind((LOCAL, port)).await.is_err());
    assert!(stalled.read_u8().await.is_err());
    assert_eq!(
        timeout(LIMIT, rx.recv()).await.unwrap(),
        Some(SshTunnelStatus::Open)
    );
    assert!(manager.is_open(&info.id).unwrap());
    echo(port).await;
    manager.close(&info.id).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn stopping_while_retrying_releases_the_socks_listener() {
    let (config, _, _) = peer().await;
    let proxy = TcpListener::bind((LOCAL, 0)).await.unwrap();
    let mut tunnel = local(config, 1);
    tunnel.mode = SshTunnelMode::Dynamic;
    tunnel.target_host = None;
    tunnel.target_port = None;
    let original = tunnel.ssh_config.port;
    tunnel.ssh_config.port = proxy.local_addr().unwrap().port();
    let relay = tokio::spawn(async move {
        let (mut client, _) = proxy.accept().await.unwrap();
        let mut server = TcpStream::connect((LOCAL, original)).await.unwrap();
        let _ = copy_bidirectional(&mut client, &mut server).await;
    });
    let manager = SshTunnelManager::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let info = manager
        .open_observed(tunnel, move |state| {
            tx.send(state).unwrap();
        })
        .unwrap();
    relay.abort();
    assert_eq!(
        timeout(LIMIT, rx.recv()).await.unwrap(),
        Some(SshTunnelStatus::Retrying)
    );
    manager.close(&info.id).unwrap();
    assert!(manager.status(&info.id).unwrap().is_none());
    let _listener = TcpListener::bind((LOCAL, info.listen_port)).await.unwrap();
    assert_eq!(rx.recv().await, None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn destination_refusal_does_not_reconnect_ssh() {
    let (config, _, _) = peer().await;
    let target = TcpListener::bind((LOCAL, 0)).await.unwrap();
    let port = target.local_addr().unwrap().port();
    drop(target);
    let manager = SshTunnelManager::new();
    let info = manager.open(local(config, port)).unwrap();
    let mut rejected = TcpStream::connect((LOCAL, info.listen_port)).await.unwrap();
    assert!(timeout(LIMIT, rejected.read_u8()).await.unwrap().is_err());
    let target = TcpListener::bind((LOCAL, port)).await.unwrap();
    tokio::spawn(async move {
        let (mut socket, _) = target.accept().await.unwrap();
        let byte = socket.read_u8().await.unwrap();
        socket.write_u8(byte).await.unwrap();
    });
    echo(info.listen_port).await;
    assert!(manager.is_open(&info.id).unwrap());
    manager.close(&info.id).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rejected_reconnect_key_stops_retries_and_allows_manual_restart() {
    use nyaterm_transport::{SshHostKey, SshHostKeyDecision, SshHostKeyVerifier};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    struct TrustOnce(AtomicBool);
    impl SshHostKeyVerifier for TrustOnce {
        fn verify(&self, _: &SshHostKey) -> Result<SshHostKeyDecision, String> {
            if self.0.swap(false, Ordering::SeqCst) {
                Ok(SshHostKeyDecision::Accept)
            } else {
                Ok(SshHostKeyDecision::Reject("test".into()))
            }
        }
    }
    let (mut config, _, _) = peer().await;
    config.host_key_verifier = Some(Arc::new(TrustOnce(AtomicBool::new(true))));
    let listener = TcpListener::bind((LOCAL, 0)).await.unwrap();
    let original = config.port;
    config.port = listener.local_addr().unwrap().port();
    let drop_first = CancellationToken::new();
    let stop = drop_first.clone();
    tokio::spawn(async move {
        {
            let (mut client, _) = listener.accept().await.unwrap();
            let mut server = TcpStream::connect((LOCAL, original)).await.unwrap();
            tokio::select! {
                _ = copy_bidirectional(&mut client, &mut server) => (),
                _ = stop.cancelled() => (),
            }
        }
        let (mut next, _) = listener.accept().await.unwrap();
        let (new_peer, _, _) = peer().await;
        let mut replacement = TcpStream::connect((LOCAL, new_peer.port)).await.unwrap();
        let _ = copy_bidirectional(&mut next, &mut replacement).await;
    });
    let manager = SshTunnelManager::new();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let info = manager
        .open_observed(local(config, 1), move |state| {
            tx.send(state).unwrap();
        })
        .unwrap();
    drop_first.cancel();
    for expected in [SshTunnelStatus::Retrying, SshTunnelStatus::Error] {
        assert_eq!(timeout(LIMIT, rx.recv()).await.unwrap(), Some(expected));
    }
    assert!(!manager.is_active(&info.id).unwrap());
    assert!(manager.list().unwrap().is_empty());
    let (fresh, _, _) = peer().await;
    let mut restart = local(fresh, 1);
    restart.listen_port = info.listen_port;
    assert_eq!(manager.open(restart).unwrap(), info);
    assert!(manager.is_open(&info.id).unwrap());
    manager.close(&info.id).unwrap();
}
