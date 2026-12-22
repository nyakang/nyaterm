//! Telnet server: plain-text login followed by one interactive shell.
//!
//! Only the shell is served. There is no file transfer, no port forwarding and no
//! encryption; the settings default to loopback and the login prompt runs before
//! any pseudo terminal is opened.

pub(crate) mod codec;
mod context;
mod login;
mod pty;
mod server;
mod session;

pub(crate) use server::TelnetServer;
