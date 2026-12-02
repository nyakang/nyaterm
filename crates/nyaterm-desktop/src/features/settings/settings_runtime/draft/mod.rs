//! Settings draft lifecycle, validation, persistence and merge policy.
mod apply;
mod lifecycle;
mod merge;
mod validation;

pub(in crate::features::settings) use merge::copy_workspace_state;

#[cfg(test)]
mod tests;
