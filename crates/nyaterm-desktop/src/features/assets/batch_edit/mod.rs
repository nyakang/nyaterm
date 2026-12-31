//! Protocol-preserving batch edits with one authoritative draft and atomic storage submission.
mod basis;
mod draft;
pub(super) mod field_policy;
mod fields;
mod options;
pub(super) mod panel;
mod runtime;
mod snapshot;
mod view;
mod window;
pub(in crate::features) use draft::{AssetBatchEditDraft, BatchEditMode};
pub(in crate::features) use fields::BatchFieldKey;
#[cfg(test)]
pub(in crate::features) use runtime::AssetBatchSaveSummary;
pub(in crate::features) const ASSET_BATCH_SELECT_PREFIX: &str = "asset-batch.select.";
pub(in crate::features) const ASSET_BATCH_TEXT_PREFIX: &str = "asset-batch.";
#[cfg(test)]
mod tests;

/// Protocols the batch editor offers a scope for.
///
/// A browser connection holds one address, and two addresses are by definition
/// different, so there is no field worth writing across a selection. The kind
/// still counts and filters as an asset (`ConnectionBatchKind::Browser`); it
/// simply has no batch form.
pub(in crate::features) fn batch_editable_kinds()
-> impl Iterator<Item = crate::models::ConnectionKindTab> {
    crate::models::ConnectionKindTab::ALL
        .into_iter()
        .filter(|kind| *kind != crate::models::ConnectionKindTab::Browser)
}
