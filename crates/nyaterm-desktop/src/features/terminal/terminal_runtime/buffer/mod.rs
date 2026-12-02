//! Terminal worker requests, UI application, effects and consumption policy.
mod apply;
mod effects;
mod event_batch;
mod requests;
pub(super) use requests::terminal_scroll_enrichment_should_request;

#[cfg(test)]
mod tests;
