//! Connection editor compatibility adapters, defaults, validation and discovery.
mod defaults;
mod discovery;
mod editor_conversion;
#[cfg(test)]
mod tests;
mod text;
mod toggles;
mod validation;

pub(super) use defaults::{
    apply_session_defaults, build_default_session_settings, default_session_settings_kind_id,
};
pub(super) use editor_conversion::{
    build_saved_connection_from_editor, connection_editor_from_saved,
};
pub(in crate::features) use toggles::ConnectionEditorToggle;
pub(super) use validation::{ConnectionEditorValidationError, validate_editor_account};
