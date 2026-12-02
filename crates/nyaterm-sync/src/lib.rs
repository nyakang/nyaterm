//! Pure causal synchronization. I/O and business data ownership live in adapters.
pub mod application;
pub mod engine;
pub mod extensions;
pub mod protocol;
pub mod selection;
pub mod terminal_macros;
pub mod trust;

pub mod auto_sync;
