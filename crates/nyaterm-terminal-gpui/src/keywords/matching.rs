//! The import site of the keyword highlight matching helpers.
//!
//! The helpers live in the core crate because the paint path, the rule editor
//! and the import path all have to build the very same source. A pattern that
//! the editor accepts has to compile on the import path too, otherwise an
//! imported rule would behave differently from an edited one.
//!
//! This module re-exports them so the presentation code keeps a single import
//! site and does not have to know where the helpers live.

pub use nyaterm_core::keyword_highlight_matching::keyword_pattern_source;
