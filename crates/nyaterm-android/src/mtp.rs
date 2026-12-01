//! Owned, bounded MTP helper sessions. Blocking methods must run off the UI thread.
use crate::screen_process::ScreenChild;
use nyaterm_core::plugins::native::NativeLaunch;
use nyaterm_native_protocol::mtp::{
    self, CHUNK_BYTES, MAX_ENTRIES, MTP_PROTOCOL_VERSION, Request, Response,
};
pub use nyaterm_native_protocol::mtp::{Device, Entry, ErrorCode, ObjectId};
use std::io::{Read, Write};
use std::process::{ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

type Result<T> = std::result::Result<T, Error>;
pub type Cancellation = Arc<dyn Fn() -> bool + Send + Sync>;
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("MTP device disconnected")]
    Disconnected,
    #[error("MTP operation cancelled or timed out")]
    Cancelled,
    #[error("MTP helper protocol error")]
    Protocol,
    #[error(transparent)]
    Backend(#[from] ErrorCode),
}
struct Watch {
    closed: AtomicBool,
    active: AtomicBool,
    touched: AtomicU64,
    epoch: Instant,
    cancel: Mutex<Option<Cancellation>>,
}
impl Watch {
    fn cancelled(&self) -> bool {
        self.cancel
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .is_some_and(|c| c())
    }
    fn touch(&self) {
        self.touched
            .store(self.epoch.elapsed().as_millis() as u64, Ordering::Release);
    }
}
struct Pipe {
    input: ChildStdin,
    output: ChildStdout,
    watch: Arc<Watch>,
}
impl Pipe {
    fn check_cancelled(&mut self) -> Result<()> {
        if !self.watch.cancelled() {
            return Ok(());
        }
        // Allow the backend to abort its stream and release device resources. The
        // watchdog reaps a hung helper after a bounded grace period.
        let _ = mtp::write(&mut self.input, &Request::Cancel);
        while let Ok(response) = mtp::read::<Response>(&mut self.output) {
            if matches!(response, Response::Done | Response::Error(_)) {
                break;
            }
        }
        Err(Error::Cancelled)
    }
    fn send(&mut self, request: Request) -> Result<()> {
        self.check_cancelled()?;
        self.watch.touch();
        mtp::write(&mut self.input, &request).map_err(|_| Error::Disconnected)
    }
    fn receive(&mut self) -> Result<Response> {
        self.check_cancelled()?;
        let response = mtp::read(&mut self.output).map_err(|_| Error::Disconnected)?;
        self.watch.touch();
        match response {
            Response::Error(error) => Err(error.into()),
            response => Ok(response),
        }
    }
    fn done(&mut self) -> Result<()> {
        match self.receive()? {
            Response::Done => Ok(()),
            _ => Err(Error::Protocol),
        }
    }
    fn ready(&mut self) -> Result<()> {
        match self.receive()? {
            Response::Ready => Ok(()),
            _ => Err(Error::Protocol),
        }
    }
}
pub struct Client {
    generation: u64,
    pipe: Mutex<Pipe>,
    watch: Arc<Watch>,
    _component: NativeLaunch,
}
impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MtpClient")
            .field("generation", &self.generation)
            .field("available", &self.is_valid())
            .finish()
    }
}
impl Drop for Client {
    fn drop(&mut self) {
        self.close();
    }
}
impl Client {
    pub fn spawn(component: NativeLaunch) -> Result<Self> {
        Self::spawn_cancellable(component, None)
    }
    fn spawn_cancellable(component: NativeLaunch, cancel: Option<Cancellation>) -> Result<Self> {
        let mut command = Command::new(&component.executable);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut process = ScreenChild::spawn(&mut command).map_err(|_| Error::Disconnected)?;
        let input = process
            .child_mut()
            .stdin
            .take()
            .ok_or(Error::Disconnected)?;
        let output = process
            .child_mut()
            .stdout
            .take()
            .ok_or(Error::Disconnected)?;
        let watch = Arc::new(Watch {
            closed: AtomicBool::new(false),
            active: AtomicBool::new(true),
            touched: AtomicU64::new(0),
            epoch: Instant::now(),
            cancel: Mutex::new(None),
        });
        let monitor = watch.clone();
        let component_guard = component.clone();
        std::thread::Builder::new()
            .name("mtp-process".into())
            .spawn(move || {
                let mut cancellation_started = None;
                loop {
                    if monitor.cancelled() {
                        cancellation_started.get_or_insert_with(Instant::now);
                    } else {
                        cancellation_started = None;
                    }
                    let expired = monitor.active.load(Ordering::Acquire)
                        && ((monitor.epoch.elapsed().as_millis() as u64)
                            .saturating_sub(monitor.touched.load(Ordering::Acquire))
                            > 30_000
                            || cancellation_started.is_some_and(|start| {
                                start.elapsed() >= Duration::from_millis(500)
                            }));
                    if expired
                        || monitor.closed.load(Ordering::Acquire)
                        || !matches!(process.child_mut().try_wait(), Ok(None))
                    {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                monitor.closed.store(true, Ordering::Release);
                process.terminate();
                drop(component_guard);
            })
            .map_err(|_| Error::Disconnected)?;
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let client = Self {
            generation: NEXT.fetch_add(1, Ordering::Relaxed),
            pipe: Mutex::new(Pipe {
                input,
                output,
                watch: watch.clone(),
            }),
            watch,
            _component: component,
        };
        client.operation(cancel, |pipe| {
            pipe.send(Request::Hello {
                version: MTP_PROTOCOL_VERSION,
            })?;
            match pipe.receive()? {
                Response::Hello {
                    version: MTP_PROTOCOL_VERSION,
                } => Ok(()),
                _ => Err(Error::Protocol),
            }
        })?;
        Ok(client)
    }
    pub fn generation(&self) -> u64 {
        self.generation
    }
    pub fn is_valid(&self) -> bool {
        !self.watch.closed.load(Ordering::Acquire)
    }
    pub fn close(&self) {
        self.watch.closed.store(true, Ordering::Release);
    }
    fn operation<T>(
        &self,
        cancel: Option<Cancellation>,
        operation: impl FnOnce(&mut Pipe) -> Result<T>,
    ) -> Result<T> {
        let mut pipe = loop {
            if !self.is_valid() {
                return Err(Error::Disconnected);
            }
            if cancel.as_ref().is_some_and(|c| c()) {
                return Err(Error::Cancelled);
            }
            match self.pipe.try_lock() {
                Ok(pipe) => break pipe,
                Err(std::sync::TryLockError::Poisoned(_)) => return Err(Error::Disconnected),
                Err(std::sync::TryLockError::WouldBlock) => {
                    std::thread::sleep(Duration::from_millis(20))
                }
            }
        };
        if !self.is_valid() {
            return Err(Error::Disconnected);
        }
        if cancel.as_ref().is_some_and(|c| c()) {
            return Err(Error::Cancelled);
        }
        *self.watch.cancel.lock().unwrap_or_else(|e| e.into_inner()) = cancel;
        self.watch.touch();
        self.watch.active.store(true, Ordering::Release);
        let result = operation(&mut pipe);
        self.watch.active.store(false, Ordering::Release);
        *self.watch.cancel.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if result.is_err() {
            self.close();
        }
        result
    }
    /// Busy transfers already exercise the connection; never queue a health probe
    /// behind them and occupy another blocking worker.
    pub fn probe(&self) -> bool {
        let mut pipe = match self.pipe.try_lock() {
            Ok(pipe) => pipe,
            Err(std::sync::TryLockError::WouldBlock) => return self.is_valid(),
            Err(_) => return false,
        };
        if !self.is_valid() {
            return false;
        }
        self.watch.touch();
        self.watch.active.store(true, Ordering::Release);
        let result = (|| {
            pipe.send(Request::List { parent: None })?;
            let mut count = 0;
            loop {
                match pipe.receive()? {
                    Response::Entry(entry) if count < MAX_ENTRIES && entry.id.valid() => count += 1,
                    Response::Done => return Ok(()),
                    _ => return Err(Error::Protocol),
                }
            }
        })();
        self.watch.active.store(false, Ordering::Release);
        if result.is_err() {
            self.close();
        }
        result.is_ok()
    }
    pub fn discover(component: NativeLaunch) -> Result<Vec<Device>> {
        let client = Self::spawn(component)?;
        client.operation(None, |pipe| {
            pipe.send(Request::Discover)?;
            let mut devices = Vec::new();
            loop {
                match pipe.receive()? {
                    Response::Device(device)
                        if devices.len() < 256
                            && device.id.len() <= mtp::MAX_ID_BYTES
                            && device.name.len() <= mtp::MAX_ID_BYTES =>
                    {
                        devices.push(device)
                    }
                    Response::Done => return Ok(devices),
                    _ => return Err(Error::Protocol),
                }
            }
        })
    }
    pub fn open(component: NativeLaunch, device: &str) -> Result<Arc<Self>> {
        Self::open_cancellable(component, device, None)
    }
    fn open_cancellable(
        component: NativeLaunch,
        device: &str,
        cancel: Option<Cancellation>,
    ) -> Result<Arc<Self>> {
        type Registry =
            Mutex<std::collections::HashMap<(std::path::PathBuf, String), std::sync::Weak<Client>>>;
        static CLIENTS: std::sync::OnceLock<Registry> = std::sync::OnceLock::new();
        let mut registry = CLIENTS
            .get_or_init(Default::default)
            .lock()
            .map_err(|_| Error::Disconnected)?;
        registry.retain(|_, client| client.strong_count() > 0);
        let key = (component.executable.clone(), device.to_string());
        if let Some(client) = registry
            .get(&key)
            .and_then(std::sync::Weak::upgrade)
            .filter(|client| client.is_valid())
        {
            return Ok(client);
        }
        let client = Arc::new(Self::spawn_cancellable(component, cancel.clone())?);
        client.operation(cancel, |pipe| {
            pipe.send(Request::Open {
                device: device.into(),
            })?;
            pipe.done()
        })?;
        registry.insert(key, Arc::downgrade(&client));
        Ok(client)
    }
    pub fn test(component: NativeLaunch, device: &str, cancel: Cancellation) -> Result<()> {
        let client = Self::open_cancellable(component, device, Some(cancel.clone()))?;
        client
            .entries_cancellable(Request::List { parent: None }, Some(cancel))
            .map(|_| ())
    }
    fn entries(&self, request: Request) -> Result<Vec<Entry>> {
        self.entries_cancellable(request, None)
    }
    fn entries_cancellable(
        &self,
        request: Request,
        cancel: Option<Cancellation>,
    ) -> Result<Vec<Entry>> {
        self.operation(cancel, |pipe| {
            pipe.send(request)?;
            let mut entries = Vec::new();
            loop {
                match pipe.receive()? {
                    Response::Entry(entry)
                        if entries.len() < MAX_ENTRIES
                            && entry.id.valid()
                            && entry.name.len() <= mtp::MAX_ID_BYTES =>
                    {
                        entries.push(entry)
                    }
                    Response::Done => return Ok(entries),
                    _ => return Err(Error::Protocol),
                }
            }
        })
    }
    pub fn list(&self, parent: Option<&ObjectId>) -> Result<Vec<Entry>> {
        self.entries(Request::List {
            parent: parent.cloned(),
        })
    }
    pub fn stat(&self, id: &ObjectId) -> Result<Entry> {
        let mut entries = self.entries(Request::Stat { id: id.clone() })?;
        if entries.len() != 1 {
            return Err(Error::Protocol);
        }
        Ok(entries.remove(0))
    }
    pub fn mkdir(&self, parent: &ObjectId, name: &str) -> Result<Entry> {
        let mut entries = self.entries(Request::CreateDirectory {
            parent: parent.clone(),
            name: name.into(),
        })?;
        if entries.len() != 1 {
            return Err(Error::Protocol);
        }
        Ok(entries.remove(0))
    }
    pub fn download(
        &self,
        id: &ObjectId,
        output: &mut impl Write,
        cancel: Cancellation,
        mut progress: impl FnMut(u64),
    ) -> Result<u64> {
        self.operation(Some(cancel), |pipe| {
            pipe.send(Request::Download { id: id.clone() })?;
            let size = match pipe.receive()? {
                Response::Entry(entry) if entry.id == *id && !entry.directory => {
                    entry.size.ok_or(Error::Protocol)?
                }
                _ => return Err(Error::Protocol),
            };
            let mut received = 0u64;
            loop {
                match pipe.receive()? {
                    Response::Data(bytes) if !bytes.is_empty() && bytes.len() <= CHUNK_BYTES => {
                        received = received
                            .checked_add(bytes.len() as u64)
                            .filter(|n| *n <= size)
                            .ok_or(Error::Protocol)?;
                        output
                            .write_all(&bytes)
                            .map_err(|_| Error::Backend(ErrorCode::TransferFailed))?;
                        progress(received);
                    }
                    Response::Done if received == size => return Ok(received),
                    _ => return Err(Error::Protocol),
                }
            }
        })
    }
    pub fn upload(
        &self,
        parent: &ObjectId,
        name: &str,
        size: u64,
        input: &mut impl Read,
        cancel: Cancellation,
        mut progress: impl FnMut(u64),
    ) -> Result<Entry> {
        self.operation(Some(cancel), |pipe| {
            pipe.send(Request::Upload {
                parent: parent.clone(),
                name: name.into(),
                size,
            })?;
            pipe.ready()?;
            let mut buffer = vec![0; CHUNK_BYTES];
            let mut sent = 0;
            while sent < size {
                let n = (size - sent).min(buffer.len() as u64) as usize;
                input
                    .read_exact(&mut buffer[..n])
                    .map_err(|_| Error::Backend(ErrorCode::TransferFailed))?;
                pipe.send(Request::Data(buffer[..n].to_vec()))?;
                pipe.ready()?;
                sent += n as u64;
                progress(sent);
            }
            pipe.send(Request::Finish)?;
            let entry = match pipe.receive()? {
                Response::Entry(entry) if entry.id.valid() && entry.size == Some(size) => entry,
                _ => return Err(Error::Protocol),
            };
            pipe.done()?;
            Ok(entry)
        })
    }
}

#[cfg(all(unix, any(test, feature = "test-support")))]
pub mod test_support;
#[cfg(all(test, unix))]
mod tests;
