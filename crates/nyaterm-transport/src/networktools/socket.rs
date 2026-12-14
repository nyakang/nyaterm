//! Keep cancellation latency independent of the service's inactivity timeout.
use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

pub(super) const POLL: Duration = Duration::from_millis(200);

pub(super) struct SessionSocket {
    pub stream: TcpStream,
    timeout: Duration,
    stop: Arc<AtomicBool>,
}

impl SessionSocket {
    pub fn new(stream: TcpStream, timeout: Duration, stop: &Arc<AtomicBool>) -> io::Result<Self> {
        stream.set_write_timeout(Some(POLL.min(timeout)))?;
        stream.set_read_timeout(Some(POLL.min(timeout)))?;
        Ok(Self {
            stream,
            timeout,
            stop: Arc::clone(stop),
        })
    }

    fn transfer(
        &mut self,
        mut operation: impl FnMut(&mut TcpStream) -> io::Result<usize>,
    ) -> io::Result<usize> {
        let deadline = Instant::now() + self.timeout;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(io::ErrorKind::ConnectionAborted.into());
            }
            match operation(&mut self.stream) {
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    if Instant::now() >= deadline {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                result => return result,
            }
        }
    }
}

impl Read for SessionSocket {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.transfer(|stream| stream.read(bytes))
    }
}

impl Write for SessionSocket {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.transfer(|stream| stream.write(bytes))
    }
    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}
