//! One FTP control connection, its passive data channel and its transfers.
//!
//! A session owns its sockets and runs on its own thread. It never calls back
//! into GPUI: lifecycle and transfer facts leave through the bounded event
//! channel, and live progress is published in the shared transfer snapshots.
//! Every blocking wait polls the service stop flag, so stopping never waits for
//! a negotiated timeout.

use std::collections::VecDeque;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::SyncSender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use nyaterm_core::models::networktools::FtpSettings;

use super::command::{self, Command};
use super::list;
use super::passive;
use super::path::{self, FtpPathError, WriteTarget};
use super::server;
use crate::networktools::event::{NetworkToolEvent, TransferDirection, TransferOutcome};
use crate::networktools::registry::NetworkToolKind;
use crate::networktools::socket::{POLL, SessionSocket};
use crate::networktools::status::TransferSnapshot;

/// Transfer buffer. Large enough that progress updates stay cheap.
const IO_CHUNK: usize = 64 * 1024;
/// Keep the most recent entries eligible for cleanup. In particular, a
/// just-uploaded temporary file must be renameable even after a long batch.
const MAX_TRACKED_PATHS: usize = 256;

#[derive(Default)]
struct RecentPaths(VecDeque<PathBuf>);

impl RecentPaths {
    fn record(&mut self, path: PathBuf) {
        self.forget(&path);
        if self.0.len() == MAX_TRACKED_PATHS {
            self.0.pop_front();
        }
        self.0.push_back(path);
    }

    fn contains(&self, path: &Path) -> bool {
        self.0.iter().any(|entry| entry == path)
    }

    fn forget(&mut self, path: &Path) {
        self.0.retain(|entry| entry != path);
    }
}

pub(crate) struct SessionContext {
    pub kind: NetworkToolKind,
    pub generation: u64,
    pub root: PathBuf,
    pub config: FtpSettings,
    pub events: SyncSender<NetworkToolEvent>,
    pub transfers: Arc<Mutex<Vec<TransferSnapshot>>>,
    pub stop: Arc<AtomicBool>,
}

enum Flow {
    Continue,
    Close,
}

enum ReadFailure {
    /// The client was silent for the idle timeout.
    Idle,
    /// The client closed the control connection.
    Disconnected,
    /// A line outgrew [`command::MAX_COMMAND_LINE`].
    TooLong,
    /// The service is stopping.
    Stopped,
    /// A socket error ended the connection.
    Io,
}

pub(crate) fn run(stream: TcpStream, peer: SocketAddr, ctx: SessionContext) {
    let _ = stream.set_nodelay(true);
    let Ok(writer) = stream.try_clone() else {
        return;
    };
    let Ok(writer) = SessionSocket::new(
        writer,
        Duration::from_secs(ctx.config.io_timeout_secs.into()),
        &ctx.stop,
    ) else {
        return;
    };
    let mut session = Session {
        reader: stream,
        writer,
        peer,
        ctx,
        logged_in: false,
        pending_user: None,
        cwd: path::ROOT.to_string(),
        passive: None,
        rename_from: None,
        written: RecentPaths::default(),
        created_dirs: RecentPaths::default(),
    };
    session.serve();
}

struct Session {
    reader: TcpStream,
    writer: SessionSocket,
    peer: SocketAddr,
    ctx: SessionContext,
    logged_in: bool,
    pending_user: Option<String>,
    cwd: String,
    passive: Option<TcpListener>,
    /// Source of a pending `RNFR`, resolved once so `RNTO` cannot re-resolve a
    /// path that changed in between.
    rename_from: Option<PathBuf>,
    /// Files this session committed. They stay renameable and deletable even
    /// when overwriting is disabled, because they were never user data.
    written: RecentPaths,
    created_dirs: RecentPaths,
}

impl Session {
    fn serve(&mut self) {
        let idle_timeout = Duration::from_secs(u64::from(self.ctx.config.idle_timeout_secs));
        if !self.reply(220, "NyaTerm FTP server ready") {
            return;
        }
        let mut buffer = Vec::new();
        loop {
            if self.ctx.stop.load(Ordering::Relaxed) {
                self.reply(421, "Service stopping");
                return;
            }
            let deadline = Instant::now() + idle_timeout;
            let line = match read_line(&mut self.reader, &mut buffer, deadline, &self.ctx.stop) {
                Ok(line) => line,
                Err(ReadFailure::Idle) => {
                    self.reply(421, "Idle timeout");
                    return;
                }
                Err(ReadFailure::TooLong) => {
                    // The rest of the oversized line is still in flight; drop it
                    // rather than parsing a fragment as a command.
                    buffer.clear();
                    if !self.reply(500, "Command line too long") {
                        return;
                    }
                    continue;
                }
                Err(ReadFailure::Stopped) => {
                    self.reply(421, "Service stopping");
                    return;
                }
                Err(_) => return,
            };
            match self.handle(&line) {
                Flow::Continue => {}
                Flow::Close => return,
            }
        }
    }

    fn io_timeout(&self) -> Duration {
        Duration::from_secs(u64::from(self.ctx.config.io_timeout_secs))
    }

    fn handle(&mut self, line: &str) -> Flow {
        let io_timeout = self.io_timeout();
        match command::parse(line) {
            Command::User(name) => {
                self.logged_in = false;
                self.rename_from = None;
                self.passive = None;
                self.written = RecentPaths::default();
                self.created_dirs = RecentPaths::default();
                self.login_user(name.trim());
            }
            Command::Pass(password) => self.login_password(&password),
            Command::Syst => {
                self.reply(215, "UNIX Type: L8");
            }
            Command::Feat => return self.reply_features(),
            Command::Opts(argument) => {
                if argument.starts_with("UTF8") {
                    self.reply(200, "UTF8 mode enabled");
                } else {
                    self.reply(501, "Unsupported option");
                }
            }
            Command::Pwd => {
                if self.require_login() {
                    let quoted = self.cwd.replace('"', "\"\"");
                    let message = format!("\"{quoted}\" is the current directory");
                    self.reply(257, &message);
                }
            }
            Command::Cwd(argument) => self.change_directory(&argument),
            Command::Cdup => self.change_directory(".."),
            Command::MakeDirectory(name) => self.make_directory(&name),
            Command::RemoveDirectory(name) => self.remove_directory(&name),
            // TYPE is accepted for compatibility. Data is always transferred
            // byte for byte, so ASCII and image mode behave identically.
            Command::Type(argument) => match argument.as_str() {
                "A" | "A N" => {
                    self.reply(200, "Type set to A");
                }
                "I" | "L 8" => {
                    self.reply(200, "Type set to I");
                }
                _ => {
                    self.reply(504, "Unsupported type");
                }
            },
            Command::Mode(argument) => {
                if argument == "S" {
                    self.reply(200, "Mode set to S");
                } else {
                    self.reply(504, "Unsupported mode");
                }
            }
            Command::Stru(argument) => {
                if argument == "F" {
                    self.reply(200, "Structure set to F");
                } else {
                    self.reply(504, "Unsupported structure");
                }
            }
            Command::Pasv => self.enter_passive(false),
            Command::Epsv => self.enter_passive(true),
            Command::List(path) => self.list_directory(path.as_deref(), false, io_timeout),
            Command::Nlst(path) => self.list_directory(path.as_deref(), true, io_timeout),
            Command::Retr(name) => self.retrieve(&name, io_timeout),
            Command::Stor(name) => self.store(&name, io_timeout),
            Command::Size(name) => self.size(&name),
            Command::RenameFrom(name) => self.stage_rename(&name),
            Command::RenameTo(name) => self.apply_rename(&name),
            Command::Delete(name) => self.delete(&name),
            Command::Noop => {
                self.reply(200, "OK");
            }
            Command::Abort => {
                self.reply(226, "Abort successful");
            }
            Command::Quit => {
                self.reply(221, "Goodbye");
                return Flow::Close;
            }
            Command::ActiveMode(verb) => {
                let message = format!("{verb} is not supported; use PASV or EPSV");
                self.reply(502, &message);
            }
            Command::Unknown(verb) => {
                if verb.is_empty() {
                    self.reply(500, "Empty command");
                } else {
                    let message = format!("{verb} is not implemented");
                    self.reply(502, &message);
                }
            }
        }
        Flow::Continue
    }

    fn login_user(&mut self, name: &str) {
        if name.is_empty() {
            self.pending_user = None;
            self.reply(501, "Missing username");
            return;
        }
        let configured = self.ctx.config.username.trim();
        if is_anonymous(name) && self.ctx.config.allow_anonymous {
            self.pending_user = Some(name.to_string());
            self.reply(331, "Anonymous login ok, send your email as password");
        } else if !configured.is_empty() && name == configured {
            self.pending_user = Some(name.to_string());
            self.reply(331, "Password required");
        } else if is_anonymous(name) {
            // A named account keeps precedence above, so this only reports the
            // setting that actually refused anonymous access.
            self.pending_user = None;
            self.reply(530, "Anonymous login is disabled");
        } else {
            self.pending_user = None;
            self.reply(530, "Login incorrect");
        }
    }

    fn login_password(&mut self, password: &str) {
        let Some(user) = self.pending_user.take() else {
            self.reply(503, "Send USER first");
            return;
        };
        let anonymous = is_anonymous(&user) && self.ctx.config.allow_anonymous;
        let named = user == self.ctx.config.username.trim()
            && self.ctx.config.credentials_configured()
            && self.ctx.config.verify_password(password);
        self.logged_in = anonymous || named;
        if self.logged_in {
            self.cwd = path::ROOT.to_string();
            self.reply(230, "Login successful");
        } else {
            self.reply(530, "Login incorrect");
        }
    }

    fn reply_features(&mut self) -> Flow {
        let mut message = String::from("211-Features:\r\n");
        for feature in [" UTF8", " EPSV", " PASV", " SIZE", " TYPE A;I"] {
            message.push_str(feature);
            message.push_str("\r\n");
        }
        message.push_str("211 End\r\n");
        if self.writer.write_all(message.as_bytes()).is_err() {
            return Flow::Close;
        }
        Flow::Continue
    }

    fn change_directory(&mut self, argument: &str) {
        if !self.require_login() {
            return;
        }
        let virtual_path = match path::normalize(&self.cwd, argument) {
            Ok(virtual_path) => virtual_path,
            Err(error) => {
                self.reply_path_error(&error);
                return;
            }
        };
        match path::directory(&self.ctx.root, &virtual_path) {
            Ok(_) => {
                self.cwd = virtual_path;
                self.reply(250, "Directory changed");
            }
            Err(error) => self.reply_path_error(&error),
        }
    }

    fn directory_target(&mut self, name: &str) -> Option<(String, PathBuf)> {
        if !self.require_login() {
            return None;
        }
        if !self.ctx.config.allow_upload {
            self.reply(550, "Directory changes are disabled");
            return None;
        }
        if name.is_empty() {
            self.reply(501, "Missing directory name");
            return None;
        }
        let target = path::normalize(&self.cwd, name).and_then(|virtual_path| {
            let target = path::entry_path(&self.ctx.root, &virtual_path)?;
            Ok((virtual_path, target))
        });
        match target {
            Ok(target) => Some(target),
            Err(error) => {
                self.reply_path_error(&error);
                None
            }
        }
    }

    fn make_directory(&mut self, name: &str) {
        let Some((virtual_path, target)) = self.directory_target(name) else {
            return;
        };
        match fs::create_dir(&target) {
            Ok(()) => {
                self.created_dirs.record(target);
                let quoted = virtual_path.replace('"', "\"\"");
                self.reply(257, &format!("\"{quoted}\" created"));
            }
            Err(error) => self.reply_path_error(&error.into()),
        }
    }

    fn remove_directory(&mut self, name: &str) {
        let Some((_, target)) = self.directory_target(name) else {
            return;
        };
        if !self.ctx.config.allow_overwrite && !self.created_dirs.contains(&target) {
            self.reply(550, "Removing existing directories is disabled");
            return;
        }
        // Reject links and the working directory, including aliases of it.
        if !fs::symlink_metadata(&target).is_ok_and(|meta| meta.is_dir())
            || path::directory(&self.ctx.root, &self.cwd).is_ok_and(|cwd| cwd.starts_with(&target))
        {
            self.reply(550, "Directory unavailable");
            return;
        }
        match fs::remove_dir(&target) {
            Ok(()) => {
                self.created_dirs.forget(&target);
                self.reply(250, "Directory removed");
            }
            Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => {
                self.reply(550, "Directory not empty");
            }
            Err(error) => self.reply_path_error(&error.into()),
        }
    }

    fn size(&mut self, name: &str) {
        if !self.require_login() {
            return;
        }
        let Some(resolved) = self.resolve_file(name) else {
            return;
        };
        match std::fs::metadata(&resolved) {
            Ok(metadata) => {
                self.reply(213, &metadata.len().to_string());
            }
            Err(error) => self.reply_path_error(&FtpPathError::from(error)),
        }
    }

    /// `RNFR` resolves and remembers the source. Clients that replace a file
    /// (including NyaTerm's own upload) need this pair; without it the whole
    /// write can only ever create new names.
    fn stage_rename(&mut self, name: &str) {
        if !self.require_login() {
            return;
        }
        self.rename_from = None;
        if !self.ctx.config.allow_upload {
            self.reply(550, "Renaming files is disabled");
            return;
        }
        let virtual_path = match path::normalize(&self.cwd, name) {
            Ok(virtual_path) => virtual_path,
            Err(error) => {
                self.reply_path_error(&error);
                return;
            }
        };
        match path::existing_file(&self.ctx.root, &virtual_path) {
            Ok(source) => {
                self.rename_from = Some(source);
                self.reply(350, "Ready for RNTO");
            }
            Err(error) => self.reply_path_error(&error),
        }
    }

    /// `RNTO` commits the pending rename. An existing destination is only
    /// replaced when overwriting is enabled, and never before the new name is
    /// known to be usable.
    fn apply_rename(&mut self, name: &str) {
        if !self.require_login() {
            return;
        }
        let Some(source) = self.rename_from.take() else {
            self.reply(503, "Send RNFR first");
            return;
        };
        // Without overwriting, a client may only rename files it uploaded in
        // this session. Otherwise the usual "move the old file aside" trick
        // would let it replace user data the setting protects.
        if !self.may_modify(&source) {
            self.reply(553, "Renaming existing files is disabled");
            return;
        }
        let virtual_path = match path::normalize(&self.cwd, name) {
            Ok(virtual_path) => virtual_path,
            Err(error) => {
                self.reply_path_error(&error);
                return;
            }
        };
        let target = match path::rename_target(
            &self.ctx.root,
            &virtual_path,
            self.ctx.config.allow_overwrite,
        ) {
            Ok(target) => target,
            Err(error) => {
                self.reply_path_error(&error);
                return;
            }
        };
        match path::commit_rename(&source, &target, self.ctx.config.allow_overwrite) {
            Ok(()) => {
                self.written.forget(&source);
                self.written.record(target);
                self.reply(250, "Rename successful");
            }
            Err(error) => self.reply_path_error(&error),
        }
    }

    /// `DELE` is part of the replacement flow: clients remove the temporary
    /// upload or the old file they moved aside. It therefore shares the write
    /// permission with overwriting, and a session may always delete what it
    /// uploaded itself.
    fn delete(&mut self, name: &str) {
        if !self.require_login() {
            return;
        }
        if !self.ctx.config.allow_upload {
            self.reply(550, "Deleting files is disabled");
            return;
        }
        let virtual_path = match path::normalize(&self.cwd, name) {
            Ok(virtual_path) => virtual_path,
            Err(error) => {
                self.reply_path_error(&error);
                return;
            }
        };
        match path::existing_file(&self.ctx.root, &virtual_path) {
            Ok(target) => {
                if !self.may_modify(&target) {
                    self.reply(550, "Deleting files is disabled");
                    return;
                }
                match fs::remove_file(&target) {
                    Ok(()) => {
                        self.written.forget(&target);
                        self.reply(250, "File deleted");
                    }
                    Err(error) => self.reply_path_error(&FtpPathError::from(error)),
                }
            }
            Err(error) => self.reply_path_error(&error),
        }
    }

    /// Overwriting allows every mutation. Without it, only files this session
    /// wrote may be renamed or removed.
    fn may_modify(&self, path: &std::path::Path) -> bool {
        self.ctx.config.allow_upload
            && (self.ctx.config.allow_overwrite || self.written.contains(path))
    }

    fn list_directory(&mut self, argument: Option<&str>, names_only: bool, io_timeout: Duration) {
        if !self.require_login() {
            return;
        }
        let virtual_path = match argument {
            Some(argument) => match path::normalize(&self.cwd, argument) {
                Ok(virtual_path) => virtual_path,
                Err(error) => {
                    self.reply_path_error(&error);
                    return;
                }
            },
            None => self.cwd.clone(),
        };
        let directory = match path::directory(&self.ctx.root, &virtual_path) {
            Ok(directory) => directory,
            Err(error) => {
                self.reply_path_error(&error);
                return;
            }
        };
        let entries = match list::collect(&directory) {
            Ok(entries) => entries,
            Err(error) => {
                self.reply_path_error(&FtpPathError::from(error));
                return;
            }
        };
        let body = if names_only {
            list::format_names(&entries)
        } else {
            list::format_list(&entries)
        };
        self.send_buffer(body.as_bytes(), io_timeout);
    }

    fn retrieve(&mut self, name: &str, io_timeout: Duration) {
        if !self.require_login() {
            return;
        }
        let Some(target) = self.resolve_file(name) else {
            return;
        };
        let virtual_path = path::normalize(&self.cwd, name).unwrap_or_else(|_| name.to_string());
        let mut file = match File::open(&target) {
            Ok(file) => file,
            Err(error) => {
                self.reply_path_error(&FtpPathError::from(error));
                return;
            }
        };
        let total = file.metadata().ok().map(|metadata| metadata.len());
        let id = server::next_transfer_id();
        begin_transfer(
            &self.ctx,
            id,
            TransferDirection::Download,
            &virtual_path,
            total,
            self.peer,
        );
        let outcome = self.stream_download(&mut file, id, io_timeout);
        end_transfer(
            &self.ctx,
            id,
            TransferDirection::Download,
            &virtual_path,
            self.peer,
            outcome,
        );
    }

    fn store(&mut self, name: &str, io_timeout: Duration) {
        if !self.require_login() {
            return;
        }
        if !self.ctx.config.allow_upload {
            self.reply(550, "Uploads are disabled");
            return;
        }
        if name.trim().is_empty() {
            self.reply(501, "Missing file name");
            return;
        }
        let virtual_path = match path::normalize(&self.cwd, name) {
            Ok(virtual_path) if virtual_path != path::ROOT => virtual_path,
            Ok(_) => {
                self.reply(550, "Target is a directory");
                return;
            }
            Err(error) => {
                self.reply_path_error(&error);
                return;
            }
        };
        let target = match path::write_target(
            &self.ctx.root,
            &virtual_path,
            self.ctx.config.allow_overwrite,
        ) {
            Ok(target) => target,
            Err(error) => {
                self.reply_path_error(&error);
                return;
            }
        };
        let id = server::next_transfer_id();
        // A part upload is renamed over its target right after the data
        // connection closes, so notices name the target the client asked for.
        let notice_path = path::upload_notice_path(&virtual_path);
        begin_transfer(
            &self.ctx,
            id,
            TransferDirection::Upload,
            notice_path,
            None,
            self.peer,
        );
        let outcome = self.stream_upload(target, id, io_timeout);
        end_transfer(
            &self.ctx,
            id,
            TransferDirection::Upload,
            notice_path,
            self.peer,
            outcome,
        );
    }

    fn stream_download(
        &mut self,
        file: &mut File,
        id: u64,
        io_timeout: Duration,
    ) -> TransferOutcome {
        let mut data = match self.accept_data(io_timeout) {
            Ok(data) => data,
            Err(outcome) => return outcome,
        };
        if !self.reply(150, "Opening data connection") {
            return failed("control connection closed");
        }
        let mut buffer = vec![0u8; IO_CHUNK];
        let mut done = 0u64;
        loop {
            if self.ctx.stop.load(Ordering::Relaxed) {
                self.reply(426, "Service stopping");
                return failed("service stopped");
            }
            let read = match file.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) => {
                    self.reply(451, "Local read failed");
                    return failed(error.to_string());
                }
            };
            if data.write_all(&buffer[..read]).is_err() {
                self.reply(426, "Connection closed; transfer aborted");
                return failed("data connection closed");
            }
            done += read as u64;
            update_progress(&self.ctx, id, done);
        }
        let _ = data.flush();
        drop(data);
        self.reply(226, "Transfer complete");
        TransferOutcome::Completed { bytes: done }
    }

    fn stream_upload(
        &mut self,
        mut target: WriteTarget,
        id: u64,
        io_timeout: Duration,
    ) -> TransferOutcome {
        let mut data = match self.accept_data(io_timeout) {
            Ok(data) => data,
            Err(outcome) => return outcome,
        };
        if !self.reply(150, "Opening data connection") {
            return failed("control connection closed");
        }
        let mut buffer = vec![0u8; IO_CHUNK];
        let mut done = 0u64;
        loop {
            if self.ctx.stop.load(Ordering::Relaxed) {
                self.reply(426, "Service stopping");
                return failed("service stopped");
            }
            match data.read(&mut buffer) {
                Ok(0) => break,
                Ok(read) => {
                    if let Err(error) = target.temp.write_all(&buffer[..read]) {
                        self.reply(451, "Local write failed");
                        return failed(error.to_string());
                    }
                    done += read as u64;
                    update_progress(&self.ctx, id, done);
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                    ) =>
                {
                    self.reply(426, "Data connection timed out");
                    return failed("transfer timed out");
                }
                Err(error) => {
                    self.reply(426, "Connection closed; transfer aborted");
                    return failed(error.to_string());
                }
            }
        }
        if let Err(error) = target.temp.flush() {
            self.reply(451, "Local write failed");
            return failed(error.to_string());
        }
        drop(data);
        if self.ctx.stop.load(Ordering::Relaxed) {
            self.reply(426, "Service stopping");
            return failed("service stopped");
        }
        let path = target.path.clone();
        match target.commit() {
            Ok(()) => {
                self.written.record(path);
                self.reply(226, "Transfer complete");
                TransferOutcome::Completed { bytes: done }
            }
            Err(error) => {
                let error = FtpPathError::from(error);
                self.reply_path_error(&error);
                failed(error.to_string())
            }
        }
    }

    fn send_buffer(&mut self, body: &[u8], io_timeout: Duration) {
        let mut data = match self.accept_data(io_timeout) {
            Ok(data) => data,
            Err(_) => return,
        };
        if !self.reply(150, "Opening data connection") {
            return;
        }
        let result = data.write_all(body).and_then(|()| data.flush());
        drop(data);
        match result {
            Ok(()) => {
                self.reply(226, "Transfer complete");
            }
            Err(_) => {
                self.reply(426, "Connection closed; transfer aborted");
            }
        }
    }

    /// Wait for the client's passive-mode connection. The listener is consumed
    /// so every transfer needs its own `PASV`/`EPSV`, matching RFC 959.
    fn accept_data(&mut self, io_timeout: Duration) -> Result<SessionSocket, TransferOutcome> {
        let Some(listener) = self.passive.take() else {
            self.reply(425, "Use PASV or EPSV first");
            return Err(failed("data connection was not requested"));
        };
        let _ = listener.set_nonblocking(true);
        let deadline = Instant::now() + io_timeout;
        loop {
            if self.ctx.stop.load(Ordering::Relaxed) {
                self.reply(421, "Service stopping");
                return Err(failed("service stopped"));
            }
            match listener.accept() {
                Ok((stream, peer)) if peer.ip().to_canonical() == self.peer.ip().to_canonical() => {
                    return stream
                        .set_nonblocking(false)
                        .and_then(|()| SessionSocket::new(stream, io_timeout, &self.ctx.stop))
                        .map_err(|_| {
                            self.reply(425, "Cannot configure data connection");
                            failed("cannot configure data connection")
                        });
                }
                Ok(_) => {} // Ignore unrelated peers without extending the deadline.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(error) => {
                    self.reply(425, &format!("Cannot open data connection: {error}"));
                    return Err(failed(error.to_string()));
                }
            }
            if Instant::now() >= deadline {
                self.reply(425, "Data connection timed out");
                return Err(failed("data connection timed out"));
            }
            thread::sleep(POLL);
        }
    }

    /// Bind the passive listener on the same local address the control
    /// connection arrived on, so a wildcard bind still hands out a usable IP.
    fn enter_passive(&mut self, extended: bool) {
        if !self.require_login() {
            return;
        }
        let Ok(local) = self.writer.stream.local_addr() else {
            self.reply(425, "Cannot determine a local address");
            return;
        };
        if !extended && !local.ip().is_ipv4() {
            self.reply(522, "Network protocol not supported; use EPSV");
            return;
        }
        self.passive = None;
        let listener = match bind_passive(local.ip(), &self.ctx.config) {
            Ok(listener) => listener,
            Err(error) => {
                self.reply(425, &format!("Cannot open passive port: {error}"));
                return;
            }
        };
        let Ok(port) = listener.local_addr().map(|addr| addr.port()) else {
            self.reply(425, "Cannot determine the passive port");
            return;
        };
        self.passive = Some(listener);
        if extended {
            self.write_reply(&passive::epsv_reply(port));
        } else if let IpAddr::V4(address) = local.ip() {
            self.write_reply(&passive::pasv_reply(address, port));
        }
    }

    fn resolve_file(&mut self, name: &str) -> Option<PathBuf> {
        if name.trim().is_empty() {
            self.reply(501, "Missing file name");
            return None;
        }
        let virtual_path = match path::normalize(&self.cwd, name) {
            Ok(virtual_path) => virtual_path,
            Err(error) => {
                self.reply_path_error(&error);
                return None;
            }
        };
        match path::file(&self.ctx.root, &virtual_path) {
            Ok(resolved) => Some(resolved),
            Err(error) => {
                self.reply_path_error(&error);
                None
            }
        }
    }

    fn require_login(&mut self) -> bool {
        if self.logged_in {
            return true;
        }
        self.reply(530, "Please log in with USER and PASS");
        false
    }

    /// Write one reply line. A failed write means the control connection is
    /// already gone; the caller's read loop ends on the next iteration.
    fn reply(&mut self, code: u16, text: &str) -> bool {
        let message = format!("{code} {text}\r\n");
        if code == 421 {
            // Allow one bounded farewell write after cancellation.
            return self
                .writer
                .stream
                .write(message.as_bytes())
                .is_ok_and(|n| n == message.len());
        }
        self.writer.write_all(message.as_bytes()).is_ok()
    }

    fn write_reply(&mut self, message: &str) {
        let _ = self.writer.write_all(message.as_bytes());
    }

    fn reply_path_error(&mut self, error: &FtpPathError) {
        match error {
            FtpPathError::InvalidName | FtpPathError::OutsideRoot => {
                self.reply(550, "Access denied");
            }
            FtpPathError::NotFound | FtpPathError::NotADirectory => {
                self.reply(550, "No such file or directory");
            }
            FtpPathError::AlreadyExists => {
                self.reply(550, "File already exists");
            }
            FtpPathError::IsDirectory => {
                self.reply(550, "Is a directory");
            }
            FtpPathError::Io(_) => {
                self.reply(451, "Local error");
            }
        }
    }
}

fn is_anonymous(user: &str) -> bool {
    user.eq_ignore_ascii_case("anonymous") || user.eq_ignore_ascii_case("ftp")
}

fn bind_passive(ip: IpAddr, config: &FtpSettings) -> io::Result<TcpListener> {
    let range = config.passive_port_range();
    let candidates = match range {
        Some((min, max)) => passive::port_candidates(min, max),
        None => passive::port_candidates(0, 0),
    };
    let mut last_error = None;
    for port in candidates {
        match TcpListener::bind(SocketAddr::new(ip, port)) {
            Ok(listener) => return Ok(listener),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| io::Error::other("no passive port available")))
}

/// Read one CRLF-terminated control line, rechecking the stop flag and the idle
/// deadline between reads so a silent client cannot outlive its timeout.
fn read_line(
    stream: &mut TcpStream,
    buffer: &mut Vec<u8>,
    deadline: Instant,
    stop: &AtomicBool,
) -> Result<String, ReadFailure> {
    loop {
        if let Some(position) = buffer.iter().position(|byte| *byte == b'\n') {
            let line = buffer.drain(..=position).collect::<Vec<_>>();
            let line = String::from_utf8_lossy(&line);
            return Ok(line.trim_end_matches(['\r', '\n']).to_string());
        }
        if buffer.len() > command::MAX_COMMAND_LINE {
            return Err(ReadFailure::TooLong);
        }
        if stop.load(Ordering::Relaxed) {
            return Err(ReadFailure::Stopped);
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(ReadFailure::Idle);
        }
        stream
            .set_read_timeout(Some(remaining.min(POLL)))
            .map_err(|_| ReadFailure::Io)?;
        let mut chunk = [0u8; 1024];
        match stream.read(&mut chunk) {
            Ok(0) => return Err(ReadFailure::Disconnected),
            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(_) => return Err(ReadFailure::Io),
        }
    }
}

fn failed(message: impl Into<String>) -> TransferOutcome {
    TransferOutcome::Failed {
        message: message.into(),
    }
}

fn begin_transfer(
    ctx: &SessionContext,
    id: u64,
    direction: TransferDirection,
    file: &str,
    total: Option<u64>,
    peer: SocketAddr,
) {
    {
        let mut transfers = ctx
            .transfers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        transfers.push(TransferSnapshot::new(
            ctx.generation,
            id,
            direction,
            file.to_string(),
            peer.to_string(),
            total,
        ));
    }
    let _ = ctx.events.send(NetworkToolEvent::TransferStarted {
        kind: ctx.kind,
        generation: ctx.generation,
        id,
        direction,
        file: file.to_string(),
        total,
        remote: peer.to_string(),
    });
}

fn update_progress(ctx: &SessionContext, id: u64, done: u64) {
    let mut transfers = ctx
        .transfers
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(snapshot) = transfers.iter_mut().find(|snapshot| snapshot.id == id) {
        snapshot.advance(done);
    }
}

fn end_transfer(
    ctx: &SessionContext,
    id: u64,
    direction: TransferDirection,
    file: &str,
    peer: SocketAddr,
    outcome: TransferOutcome,
) {
    {
        let mut transfers = ctx
            .transfers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        transfers.retain(|snapshot| snapshot.id != id);
    }
    let _ = ctx.events.send(NetworkToolEvent::TransferFinished {
        kind: ctx.kind,
        generation: ctx.generation,
        id,
        direction,
        file: file.to_string(),
        remote: peer.to_string(),
        outcome,
    });
}
