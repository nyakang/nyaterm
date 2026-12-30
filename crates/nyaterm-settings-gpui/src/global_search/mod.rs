pub mod catalog;
pub mod results;

pub use catalog::{
    DEFINITIONS, Definition, SearchEntry, SettingsItemId, ShortcutSearchDescriptor, TABS,
    build_index, fallback_chain, find,
};
pub use results::{
    GlobalSearchControlCallbacks, GlobalSearchResultsCallbacks, render_global_search_control,
    render_global_search_results,
};
