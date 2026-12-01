use crate::{
    client::{Client, Config, Dialer, Error, Event, Handle, Size},
    crypto::{Cipher, connection_proof, reset_proof},
    protocol::{
        self, Catchup, ConnectAuth, ConnectRequest, ConnectResponse, InitialResponse,
        SequenceHeader, TerminalBuffer, TerminalInfo,
    },
    wire,
};
use prost::Message;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::io::{AsyncWriteExt as _, DuplexStream};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;
const KEY: &[u8; 32] = b"0123456789abcdefghijklmnopqrstuv";
const ID: &str = "abcdefghijklmnop";
fn config() -> Config {
    Config {
        id: ID.into(),
        key: Zeroizing::new(*KEY),
        size: Size {
            cols: 80,
            rows: 24,
            width: 640,
            height: 480,
        },
        environment: HashMap::new(),
    }
}
fn fixture(
    count: usize,
) -> (
    Client,
    Handle,
    tokio::sync::mpsc::Receiver<Event>,
    Vec<DuplexStream>,
    CancellationToken,
) {
    let mut client_streams = VecDeque::new();
    let mut servers = Vec::new();
    for _ in 0..count {
        let (client, server) = tokio::io::duplex(256 * 1024);
        client_streams.push_back(client);
        servers.push(server);
    }
    let streams = Arc::new(Mutex::new(client_streams));
    let dial: Dialer = Arc::new(move || {
        let next = streams.lock().unwrap().pop_front();
        Box::pin(async move {
            next.map(|s| Box::new(s) as crate::client::BoxStream)
                .ok_or(Error::SessionEnded)
        })
    });
    let cancel = CancellationToken::new();
    let (client, handle, events) = Client::new(config(), dial, cancel.clone());
    (client, handle, events, servers, cancel)
}
async fn handshake(stream: &mut DuplexStream, status: i32, reset: bool) {
    let request: ConnectRequest = wire::read_proto(stream, 4096).await.unwrap();
    assert_eq!(request.version, 6);
    assert_eq!(request.id, ID);
    let challenge = vec![7; 32];
    wire::write_proto(
        stream,
        &ConnectResponse {
            challenge: Some(challenge.clone()),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let auth: ConnectAuth = wire::read_proto(stream, 4096).await.unwrap();
    assert_eq!(auth.proof, connection_proof(KEY, ID, &challenge));
    let salt = if reset { vec![11; 32] } else { vec![] };
    wire::write_proto(
        stream,
        &ConnectResponse {
            status,
            reset,
            proof: reset_proof(KEY, ID, &challenge, status, reset, &salt),
            salt,
            ..Default::default()
        },
    )
    .await
    .unwrap();
}
fn packet(cipher: &mut Cipher, kind: u8, data: &[u8]) -> Vec<u8> {
    let mut result = vec![1, kind];
    result.extend(cipher.seal(data).unwrap());
    result
}
async fn receive(stream: &mut DuplexStream, cipher: &mut Cipher) -> (u8, Vec<u8>) {
    let data = wire::read_frame(stream).await.unwrap();
    (data[1], cipher.open(&data[2..]).unwrap())
}
async fn initialize(stream: &mut DuplexStream, reader: &mut Cipher, writer: &mut Cipher) {
    handshake(stream, 1, false).await;
    assert_eq!(receive(stream, reader).await.0, protocol::INITIAL_PAYLOAD);
    wire::write_frame(
        stream,
        &packet(
            writer,
            protocol::INITIAL_RESPONSE,
            &InitialResponse::default().encode_to_vec(),
        ),
    )
    .await
    .unwrap();
}
async fn output(events: &mut tokio::sync::mpsc::Receiver<Event>) -> Vec<u8> {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Event::Output(data) = events.recv().await.expect("live session") {
                return data;
            }
        }
    })
    .await
    .unwrap()
}
fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn crypto_matches_independent_libsodium_and_blake2_vectors() {
    // Generated with libsodium crypto_secretbox_easy and Python hashlib.blake2b.
    assert_eq!(
        hex(&Cipher::new(KEY, 0).seal(b"ET protocol vector").unwrap()),
        "2a2b2e8ace75cb4133495aa837b7db5e1af8bb873d74e26ca63bd74088627f943d32"
    );
    assert_eq!(
        hex(&connection_proof(KEY, ID, &(0..32).collect::<Vec<_>>())),
        "a89ed03c0e9790004ff1599711abcd6d64e4714ed5c2a25f5187048dd304e3b8"
    );
    let mut sender = Cipher::new(KEY, 1);
    let mut receiver = Cipher::new(KEY, 1);
    let sealed = sender.seal(b"valid").unwrap();
    let mut corrupt = sealed.clone();
    corrupt[0] ^= 1;
    assert!(receiver.open(&corrupt).is_err());
    assert_eq!(receiver.open(&sealed).unwrap(), b"valid");
    assert_ne!(
        Cipher::new(KEY, 0).seal(b"x").unwrap(),
        Cipher::new(KEY, 1).seal(b"x").unwrap()
    );
}

#[tokio::test]
async fn initial_output_survives_coalescing_and_close_kills_the_session() {
    let (client, handle, mut events, mut servers, _) = fixture(1);
    let task = tokio::spawn(client.run());
    let mut server = servers.remove(0);
    let peer = tokio::spawn(async move {
        let mut reader = Cipher::new(KEY, 0);
        let mut writer = Cipher::new(KEY, 1);
        handshake(&mut server, 1, false).await;
        receive(&mut server, &mut reader).await;
        let first = packet(
            &mut writer,
            protocol::INITIAL_RESPONSE,
            &InitialResponse::default().encode_to_vec(),
        );
        let second = packet(
            &mut writer,
            protocol::TERMINAL_BUFFER,
            &TerminalBuffer {
                data: b"prompt".to_vec(),
            }
            .encode_to_vec(),
        );
        let mut combined = Vec::new();
        for p in [first, second] {
            combined.extend_from_slice(&(p.len() as u32).to_be_bytes());
            combined.extend(p);
        }
        server.write_all(&combined).await.unwrap();
        loop {
            let (kind, data) = receive(&mut server, &mut reader).await;
            if kind == protocol::TERMINAL_INFO
                && TerminalInfo::decode(data.as_slice()).unwrap().command == 1
            {
                break;
            }
        }
        wire::write_frame(
            &mut server,
            &packet(&mut writer, protocol::KEEP_ALIVE, b"ET_SESSION_KILLED_V1"),
        )
        .await
        .unwrap();
    });
    assert_eq!(output(&mut events).await, b"prompt");
    handle.close();
    assert!(matches!(
        events.recv().await,
        Some(Event::Closed {
            remote_confirmed: true
        })
    ));
    task.await.unwrap();
    peer.await.unwrap();
    assert!(handle.write(b"late").is_err());
}

#[tokio::test]
async fn reconnect_replays_missing_output_without_repeating_confirmed_input() {
    let (client, handle, mut events, mut servers, cancel) = fixture(2);
    let task = tokio::spawn(client.run());
    let mut first = servers.remove(0);
    let mut second = servers.remove(0);
    let (ready, wait) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let mut reader = Cipher::new(KEY, 0);
        let mut writer = Cipher::new(KEY, 1);
        initialize(&mut first, &mut reader, &mut writer).await;
        assert_eq!(
            receive(&mut first, &mut reader).await.0,
            protocol::TERMINAL_INFO
        );
        let (kind, data) = receive(&mut first, &mut reader).await;
        assert_eq!(kind, protocol::TERMINAL_BUFFER);
        assert_eq!(
            TerminalBuffer::decode(data.as_slice()).unwrap().data,
            b"one"
        );
        wire::write_frame(
            &mut first,
            &packet(
                &mut writer,
                protocol::TERMINAL_BUFFER,
                &TerminalBuffer {
                    data: b"A".to_vec(),
                }
                .encode_to_vec(),
            ),
        )
        .await
        .unwrap();
        let missing = packet(
            &mut writer,
            protocol::TERMINAL_BUFFER,
            &TerminalBuffer {
                data: b"B".to_vec(),
            }
            .encode_to_vec(),
        );
        drop(first);
        handshake(&mut second, 2, false).await;
        let header: SequenceHeader = wire::read_proto(&mut second, 4096).await.unwrap();
        assert_eq!(header.sequence, 2);
        wire::write_proto(
            &mut second,
            &SequenceHeader {
                sequence: 3,
                ..Default::default()
            },
        )
        .await
        .unwrap();
        wire::write_proto(
            &mut second,
            &Catchup {
                packets: vec![missing],
            },
        )
        .await
        .unwrap();
        let replay: Catchup = wire::read_proto(&mut second, wire::CATCHUP_LIMIT)
            .await
            .unwrap();
        assert!(replay.packets.is_empty());
        ready.send(()).unwrap();
        assert_eq!(
            receive(&mut second, &mut reader).await.0,
            protocol::TERMINAL_INFO
        );
        let (_, data) = receive(&mut second, &mut reader).await;
        assert_eq!(
            TerminalBuffer::decode(data.as_slice()).unwrap().data,
            b"two"
        );
        wire::write_frame(
            &mut second,
            &packet(
                &mut writer,
                protocol::TERMINAL_BUFFER,
                &TerminalBuffer {
                    data: b"C".to_vec(),
                }
                .encode_to_vec(),
            ),
        )
        .await
        .unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
    });
    handle.write(b"one").unwrap();
    assert_eq!(output(&mut events).await, b"A");
    wait.await.unwrap();
    handle.write(b"two").unwrap();
    assert_eq!(output(&mut events).await, b"B");
    assert_eq!(output(&mut events).await, b"C");
    cancel.cancel();
    task.await.unwrap();
    peer.await.unwrap();
}

#[tokio::test]
async fn reset_drops_pending_input_and_reports_loss_before_resuming_output() {
    let (mut client, handle, mut events, _, _) = fixture(0);
    client
        .seal(protocol::TERMINAL_BUFFER, b"unconfirmed")
        .unwrap();
    handle.write(b"queued").unwrap();
    let (left, mut right) = tokio::io::duplex(4096);
    let mut left: crate::client::BoxStream = Box::new(left);
    let response = ConnectResponse {
        reset: true,
        salt: vec![11; 32],
        ..Default::default()
    };
    let peer = tokio::spawn(async move {
        let header: SequenceHeader = wire::read_proto(&mut right, 4096).await.unwrap();
        wire::write_proto(&mut right, &header).await.unwrap();
        let replay: Catchup = wire::read_proto(&mut right, 4096).await.unwrap();
        assert!(replay.packets.is_empty());
        wire::write_proto(&mut right, &Catchup::default())
            .await
            .unwrap();
    });
    client.recover(&mut left, &response).await.unwrap();
    assert!(matches!(events.recv().await, Some(Event::HistoryReset)));
    assert!(client.history.is_empty());
    assert!(client.input.try_recv().is_err());
    let mut writer = Cipher::new(KEY, 1);
    writer.rekey(&response.salt).unwrap();
    let p = packet(
        &mut writer,
        protocol::TERMINAL_BUFFER,
        &TerminalBuffer {
            data: b"new epoch".to_vec(),
        }
        .encode_to_vec(),
    );
    client.accept(&p).await.unwrap();
    assert_eq!(output(&mut events).await, b"new epoch");
    peer.await.unwrap();
}

#[tokio::test]
async fn close_cancels_pending_dial_and_input_budget_is_enforced_before_connecting() {
    let dial: Dialer = Arc::new(|| Box::pin(std::future::pending()));
    let (client, handle, mut events) = Client::new(config(), dial, CancellationToken::new());
    assert!(matches!(
        handle.write(&vec![0; 1024 * 1024]),
        Err(Error::QueueFull)
    ));
    for _ in 0..63 {
        handle.write(&[0; 16384]).unwrap();
    }
    assert!(matches!(handle.write(&[0; 16384]), Err(Error::QueueFull)));
    let task = tokio::spawn(client.run());
    handle.close();
    tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(events.recv().await, Some(Event::Closed { .. })));
}

#[tokio::test]
async fn legacy_reset_and_oversized_handshakes_are_rejected() {
    for response in [
        ConnectResponse {
            status: 1,
            reset: true,
            salt: vec![0; 32],
            ..Default::default()
        },
        ConnectResponse {
            status: 4,
            ..Default::default()
        },
    ] {
        let (mut client, _, _, mut servers, _) = fixture(1);
        let mut server = servers.remove(0);
        let peer = tokio::spawn(async move {
            let _: ConnectRequest = wire::read_proto(&mut server, 4096).await.unwrap();
            wire::write_proto(&mut server, &response).await.unwrap();
        });
        assert!(client.setup().await.is_err());
        peer.await.unwrap();
    }
    let (mut reader, mut writer) = tokio::io::duplex(16);
    writer.write_all(&u64::MAX.to_le_bytes()).await.unwrap();
    assert!(matches!(
        wire::read_proto::<ConnectResponse, _>(&mut reader, 4096).await,
        Err(Error::Malformed)
    ));
}

#[test]
fn recovery_borrows_bounded_packets_and_rejects_amplifying_entries() {
    let encoded = Catchup {
        packets: vec![vec![1; 18], vec![2; 24]],
    }
    .encode_to_vec();
    let mut remaining = encoded.as_slice();
    assert_eq!(
        wire::next_catchup_packet(&mut remaining).unwrap().unwrap(),
        &[1; 18]
    );
    assert_eq!(
        wire::next_catchup_packet(&mut remaining).unwrap().unwrap(),
        &[2; 24]
    );
    assert!(wire::next_catchup_packet(&mut remaining).unwrap().is_none());
    for encoded in [vec![10, 0], vec![10, 1, 0], vec![10, 255, 255], vec![8, 1]] {
        assert!(matches!(
            wire::next_catchup_packet(&mut encoded.as_slice()),
            Err(Error::Malformed)
        ));
    }
}

#[tokio::test]
async fn forged_reset_decision_is_rejected_before_rekeying() {
    let (mut client, _, _, mut servers, _) = fixture(1);
    let mut server = servers.remove(0);
    let peer = tokio::spawn(async move {
        let _: ConnectRequest = wire::read_proto(&mut server, 4096).await.unwrap();
        wire::write_proto(
            &mut server,
            &ConnectResponse {
                challenge: Some(vec![7; 32]),
                ..Default::default()
            },
        )
        .await
        .unwrap();
        let _: ConnectAuth = wire::read_proto(&mut server, 4096).await.unwrap();
        wire::write_proto(
            &mut server,
            &ConnectResponse {
                status: 2,
                reset: true,
                salt: vec![11; 32],
                proof: vec![0; 32],
                ..Default::default()
            },
        )
        .await
        .unwrap();
    });
    assert!(matches!(client.setup().await, Err(Error::Authentication)));
    assert_eq!(client.received, 0);
    peer.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn idle_heartbeats_keep_session_alive_past_handshake_timeout() {
    let (client, _handle, mut events, mut servers, cancel) = fixture(1);
    let task = tokio::spawn(client.run());
    let mut server = servers.remove(0);
    let (stop, mut stopped) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let mut reader = Cipher::new(KEY, 0);
        let mut writer = Cipher::new(KEY, 1);
        initialize(&mut server, &mut reader, &mut writer).await;
        let mut heartbeats = 0;
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                (kind, _) = receive(&mut server, &mut reader) => {
                    if kind == protocol::KEEP_ALIVE {
                        heartbeats += 1;
                        wire::write_frame(&mut server, &packet(&mut writer, protocol::KEEP_ALIVE, &[])).await.unwrap();
                    }
                }
            }
        }
        assert!(heartbeats >= 6);
    });
    assert!(matches!(events.recv().await, Some(Event::Online)));
    tokio::time::sleep(Duration::from_secs(37)).await;
    assert!(events.try_recv().is_err());
    assert!(!task.is_finished());
    stop.send(()).unwrap();
    peer.await.unwrap();
    cancel.cancel();
    task.await.unwrap();
}

#[tokio::test]
async fn close_with_full_output_queue_finishes_and_preserves_terminal_event() {
    let (client, handle, mut events, mut servers, _) = fixture(1);
    let task = tokio::spawn(client.run());
    let mut server = servers.remove(0);
    let (sent, received) = tokio::sync::oneshot::channel();
    let peer = tokio::spawn(async move {
        let mut reader = Cipher::new(KEY, 0);
        let mut writer = Cipher::new(KEY, 1);
        initialize(&mut server, &mut reader, &mut writer).await;
        wire::write_frame(
            &mut server,
            &packet(
                &mut writer,
                protocol::TERMINAL_BUFFER,
                &TerminalBuffer {
                    data: vec![b'x'; 2 * 1024 * 1024],
                }
                .encode_to_vec(),
            ),
        )
        .await
        .unwrap();
        sent.send(()).unwrap();
        std::future::pending::<()>().await;
    });
    received.await.unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while events.len() < 63 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    handle.close();
    tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    let mut final_event = None;
    while let Some(event) = events.recv().await {
        final_event = Some(event);
    }
    assert!(matches!(
        final_event,
        Some(Event::Closed {
            remote_confirmed: false
        })
    ));
    peer.abort();
}
