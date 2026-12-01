//! A caller-driven ET session. No runtime, thread, or persistent credential ownership.
use crate::{
    crypto::{Cipher, connection_proof, reset_proof, verify},
    protocol::{
        self, Catchup, ConnectAuth, ConnectRequest, ConnectResponse, InitialPayload,
        InitialResponse, SequenceHeader, TerminalBuffer, TerminalInfo,
    },
    wire,
};
use prost::Message;
use std::{collections::VecDeque, future::Future, pin::Pin, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _},
    sync::{OwnedSemaphorePermit, Semaphore, mpsc, watch},
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const INPUT_LIMIT: usize = 1024 * 1024;
const HISTORY_LIMIT: usize = 64 * 1024 * 1024;
const CHUNK: usize = 16 * 1024;
const HEARTBEAT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("ET I/O failed")]
    Io(#[from] std::io::Error),
    #[error("ET operation timed out")]
    Timeout,
    #[error("ET authentication failed")]
    Authentication,
    #[error("ET received an invalid protocol message")]
    Malformed,
    #[error("ET server protocol is incompatible")]
    Version,
    #[error("ET session no longer exists")]
    SessionEnded,
    #[error("ET server is recovering")]
    RetryLater,
    #[error("ET replay history is unavailable")]
    History,
    #[error("ET remote terminal could not start")]
    Startup,
    #[error("ET input queue is full")]
    QueueFull,
    #[error("ET session is closed")]
    Closed,
}
impl Error {
    fn retryable(&self) -> bool {
        matches!(self, Self::Io(_) | Self::Timeout | Self::RetryLater)
    }
}

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}
pub type BoxStream = Box<dyn Stream>;
pub type DialFuture = Pin<Box<dyn Future<Output = Result<BoxStream, Error>> + Send>>;
pub type Dialer = Arc<dyn Fn() -> DialFuture + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
    pub width: u16,
    pub height: u16,
}
impl Size {
    fn message(self) -> TerminalInfo {
        TerminalInfo {
            cols: i32::from(self.cols.max(1)),
            rows: i32::from(self.rows.max(1)),
            width: i32::from(self.width),
            height: i32::from(self.height),
            ..Default::default()
        }
    }
}

pub struct Config {
    pub id: String,
    pub key: Zeroizing<[u8; 32]>,
    pub size: Size,
    pub environment: std::collections::HashMap<String, String>,
}
impl std::fmt::Debug for Config {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EtConfig")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

pub enum Event {
    Output(Vec<u8>),
    Online,
    Reconnecting,
    HistoryReset,
    Exited { code: Option<i32> },
    Closed { remote_confirmed: bool },
    Failed(Error),
}
impl std::fmt::Debug for Event {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Output(_) => "Output(..)",
            Self::Online => "Online",
            Self::Reconnecting => "Reconnecting",
            Self::HistoryReset => "HistoryReset",
            Self::Exited { .. } => "Exited",
            Self::Closed { .. } => "Closed",
            Self::Failed(_) => "Failed",
        })
    }
}
struct Input {
    data: Vec<u8>,
    _permit: OwnedSemaphorePermit,
}
#[derive(Clone)]
pub struct Handle {
    input: mpsc::Sender<Input>,
    budget: Arc<Semaphore>,
    size: watch::Sender<Size>,
    close: CancellationToken,
}
impl Handle {
    pub fn write(&self, data: &[u8]) -> Result<(), Error> {
        if self.close.is_cancelled() {
            return Err(Error::Closed);
        }
        if data.is_empty() {
            return Ok(());
        }
        let cost = data
            .len()
            .checked_add(data.len().div_ceil(CHUNK) * 32)
            .filter(|n| *n <= INPUT_LIMIT)
            .ok_or(Error::QueueFull)?;
        let permit = self
            .budget
            .clone()
            .try_acquire_many_owned(cost as u32)
            .map_err(|_| Error::QueueFull)?;
        self.input
            .try_send(Input {
                data: data.to_vec(),
                _permit: permit,
            })
            .map_err(|error| match error {
                mpsc::error::TrySendError::Full(_) => Error::QueueFull,
                mpsc::error::TrySendError::Closed(_) => Error::Closed,
            })
    }
    pub fn resize(&self, size: Size) {
        self.size.send_replace(size);
    }
    pub fn close(&self) {
        self.close.cancel();
    }
}

pub struct Client {
    cfg: Config,
    dial: Dialer,
    cancel: CancellationToken,
    close: CancellationToken,
    input: mpsc::Receiver<Input>,
    size: watch::Receiver<Size>,
    events: mpsc::Sender<Event>,
    final_event: Option<mpsc::OwnedPermit<Event>>,
    reader: Cipher,
    writer: Cipher,
    received: i32,
    sent: i32,
    history: VecDeque<Arc<Vec<u8>>>,
    history_bytes: usize,
}
impl Client {
    pub fn new(
        cfg: Config,
        dial: Dialer,
        cancel: CancellationToken,
    ) -> (Self, Handle, mpsc::Receiver<Event>) {
        let (input_tx, input) = mpsc::channel(256);
        let (size_tx, size) = watch::channel(cfg.size);
        let (events, output) = mpsc::channel(64);
        // Keep one slot for termination so a stalled consumer cannot prevent close.
        let final_event = Some(events.clone().try_reserve_owned().expect("new event queue"));
        let close = CancellationToken::new();
        let handle = Handle {
            input: input_tx,
            budget: Arc::new(Semaphore::new(INPUT_LIMIT)),
            size: size_tx,
            close: close.clone(),
        };
        let client = Self {
            reader: Cipher::new(&cfg.key, 1),
            writer: Cipher::new(&cfg.key, 0),
            cfg,
            dial,
            cancel,
            close,
            input,
            size,
            events,
            final_event,
            received: 0,
            sent: 0,
            history: VecDeque::new(),
            history_bytes: 0,
        };
        (client, handle, output)
    }
    pub async fn run(mut self) {
        let cancel = self.cancel.clone();
        let close = self.close.clone();
        let final_event = self.final_event.take().expect("single client run");
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(Error::Closed),
            result = self.session() => result,
        };
        close.cancel();
        // Terminal output is already queued before this final event.
        let event = match result {
            Ok(event) => event,
            Err(Error::Closed) => Event::Closed {
                remote_confirmed: false,
            },
            Err(error) => Event::Failed(error),
        };
        final_event.send(event);
    }
    async fn setup(&mut self) -> Result<(BoxStream, ConnectResponse), Error> {
        let mut stream = tokio::time::timeout(Duration::from_secs(10), (self.dial)())
            .await
            .map_err(|_| Error::Timeout)??;
        wire::write_proto(
            &mut stream,
            &ConnectRequest {
                id: self.cfg.id.clone(),
                version: 6,
                supports_challenge: true,
                software: "nyaterm".into(),
            },
        )
        .await?;
        let mut response: ConnectResponse =
            wire::read_proto(&mut stream, wire::HANDSHAKE_LIMIT).await?;
        if let Some(challenge) = response.challenge.take() {
            if challenge.len() != 32 {
                return Err(Error::Authentication);
            }
            wire::write_proto(
                &mut stream,
                &ConnectAuth {
                    proof: connection_proof(&self.cfg.key, &self.cfg.id, &challenge),
                },
            )
            .await?;
            response = wire::read_proto(&mut stream, wire::HANDSHAKE_LIMIT).await?;
            if matches!(response.status, 1 | 2) {
                if response.reset != !response.salt.is_empty()
                    || response.reset && response.salt.len() != 32
                {
                    return Err(Error::Authentication);
                }
                verify(
                    &response.proof,
                    &reset_proof(
                        &self.cfg.key,
                        &self.cfg.id,
                        &challenge,
                        response.status,
                        response.reset,
                        &response.salt,
                    ),
                )?;
            }
        } else if response.reset || !response.salt.is_empty() {
            return Err(Error::Authentication);
        }
        match response.status {
            1 | 2 => Ok((stream, response)),
            3 => Err(Error::SessionEnded),
            4 => Err(Error::Version),
            5 => Err(Error::RetryLater),
            _ => Err(Error::Malformed),
        }
    }
    fn seal(&mut self, kind: u8, payload: &[u8]) -> Result<Arc<Vec<u8>>, Error> {
        let sealed = self.writer.seal(payload)?;
        let mut packet = vec![1, kind];
        packet.extend(sealed);
        self.sent = self.sent.checked_add(1).ok_or(Error::History)?;
        let packet = Arc::new(packet);
        self.history_bytes += packet.len();
        self.history.push_back(packet.clone());
        while self.history_bytes > HISTORY_LIMIT {
            self.history_bytes -= self.history.pop_front().ok_or(Error::History)?.len();
        }
        Ok(packet)
    }
    fn open(&mut self, packet: &[u8]) -> Result<(u8, Vec<u8>), Error> {
        if packet.len() < 18 || packet[0] != 1 {
            return Err(Error::Malformed);
        }
        let data = self.reader.open(&packet[2..])?;
        self.received = self.received.checked_add(1).ok_or(Error::History)?;
        Ok((packet[1], data))
    }
    async fn accept(&mut self, packet: &[u8]) -> Result<Option<Event>, Error> {
        let (kind, data) = self.open(packet)?;
        match kind {
            protocol::TERMINAL_BUFFER => {
                let buffer =
                    TerminalBuffer::decode(data.as_slice()).map_err(|_| Error::Malformed)?;
                for chunk in buffer.data.chunks(CHUNK) {
                    self.events
                        .send(Event::Output(chunk.to_vec()))
                        .await
                        .map_err(|_| Error::Closed)?;
                }
            }
            protocol::EXIT_STATUS => {
                let status =
                    protocol::ExitStatus::decode(data.as_slice()).map_err(|_| Error::Malformed)?;
                return Ok(Some(Event::Exited {
                    code: Some(status.code),
                }));
            }
            protocol::KEEP_ALIVE if data == b"ET_SESSION_KILLED_V1" => {
                return Ok(Some(Event::Closed {
                    remote_confirmed: true,
                }));
            }
            protocol::KEEP_ALIVE => {}
            _ => return Err(Error::Malformed),
        }
        Ok(None)
    }
    async fn initialize(&mut self, stream: &mut BoxStream) -> Result<(), Error> {
        let packet = self.seal(
            protocol::INITIAL_PAYLOAD,
            &InitialPayload {
                environment: self.cfg.environment.clone(),
                supports_exit_status: true,
            }
            .encode_to_vec(),
        )?;
        wire::write_frame(stream, &packet).await?;
        let packet = tokio::time::timeout(wire::IDLE, wire::read_frame(stream))
            .await
            .map_err(|_| Error::Timeout)??;
        let (kind, data) = self.open(&packet)?;
        if kind != protocol::INITIAL_RESPONSE {
            return Err(Error::Malformed);
        }
        let response = InitialResponse::decode(data.as_slice()).map_err(|_| Error::Malformed)?;
        if !response.error.is_empty() {
            return Err(Error::Startup);
        }
        Ok(())
    }
    async fn recover(
        &mut self,
        stream: &mut BoxStream,
        response: &ConnectResponse,
    ) -> Result<Option<Event>, Error> {
        let mine = SequenceHeader {
            sequence: if response.reset { 0 } else { self.received },
            reset: response.reset,
            salt: response.salt.clone(),
        };
        wire::write_proto(stream, &mine).await?;
        let remote: SequenceHeader = wire::read_proto(stream, wire::HANDSHAKE_LIMIT).await?;
        if remote.reset != response.reset || remote.salt != response.salt {
            return Err(Error::Authentication);
        }
        if response.reset {
            wire::write_proto(stream, &Catchup::default()).await?;
            let catchup = wire::read_proto_bytes(stream, wire::CATCHUP_LIMIT).await?;
            if wire::next_catchup_packet(&mut catchup.as_slice())?.is_some() {
                return Err(Error::Malformed);
            }
            self.reader.rekey(&response.salt)?;
            self.writer.rekey(&response.salt)?;
            self.received = 0;
            self.sent = 0;
            self.history.clear();
            self.history_bytes = 0;
            // Drain only inputs present at reset, then surface the loss before accepting more.
            for _ in 0..self.input.len() {
                let _ = self.input.try_recv();
            }
            self.events
                .send(Event::HistoryReset)
                .await
                .map_err(|_| Error::Closed)?;
            return Ok(None);
        }
        let missing = self
            .sent
            .checked_sub(remote.sequence)
            .filter(|n| *n >= 0 && remote.sequence >= 0)
            .ok_or(Error::History)? as usize;
        if missing > self.history.len() {
            return Err(Error::History);
        }
        let catchup = wire::read_proto_bytes(stream, wire::CATCHUP_LIMIT).await?;
        let replay = Catchup {
            packets: self
                .history
                .iter()
                .skip(self.history.len() - missing)
                .map(|p| p.as_ref().clone())
                .collect(),
        };
        wire::write_proto(stream, &replay).await?;
        let mut remaining = catchup.as_slice();
        while let Some(packet) = wire::next_catchup_packet(&mut remaining)? {
            if let Some(event) = self.accept(packet).await? {
                return Ok(Some(event));
            }
        }
        Ok(None)
    }
    async fn session(&mut self) -> Result<Event, Error> {
        let close = self.close.clone();
        let (mut stream, response) = tokio::select! { _ = close.cancelled() => return Err(Error::Closed), result = self.setup() => result? };
        if response.status != 1 || response.reset {
            return Err(Error::History);
        }
        tokio::select! { _ = close.cancelled() => return Err(Error::Closed), result = self.initialize(&mut stream) => result? }
        loop {
            tokio::select! {
                _ = close.cancelled() => return Err(Error::Closed),
                result = self.events.send(Event::Online) => result.map_err(|_| Error::Closed)?,
            }
            match self.online(&mut stream).await {
                Ok(event) => return Ok(event),
                Err(error) if error.retryable() => {}
                Err(error) => return Err(error),
            }
            drop(stream);
            if close.is_cancelled() {
                return Err(Error::Closed);
            }
            tokio::select! {
                _ = close.cancelled() => return Err(Error::Closed),
                result = self.events.send(Event::Reconnecting) => result.map_err(|_| Error::Closed)?,
            }
            let mut attempt = 0u32;
            loop {
                let recovery = async {
                    let (mut next, response) = self.setup().await?;
                    if response.status != 2 {
                        return Err(Error::History);
                    }
                    let event = self.recover(&mut next, &response).await?;
                    Ok((next, event))
                };
                match tokio::select! { _ = close.cancelled() => return Err(Error::Closed), result = recovery => result }
                {
                    Ok((next, Some(event))) => {
                        drop(next);
                        return Ok(event);
                    }
                    Ok((next, None)) => {
                        stream = next;
                        break;
                    }
                    Err(Error::SessionEnded) => return Ok(Event::Exited { code: None }),
                    Err(error) if error.retryable() => {}
                    Err(error) => return Err(error),
                }
                // Deterministic per-session jitter avoids synchronized reconnect storms.
                let jitter = self.cfg.id.bytes().fold(attempt as u64, |n, b| {
                    n.wrapping_mul(31).wrapping_add(u64::from(b))
                }) % 251;
                let delay = Duration::from_millis((1000u64 << attempt.min(4)).min(10000) + jitter);
                tokio::select! { _ = close.cancelled() => return Err(Error::Closed), _ = tokio::time::sleep(delay) => {} }
                attempt = attempt.saturating_add(1);
            }
        }
    }
    async fn online(&mut self, stream: &mut BoxStream) -> Result<Event, Error> {
        let (mut reader, mut writer) = tokio::io::split(stream);
        let mut incoming = Vec::new();
        let mut chunk = [0; CHUNK];
        let mut outgoing: VecDeque<Vec<u8>> = VecDeque::new();
        let mut offset = 0;
        let mut active_input: Option<OwnedSemaphorePermit> = None;
        let mut clock = tokio::time::interval(Duration::from_millis(250));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut last_receive = tokio::time::Instant::now();
        let mut write_progress = tokio::time::Instant::now();
        let mut probe = false;
        let mut closing = None;
        let initial_size = *self.size.borrow_and_update();
        let packet = self.seal(
            protocol::TERMINAL_INFO,
            &initial_size.message().encode_to_vec(),
        )?;
        queue_frame(&mut outgoing, &packet);
        loop {
            while incoming.len() >= 4 {
                let length =
                    u32::from_be_bytes(incoming[..4].try_into().map_err(|_| Error::Malformed)?)
                        as usize;
                if !(18..=wire::FRAME_LIMIT).contains(&length) {
                    return Err(Error::Malformed);
                }
                if incoming.len() < length + 4 {
                    break;
                }
                let packet = incoming[4..length + 4].to_vec();
                incoming.drain(..length + 4);
                // Slow consumers exert backpressure, but cannot prevent a local close.
                let close = self.close.clone();
                let event = if closing.is_some() {
                    tokio::time::timeout(Duration::from_secs(2), self.accept(&packet))
                        .await
                        .map_err(|_| Error::Closed)??
                } else {
                    tokio::select! { biased; _ = close.cancelled() => return Err(Error::Closed), result = self.accept(&packet) => result? }
                };
                if let Some(event) = event {
                    return Ok(event);
                }
                last_receive = tokio::time::Instant::now();
                probe = false;
            }
            if let Some(deadline) = closing
                && tokio::time::Instant::now() >= deadline
            {
                return Ok(Event::Closed {
                    remote_confirmed: false,
                });
            }
            let pending = outgoing.front().map(|p| &p[offset..]).unwrap_or(&[]);
            tokio::select! {
                _ = self.close.cancelled(), if closing.is_none() => {
                    closing = Some(tokio::time::Instant::now() + Duration::from_secs(2));
                    let packet = self.seal(protocol::TERMINAL_INFO, &TerminalInfo { command: 1, command_version: 1, ..Default::default() }.encode_to_vec())?;
                    queue_frame(&mut outgoing, &packet);
                }
                result = reader.read(&mut chunk) => {
                    let n = result?;
                    if n == 0 { return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into()); }
                    incoming.extend_from_slice(&chunk[..n]);
                }
                result = writer.write(pending), if !pending.is_empty() => {
                    let n = result?;
                    if n == 0 { return Err(std::io::Error::from(std::io::ErrorKind::WriteZero).into()); }
                    offset += n; write_progress = tokio::time::Instant::now();
                    if offset == outgoing.front().expect("pending frame").len() { outgoing.pop_front(); offset = 0; if outgoing.is_empty() { drop(active_input.take()); } }
                }
                input = self.input.recv(), if outgoing.is_empty() && closing.is_none() => {
                    let Some(input) = input else { return Err(Error::Closed); };
                    for data in input.data.chunks(CHUNK) {
                        let packet = self.seal(protocol::TERMINAL_BUFFER, &TerminalBuffer { data: data.to_vec() }.encode_to_vec())?;
                        queue_frame(&mut outgoing, &packet);
                    }
                    active_input = Some(input._permit);
                    write_progress = tokio::time::Instant::now();
                }
                changed = self.size.changed(), if outgoing.is_empty() && closing.is_none() => {
                    changed.map_err(|_| Error::Closed)?;
                    let size = *self.size.borrow_and_update();
                    let packet = self.seal(protocol::TERMINAL_INFO, &size.message().encode_to_vec())?;
                    queue_frame(&mut outgoing, &packet);
                    write_progress = tokio::time::Instant::now();
                }
                _ = clock.tick() => {
                    if !outgoing.is_empty() && write_progress.elapsed() >= wire::IDLE { return Err(Error::Timeout); }
                    if last_receive.elapsed() >= HEARTBEAT {
                        if probe && last_receive.elapsed() >= HEARTBEAT * 2 { return Err(Error::Timeout); }
                        if !probe && outgoing.is_empty() {
                            let packet = self.seal(protocol::KEEP_ALIVE, &[])?;
                            queue_frame(&mut outgoing, &packet); probe = true;
                            write_progress = tokio::time::Instant::now();
                        }
                    }
                }
            }
        }
    }
}
fn queue_frame(queue: &mut VecDeque<Vec<u8>>, packet: &[u8]) {
    let mut frame = Vec::with_capacity(packet.len() + 4);
    frame.extend_from_slice(&(packet.len() as u32).to_be_bytes());
    frame.extend_from_slice(packet);
    queue.push_back(frame);
}

#[cfg(test)]
mod tests;
