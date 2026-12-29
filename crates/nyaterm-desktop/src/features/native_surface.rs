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

// Native child windows exist only on Windows. Keep the ownership policy
// available to cross-platform tests without suppressing dead-code diagnostics.
#![cfg(any(windows, test))]

#[cfg(windows)]
use gpui::Context;

#[cfg(windows)]
use crate::features::NyaTermApp;
#[cfg(windows)]
use crate::models::WorkspaceTabId;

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

#[cfg(windows)]
impl NyaTermApp {
    /// Owners that currently require the native presentation scope.
    ///
    /// Computed on demand instead of cached, so no feature can leave a stale
    /// vote behind after it closes its last native surface.
    pub(in crate::features) fn native_surface_owners(&self) -> NativeSurfaceOwners {
        let mut owners = NativeSurfaceOwners::new();
        owners.set(
            NativeSurfaceOwner::RemoteDesktop,
            self.remote_desktop.native_presentation_needed(),
        );
        owners.set(
            NativeSurfaceOwner::Browser,
            self.browser_surfaces_displayed(),
        );
        owners
    }

    /// Browser pages that would be on screen if nothing covered them.
    ///
    /// The page's own `visible` flag cannot answer this: it is false exactly
    /// while an overlay hides the page, so reading it here would drop the scope
    /// the moment a menu needed it - the menu would fall back to the window
    /// scene, keep hiding the page, and the scope would never come back.
    #[cfg(windows)]
    fn browser_surfaces_displayed(&self) -> bool {
        let displayed = self.displayed_workspace_tabs();
        self.browser.tabs().any(|(id, tab)| {
            tab.is_displayable()
                && displayed
                    .contains(&WorkspaceTabId::Browser(id.to_string()).layout_key())
        })
    }

    /// Single answer for the scope toggle and for overlay placement.
    pub(in crate::features) fn native_surface_needed(&self) -> bool {
        self.native_surface_owners().any()
    }

    /// Keeps the title-bar menus on the surface the workspace is drawn on.
    ///
    /// With a native child covering the workspace, a menu in the window scene
    /// can only be seen by hiding that child, which blanks the whole page for a
    /// dropdown. Presented on the overlay, the menu is composed above the child
    /// and the page stays visible. The caller only turns this on once the
    /// overlay scope is actually up, so a menu can never be sent to an overlay
    /// window that does not exist.
    pub(in crate::features) fn set_title_menu_above_native(
        &mut self,
        present: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(bar) = self.shell.title_menu_bar() else {
            return;
        };
        bar.update(cx, |bar, cx| bar.set_present_above_native(present, cx));
    }

    /// Whether GPUI overlays reach the surface above native child windows.
    ///
    /// The title menu bar already tracks exactly the overlay scope: it is only
    /// marked "above native" after the scope came up, and it is cleared when the
    /// scope is dropped or failed. Dialogs ride the same scope, so a native
    /// surface only has to step aside for an overlay when this is false.
    pub(in crate::features) fn overlays_present_above_native(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        self.shell
            .title_menu_bar()
            .is_some_and(|bar| bar.read(cx).presents_above_native())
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
