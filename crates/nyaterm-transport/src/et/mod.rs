//! ET worker ownership; auxiliary SSH and the ET stream have independent lifetimes.
mod bootstrap;
use crate::{
    SessionEvent, SessionInfo, SshMultiplexHandle, SshSessionConfig, TerminalTransport,
    session_event_queue::SessionEventQueue, session_notice::SessionNotice,
};
use nyaterm_core::et::EtSettings;
use nyaterm_et::client::{BoxStream, Client, Config, Dialer, Event, Handle, Size};
use std::{
    sync::{Arc, mpsc},
    thread::JoinHandle,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Clone, Default)]
pub struct EtSessionConfig {
    pub ssh: SshSessionConfig,
    pub settings: EtSettings,
}

pub(crate) struct EtTransport {
    pub(crate) info: SessionInfo,
    handle: Handle,
    cancel: CancellationToken,
    worker: Option<JoinHandle<()>>,
    events: SessionEventQueue,
    backspace: bool,
}
impl EtTransport {
    pub(crate) fn open(
        info: SessionInfo,
        config: EtSessionConfig,
        connection: SshMultiplexHandle,
        events: SessionEventQueue,
    ) -> Result<Self, String> {
        config.settings.validate().map_err(str::to_owned)?;
        config.ssh.attempt.check()?;
        let credentials = bootstrap::start(&config, &connection)?;
        let cancel = CancellationToken::new();
        let dial_config = config.clone();
        let dial: Dialer = Arc::new(move || {
            let config = dial_config.clone();
            Box::pin(async move {
                dial(&config).await.map_err(|_| {
                    nyaterm_et::client::Error::Io(std::io::Error::other(
                        "ET endpoint connection failed",
                    ))
                })
            })
        });
        let (client, handle, mut output) = Client::new(
            Config {
                id: credentials.id,
                key: credentials.key,
                size: Size {
                    cols: info.cols,
                    rows: info.rows,
                    width: config.ssh.pixel_width,
                    height: config.ssh.pixel_height,
                },
                environment: [("COLORTERM".into(), "truecolor".into())].into(),
            },
            dial,
            cancel.clone(),
        );
        let (ready_tx, ready_rx) = mpsc::channel();
        let worker_events = events.clone();
        let id = info.id.clone();
        let worker_cancel = cancel.clone();
        let post_login = config
            .ssh
            .post_login
            .clone()
            .filter(|command| command.enabled && !command.command.trim().is_empty());
        let login_handle = handle.clone();
        let worker = nyaterm_core::runtime::worker::spawn(format!("et-{}", info.id), move || {
            let runtime = match tokio::runtime::Builder::new_current_thread().enable_all().build() {
                Ok(runtime) => runtime,
                Err(_) => { let _ = ready_tx.send(Err("Unable to create ET runtime".to_string())); return; }
            };
            runtime.block_on(async move {
                let delivery = async {
                    let mut ready_tx = Some(ready_tx);
                    let mut post_login = post_login;
                    let mut login_deadline = None;
                    loop {
                        let event = tokio::select! {
                            _ = worker_cancel.cancelled() => break,
                            event = output.recv() => event,
                            _ = async { if let Some(deadline) = login_deadline { tokio::time::sleep_until(deadline).await } else { std::future::pending::<()>().await } } => {
                                if let Some(command) = post_login.take() {
                                    let mut text = command.command.replace("\r\n", "\r").replace('\n', "\r"); if !text.ends_with('\r') { text.push('\r'); }
                                    if login_handle.write(text.as_bytes()).is_err() {
                                        worker_events.push_async(SessionEvent::Notice { session_id: id.clone(), notice: SessionNotice::EtInputRejected }).await;
                                    }
                                }
                                login_deadline = None;
                                continue;
                            }
                        };
                        let Some(event) = event else { break; };
                        let mapped = match event {
                            Event::Online => {
                                if let Some(tx) = ready_tx.take() { let _ = tx.send(Ok(())); if let Some(command) = &post_login { login_deadline = Some(tokio::time::Instant::now() + Duration::from_millis(command.delay_ms)); } }
                                SessionEvent::Notice { session_id: id.clone(), notice: SessionNotice::EtNetwork { online: true } }
                            }
                            Event::Output(data) => SessionEvent::Output { session_id: id.clone(), data },
                            Event::Reconnecting => SessionEvent::Notice { session_id: id.clone(), notice: SessionNotice::EtNetwork { online: false } },
                            Event::HistoryReset => { post_login = None; login_deadline = None; SessionEvent::Notice { session_id: id.clone(), notice: SessionNotice::EtHistoryReset } },
                            Event::Failed(error) => {
                                if let Some(tx) = ready_tx.take() { let _ = tx.send(Err(error.to_string())); }
                                SessionEvent::Exited { session_id: id.clone(), reason: error.to_string() }
                            }
                            Event::Exited { code } => SessionEvent::Exited { session_id: id.clone(), reason: code.map_or_else(|| "ET session ended".into(), |code| format!("ET session exited ({code})")) },
                            Event::Closed { remote_confirmed } => SessionEvent::Exited { session_id: id.clone(), reason: if remote_confirmed { "ET session closed" } else { "ET session closed; remote termination could not be confirmed" }.into() },
                        };
                        tokio::select! { _ = worker_cancel.cancelled() => break, _ = worker_events.push_async(mapped) => {} }
                    }
                };
                tokio::join!(client.run(), delivery);
            });
        }).map_err(|_| "Unable to start ET worker")?;
        let ready = config
            .ssh
            .attempt
            .receive(&ready_rx, Duration::from_secs(40))
            .and_then(|result| result);
        if let Err(error) = ready {
            cancel.cancel();
            let _ = worker.join();
            return Err(error);
        }
        Ok(Self {
            info,
            handle,
            cancel,
            worker: Some(worker),
            events,
            backspace: matches!(
                config.ssh.backspace_mode.as_str(),
                "ctrl_h" | "ctrl-h" | "bs"
            ),
        })
    }
    pub(crate) fn stop(&self) {
        self.handle.close();
        self.events.cancel_session(&self.info.id);
    }
}
impl TerminalTransport for EtTransport {
    fn write(&mut self, data: &[u8]) -> anyhow::Result<()> {
        let mut data = data.to_vec();
        if self.backspace {
            for b in &mut data {
                if *b == 127 {
                    *b = 8;
                }
            }
        }
        self.handle.write(&data)?;
        Ok(())
    }
    fn write_raw(&mut self, _data: &[u8]) -> anyhow::Result<()> {
        anyhow::bail!("Terminal file transfer is unavailable over ET")
    }
    fn resize(&mut self, cols: u16, rows: u16, width: u16, height: u16) -> anyhow::Result<()> {
        self.info.cols = cols.max(1);
        self.info.rows = rows.max(1);
        self.handle.resize(Size {
            cols,
            rows,
            width,
            height,
        });
        Ok(())
    }
    fn close(&mut self) -> anyhow::Result<()> {
        self.stop();
        // Also bound stalled output delivery or an in-progress recovery.
        if let Some(worker) = self.worker.take() {
            let deadline = std::time::Instant::now() + Duration::from_millis(2200);
            while !worker.is_finished() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
            self.cancel.cancel();
            let _ = worker.join();
        }
        Ok(())
    }
}
impl Drop for EtTransport {
    fn drop(&mut self) {
        let _ = self.close();
    }
}
async fn dial(config: &EtSessionConfig) -> anyhow::Result<BoxStream> {
    let host = if config.settings.tcp_host.is_empty() {
        &config.ssh.host
    } else {
        &config.settings.tcp_host
    };
    let port = config.settings.tcp_port;
    let Some(proxy) = &config.ssh.proxy else {
        return interactive_tcp(tokio::net::TcpStream::connect((host.as_str(), port)).await?);
    };
    let address = format!("{}:{}", proxy.host, proxy.port);
    match proxy.protocol.as_str() {
        "socks5" => {
            let stream = match (proxy.username.as_deref(), proxy.password.as_deref()) {
                (Some(user), Some(password)) if !user.is_empty() => {
                    tokio_socks::tcp::Socks5Stream::connect_with_password(
                        address.as_str(),
                        (host.as_str(), port),
                        user,
                        password,
                    )
                    .await?
                }
                _ => {
                    tokio_socks::tcp::Socks5Stream::connect(address.as_str(), (host.as_str(), port))
                        .await?
                }
            };
            interactive_tcp(stream.into_inner())
        }
        "http" => {
            let mut stream = tokio::net::TcpStream::connect(address).await?;
            crate::http_proxy::connect(
                &mut stream,
                host,
                port,
                proxy
                    .username
                    .as_deref()
                    .filter(|s| !s.is_empty())
                    .zip(proxy.password.as_deref().filter(|s| !s.is_empty())),
            )
            .await?;
            interactive_tcp(stream)
        }
        "proxycommand" => Ok(Box::new(
            crate::proxy_command::open_proxy_command_stream(
                proxy.command.as_deref(),
                host,
                port,
                &config.ssh.username,
            )
            .await?,
        )),
        _ => anyhow::bail!("Unsupported ET proxy protocol"),
    }
}

fn interactive_tcp(stream: tokio::net::TcpStream) -> anyhow::Result<BoxStream> {
    stream.set_nodelay(true)?;
    Ok(Box::new(stream))
}
