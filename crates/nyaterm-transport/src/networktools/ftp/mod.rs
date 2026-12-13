//! FTP server implementation.
//!
//! The listener, its control connections and every data connection live on
//! owned threads. Only passive data channels are implemented: active `PORT`
//! transfers would let a remote client ask this process to dial an arbitrary
//! address, so they are refused with a permanent negative reply.

pub(crate) mod command;
pub(crate) mod list;
pub(crate) mod passive;
pub(crate) mod path;
pub(crate) mod server;
pub(crate) mod session;

pub(crate) use server::FtpServer;

#[cfg(test)]
mod tests;
