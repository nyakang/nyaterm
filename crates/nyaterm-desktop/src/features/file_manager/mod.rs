mod browse_runtime;
mod completion;
mod inputs;
mod layout;
mod navigation_runtime;
mod operations;
mod pane;
pub(in crate::features) mod properties;
mod runtime;
mod state;
mod tabs;
mod view;
mod workspace;

#[allow(unused_imports)]
pub(in crate::features) use pane::{PaneEndpoint, PaneId};
#[allow(unused_imports)]
pub(in crate::features) use state::FileManagerFeatureState;
#[allow(unused_imports)]
pub(in crate::features) use workspace::{FileManagerSeed, FileManagerWorkspace};
