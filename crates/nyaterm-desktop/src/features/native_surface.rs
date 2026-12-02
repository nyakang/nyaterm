//! Which features still need the native child-window presentation scope.
//!
//! The scope is one resource per window. While it is on, native child windows
//! are composed above the owner's GPUI scene, and an owned input popup plus a
//! low-level mouse hook stay above every other top-level window. When the last
//! participant stops needing it, the scope must be dropped: left on, the popup
//! forwards clicks to a disabled owner window and takes foreground focus back,
//! so a later modal window never receives input and the application looks
//! unresponsive.
//!
//! Both the overlay decision in `root.rs` and the scope toggle in
//! `remote_desktop/native.rs` read this one answer. A feature that hosts a
//! native child window registers here; forgetting to would let one site think
//! the scope is free while another still owns a child window.

// The scope is only toggled by Windows components; keep the shared state
// compiled elsewhere without treating its helpers as dead code.
#![cfg_attr(not(windows), allow(dead_code))]

use crate::features::NyaTermApp;

/// A feature that can require the native child-window presentation scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::features) enum NativeSurfaceOwner {
    /// RDP ActiveX child windows.
    RemoteDesktop,
    /// Embedded browser views.
    Browser,
}

impl NativeSurfaceOwner {
    const ALL: [Self; 2] = [Self::RemoteDesktop, Self::Browser];
}

/// The set of owners currently requiring the presentation scope.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::features) struct NativeSurfaceOwners {
    remote_desktop: bool,
    browser: bool,
}

impl NativeSurfaceOwners {
    pub(in crate::features) fn new() -> Self {
        Self::default()
    }

    fn slot(&mut self, owner: NativeSurfaceOwner) -> &mut bool {
        match owner {
            NativeSurfaceOwner::RemoteDesktop => &mut self.remote_desktop,
            NativeSurfaceOwner::Browser => &mut self.browser,
        }
    }

    pub(in crate::features) fn set(&mut self, owner: NativeSurfaceOwner, needed: bool) {
        *self.slot(owner) = needed;
    }

    pub(in crate::features) fn is_needed(&self, owner: NativeSurfaceOwner) -> bool {
        match owner {
            NativeSurfaceOwner::RemoteDesktop => self.remote_desktop,
            NativeSurfaceOwner::Browser => self.browser,
        }
    }

    /// Whether any owner still needs the scope.
    pub(in crate::features) fn any(&self) -> bool {
        self.count() > 0
    }

    /// Number of owners still needing the scope.
    pub(in crate::features) fn count(&self) -> usize {
        NativeSurfaceOwner::ALL
            .iter()
            .filter(|owner| self.is_needed(**owner))
            .count()
    }
}

impl NyaTermApp {
    /// Owners that currently require the native presentation scope.
    ///
    /// Computed on demand instead of cached, so no feature can leave a stale
    /// vote behind after it closes its last native surface.
    #[cfg(windows)]
    pub(in crate::features) fn native_surface_owners(&self) -> NativeSurfaceOwners {
        let mut owners = NativeSurfaceOwners::new();
        owners.set(
            NativeSurfaceOwner::RemoteDesktop,
            self.remote_desktop.native_presentation_needed(),
        );
        owners.set(
            NativeSurfaceOwner::Browser,
            self.browser.native_surface_needed(),
        );
        owners
    }

    /// Single answer for the scope toggle and for overlay placement.
    #[cfg(windows)]
    pub(in crate::features) fn native_surface_needed(&self) -> bool {
        self.native_surface_owners().any()
    }
}

#[cfg(test)]
mod tests {
    use super::{NativeSurfaceOwner, NativeSurfaceOwners};

    #[test]
    fn empty_registry_needs_no_scope() {
        let owners = NativeSurfaceOwners::new();
        assert!(!owners.any());
        assert_eq!(owners.count(), 0);
    }

    #[test]
    fn one_owner_keeps_the_scope_alive_for_all() {
        let mut owners = NativeSurfaceOwners::new();
        owners.set(NativeSurfaceOwner::RemoteDesktop, true);
        assert!(owners.any());
        assert!(owners.is_needed(NativeSurfaceOwner::RemoteDesktop));
        assert!(!owners.is_needed(NativeSurfaceOwner::Browser));
        assert_eq!(owners.count(), 1);
    }

    #[test]
    fn scope_is_released_only_after_the_last_owner_leaves() {
        let mut owners = NativeSurfaceOwners::new();
        owners.set(NativeSurfaceOwner::RemoteDesktop, true);
        owners.set(NativeSurfaceOwner::Browser, true);
        assert_eq!(owners.count(), 2);

        owners.set(NativeSurfaceOwner::RemoteDesktop, false);
        assert!(owners.any(), "browser still owns a native surface");

        owners.set(NativeSurfaceOwner::Browser, false);
        assert!(!owners.any(), "last owner must release the scope");
    }
}
