//! Real lrzsz peer for the loopback runtime benchmark (Unix only).
use std::io::{Read, Write};
use std::net::TcpStream;
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Peer(Child);

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(super) fn run(
    mut stream: TcpStream,
    source: &Path,
    destination: &Path,
    download: bool,
    reply_delay: Duration,
) -> anyhow::Result<()> {
    let deadline = Instant::now() + Duration::from_secs(120);
    if download {
        // Downloads need no response-delay relay; connect sz directly.
        let mut peer = Peer(
            Command::new("sz")
                .args(["-q", "-b", "-e"])
                .arg(source)
                .stdin(Stdio::from(OwnedFd::from(stream.try_clone()?)))
                .stdout(Stdio::from(OwnedFd::from(stream)))
                .stderr(Stdio::null())
                .spawn()?,
        );
        return wait_peer(&mut peer, deadline);
    }
    let (mut output, child_output) = UnixStream::pair()?;
    output.set_read_timeout(Some(Duration::from_secs(30)))?;
    let mut command = Command::new("rz");
    command
        .args(["-q", "-b", "-e"])
        .stdin(Stdio::from(OwnedFd::from(stream.try_clone()?)))
        .stdout(Stdio::from(OwnedFd::from(child_output)))
        .stderr(Stdio::null())
        .arg("-y")
        .current_dir(destination);
    let mut peer = Peer(command.spawn()?);
    drop(command);
    let mut bytes = [0; 64 * 1024];
    loop {
        anyhow::ensure!(Instant::now() < deadline, "lrzsz peer timed out");
        let read = output.read(&mut bytes)?;
        if read == 0 {
            break;
        }
        // Delay only the upload receiver's replies. Delaying every payload
        // read instead would impose an artificial bandwidth limit.
        if !reply_delay.is_zero() {
            std::thread::sleep(reply_delay);
        }
        stream.write_all(&bytes[..read])?;
    }
    wait_peer(&mut peer, deadline)
}

fn wait_peer(peer: &mut Peer, deadline: Instant) -> anyhow::Result<()> {
    loop {
        if let Some(status) = peer.0.try_wait()? {
            anyhow::ensure!(status.success(), "lrzsz peer exited with {status}");
            return Ok(());
        }
        anyhow::ensure!(Instant::now() < deadline, "lrzsz peer did not exit");
        std::thread::sleep(Duration::from_millis(1));
    }
}
