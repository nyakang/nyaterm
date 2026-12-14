//! Read-only HTTP file server.
//!
//! The listener and every accepted connection live on owned threads. Requests
//! are parsed and answered without touching GPUI, and every request fact leaves
//! through the same bounded event channel the other network tools use.

pub(crate) mod date;
pub(crate) mod listing;
pub(crate) mod mime;
pub(crate) mod path;
pub(crate) mod range;
pub(crate) mod request;
pub(crate) mod server;
pub(crate) mod session;

pub(crate) use server::HttpServer;

#[cfg(test)]
mod tests;
