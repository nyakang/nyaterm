//! Port scan — the network tools panel's single-host port scanner.
//!
//! `groups` owns group selection and preset editing helpers, `table` the
//! results layout and cells, `view` the child window. The authoritative state
//! lives in `features::networktools::state` next to the other diagnostic tools,
//! and the scan itself runs in `nyaterm_transport::port_scan`.

pub mod groups;
pub mod table;
pub mod view;
