//! Settings draft lifecycle, validation, persistence and merge policy.
mod apply;
mod lifecycle;
mod merge;
mod validation;
mod workspace_layout;

pub(in crate::features::settings) use merge::copy_workspace_state;

#[cfg(test)]
mod tests;
