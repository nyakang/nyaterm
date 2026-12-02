//! Presentation components; application state and effects remain with the caller.
use nyaterm_i18n::SharedCatalogBackend;
rust_i18n::i18n!(
    "i18n-bridge",
    fallback = "en",
    backend = SharedCatalogBackend
);
pub mod batch_editor;
pub mod details;
pub mod editor_frame;
pub mod editor_options;
pub mod forms;
pub mod hover_card;
pub mod models;
pub mod panel;
pub mod rows;
