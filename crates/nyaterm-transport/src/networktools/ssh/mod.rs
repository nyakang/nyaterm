//! SSH/SFTP server.
//!
//! One listener serves the interactive shell (a local PTY) and the `sftp`
//! subsystem. The protocol layer is `russh`, file transfers use `russh-sftp`,
//! and shell sessions reuse the pinned `portable-pty` supply.

mod context;
mod handler;
mod pty;
mod server;
mod sftp;

#[cfg(test)]
mod tests;

pub(crate) use server::SshServer;
