//! Host scan — the network tools panel's "network scan" window.
//!
//! `table` owns the fixed column layout and cell rendering; `view` owns the
//! child window, its toolbar and the target drawer; `open_target` decides
//! between reopening a saved connection and seeding a new one.

pub mod open_target;
pub mod table;
pub mod view;
