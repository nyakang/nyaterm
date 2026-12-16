//! Host scan — the "network scan" tool: which hosts of a range answer, and
//! which of the connection-type ports they expose.
//!
//! The scan reuses the ping sweep's pieces instead of its own machinery: target
//! parsing (`ping::parse_targets`), the native ICMP echo (`ping::ping_one`) and
//! the flat worker pool with a shared cursor.
//!
//! Everything here runs on worker threads. The desktop owns the child window,
//! the 200 ms event pump, the row projection and the "create connection" flow.
//!
//! A host scan also offers a deep port sweep of one host, which is a mode of
//! this runner rather than a separate tool. A standalone port scan of a single
//! host is a different feature and would live in its own module.

mod hostname;
mod neighbors;
mod runner;

pub use runner::{HostScanConfig, HostScanEvent, HostScanHostUpdate, HostScanRunner};
