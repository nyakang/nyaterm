use nyaterm_transport::SshProxyConfig;
use nyaterm_transport::browser_relay::{BrowserRelay, BrowserRelayConfig};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[tokio::test]
async fn plain_http_request_and_body_reach_upstream_and_browser_receives_response() {
    tokio::time::timeout(Duration::from_secs(15), async {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let upstream = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let connect = read_header(&mut stream).await;
            assert!(connect.starts_with(b"CONNECT device.internal:80 HTTP/1.1\r\n"));
            stream.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n").await.unwrap();
            let request = read_header(&mut stream).await;
            assert!(request.starts_with(b"POST /index HTTP/1.1\r\n"));
            let mut body = [0; 4];
            stream.read_exact(&mut body).await.unwrap();
            assert_eq!(&body, b"DATA");
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK").await.unwrap();
        });
        let relay = BrowserRelay::start(BrowserRelayConfig {
            proxy: Some(SshProxyConfig { protocol: "http".into(), host: "127.0.0.1".into(), port,
                command: None, username: None, password: None }), jump: None,
        }).unwrap();
        let mut browser = TcpStream::connect(relay.address()).await.unwrap();
        browser.write_all(b"POST http://device.internal/index HTTP/1.1\r\nHost: device.internal\r\nContent-Length: 4\r\n\r\nDATA").await.unwrap();
        let response = read_header(&mut browser).await;
        assert!(response.starts_with(b"HTTP/1.1 200 OK\r\n"));
        let mut body = [0; 2];
        browser.read_exact(&mut body).await.unwrap();
        assert_eq!(&body, b"OK");
        relay.close();
        upstream.await.unwrap();
    }).await.expect("HTTP relay round trip timed out");
}

async fn read_header(stream: &mut TcpStream) -> Vec<u8> {
    let mut header = Vec::new();
    while !header.ends_with(b"\r\n\r\n") {
        assert!(header.len() < 8192, "unexpected HTTP header size");
        header.push(stream.read_u8().await.unwrap());
    }
    header
}
