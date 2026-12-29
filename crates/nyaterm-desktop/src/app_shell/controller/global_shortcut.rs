use super::DesktopController;
use crate::features::shell::tray::show_window;
use crate::platform::global_shortcut::{self, GlobalShortcutError, Registration};
use crate::platform::privacy_lock::{self, WindowConcealment};
use futures::StreamExt as _;
use gpui::{Context, Task};
use nyaterm_core::{OpenWorkspaceRequest, WorkspaceId};
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct QuakeMode {
    configured: String,
    active: Option<Registration>,
    error: Option<GlobalShortcutError>,
    loading: Option<Task<()>>,
    pub(super) hidden: HashMap<WorkspaceId, WindowConcealment>,
    #[cfg(target_os = "linux")]
    pub(super) withdrawal: Option<Task<()>>,
}

impl QuakeMode {
    /// Reveal in window order, with the most recent workspace taking focus.
    /// A failed reveal stays in the set so a later press can retry it.
    fn restore(
        &mut self,
        order: &[WorkspaceId],
        recent: Option<WorkspaceId>,
        mut reveal: impl FnMut(WorkspaceId, WindowConcealment) -> bool,
    ) -> Option<WorkspaceId> {
        let mut last = None;
        let mut restored_recent = None;
        for &id in order {
            let Some(state) = self.hidden.get(&id) else {
                continue;
            };
            if reveal(id, state.clone()) {
                self.hidden.remove(&id);
                last = Some(id);
                if Some(id) == recent {
                    restored_recent = Some(id);
                }
            }
        }
        restored_recent.or(last)
    }
}

/// A press summons unless Quake is holding windows it hid itself while
/// something is still on screen. Reading "no record" as "ready to hide" loops
/// forever against a window another owner took off screen (close to tray,
/// minimize): it leaves no `WindowConcealment`, and hiding an already hidden
/// window is refused.
fn quake_press_summons(hidden: usize, any_on_screen: bool) -> bool {
    hidden > 0 || !any_on_screen
}

/// Summon order: the most recent workspace first, then window order, deduped.
fn summon_candidates(recent: Option<WorkspaceId>, order: &[WorkspaceId]) -> Vec<WorkspaceId> {
    let mut candidates = Vec::with_capacity(order.len() + 1);
    for id in recent.into_iter().chain(order.iter().copied()) {
        if !candidates.contains(&id) {
            candidates.push(id);
        }
    }
    candidates
}

impl DesktopController {
    pub(super) fn start_quake_shortcut_runtime(&self, cx: &mut Context<Self>) {
        let (sender, mut events) = global_shortcut::event_channel();
        cx.on_release(move |_, _| drop(sender)).detach();
        cx.spawn(async move |this, cx| {
            while let Some(id) = events.next().await {
                if this
                    .update(cx, |controller, cx| {
                        if controller
                            .quake
                            .active
                            .as_ref()
                            .is_some_and(|key| key.id() == id)
                        {
                            controller.toggle_quake_mode(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
    }

    pub(crate) fn quake_shortcut_status(&self) -> Result<Option<&str>, GlobalShortcutError> {
        if let Some(error) = self.quake.error {
            return Err(error);
        }
        Ok(self.quake.active.as_ref().map(|r| r.value.as_str()))
    }

    pub(super) fn sync_quake_shortcut(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &self.process_state else {
            return;
        };
        let value = state.read(cx).snapshot().settings.quake_mode_hotkey.trim();
        if value == self.quake.configured {
            return;
        }
        self.quake.configured = value.to_owned();
        self.quake.loading = None;
        self.quake.error = None;
        if value.is_empty() {
            self.commit_quake_shortcut(None, cx);
            return;
        }
        if self
            .quake
            .active
            .as_ref()
            .is_some_and(|key| key.value == value)
        {
            return;
        }
        let task = global_shortcut::reserve(value.to_owned(), cx);
        self.quake.loading = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |controller, cx| {
                match result {
                    Ok(key) => controller.quake.active = Some(key),
                    Err(error) => {
                        controller.quake.error = Some(error);
                        if let Some((_, app)) = controller.tray_apps(cx).first() {
                            app.update(cx, |app, cx| app.report_quake_error(error, cx));
                        }
                    }
                }
                cx.refresh_windows();
            });
        }));
    }

    pub(crate) fn commit_quake_shortcut(
        &mut self,
        key: Option<Registration>,
        cx: &mut Context<Self>,
    ) {
        self.quake.loading = None;
        self.quake.configured = key
            .as_ref()
            .map(|key| key.value.clone())
            .unwrap_or_default();
        self.quake.active = key;
        self.quake.error = None;
        #[cfg(target_os = "linux")]
        {
            self.quake.withdrawal = None;
        }
        self.restore_if_quake_disabled(cx);
        cx.refresh_windows();
    }

    pub(super) fn restore_if_quake_disabled(&mut self, cx: &mut Context<Self>) {
        if self.quake.active.is_none() && !self.screen_locked && !self.quake.hidden.is_empty() {
            self.restore_quake_windows(cx);
        }
    }

    fn toggle_quake_mode(&mut self, cx: &mut Context<Self>) {
        if self.process_quitting || !self.closing_workspaces.is_empty() {
            return;
        }
        if self.screen_locked || self.privacy_lock.engaged() {
            if let Some(host) = self.privacy_lock.lock_window() {
                let _ = host.update(cx, |_, window, cx| {
                    show_window(window, cx);
                });
            }
            return;
        }
        if self.windows.is_empty() {
            if let Err(error) = self.open_workspace(OpenWorkspaceRequest::default(), cx) {
                tracing::warn!(%error, "could not open a workspace for Quake Mode");
            }
            return;
        }
        if quake_press_summons(self.quake.hidden.len(), self.any_workspace_on_screen(cx)) {
            self.restore_quake_windows(cx);
            return;
        }
        #[cfg(target_os = "linux")]
        self.withdraw_quake_windows(cx);
        #[cfg(not(target_os = "linux"))]
        for (&id, entry) in &self.windows {
            if let Ok(hidden @ WindowConcealment::Hidden(_)) = entry
                .handle
                .update(cx, |_, window, _| privacy_lock::conceal(window))
            {
                self.quake.hidden.insert(id, hidden);
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn withdraw_quake_windows(&mut self, cx: &mut Context<Self>) {
        use crate::platform::linux;
        // A second press before the server answers cancels the pending hide.
        if self.quake.withdrawal.take().is_some() {
            return;
        }
        let windows: HashMap<_, _> = self
            .windows
            .iter()
            .filter_map(|(&workspace, entry)| {
                let id = entry
                    .handle
                    .update(cx, |_, window, _| linux::x11_window_id(window))
                    .ok()??;
                Some((id, workspace))
            })
            .collect();
        let ids = windows.keys().copied().collect();
        let task = cx
            .background_executor()
            .spawn(async move { linux::prepare_withdrawals(ids) });
        self.quake.withdrawal = Some(cx.spawn(async move |this, cx| {
            let saved = task.await.unwrap_or_default();
            let _ = this.update(cx, |controller, cx| {
                controller.quake.withdrawal = None;
                if controller.screen_locked || controller.process_quitting {
                    return;
                }
                for (id, state) in saved {
                    let workspace = windows[&id];
                    if controller.closing_workspaces.contains(&workspace)
                        || controller.tray_hidden_workspaces.contains(&workspace)
                    {
                        continue;
                    }
                    let Some(entry) = controller.windows.get(&workspace) else {
                        continue;
                    };
                    if let Ok(hidden @ WindowConcealment::Hidden(_)) = entry
                        .handle
                        .update(cx, |_, window, _| linux::withdraw(window, id, state))
                    {
                        controller.quake.hidden.insert(workspace, hidden);
                    }
                }
            });
        }));
    }

    fn restore_quake_windows(&mut self, cx: &mut Context<Self>) {
        let recorded = self.quake.restore(
            &self.device_windows.window_order,
            self.most_recent_workspace_id,
            |id, hidden| {
                self.windows.get(&id).is_some_and(|entry| {
                    entry
                        .handle
                        .update(cx, |_, window, _| privacy_lock::reveal(window, hidden))
                        .unwrap_or(false)
                })
            },
        );
        // Nothing was recorded, so the window left the screen through another
        // owner (close to tray, minimize). Summon it through the path that does
        // not depend on Quake's own bookkeeping.
        let target = match recorded {
            Some(id) => Some(id),
            None if self.quake.hidden.is_empty() => self.offscreen_workspace_to_show(cx),
            None => None,
        };
        if let Some(entry) = target.and_then(|id| self.windows.get(&id)) {
            let _ = entry
                .handle
                .update(cx, |_, window, cx| show_window(window, cx));
        }
    }

    /// Whether any live workspace window is really on screen. The Quake record
    /// cannot answer this: close-to-tray and minimize move a window off screen
    /// without leaving a `WindowConcealment` to reveal later.
    fn any_workspace_on_screen(&self, cx: &mut Context<Self>) -> bool {
        self.windows
            .keys()
            .any(|id| self.is_live_workspace(id) && self.window_is_on_screen(id, cx) == Some(true))
    }

    /// The most recent live window that is currently off screen, preferred in
    /// window order so a summon matches what the tray would have shown.
    fn offscreen_workspace_to_show(&self, cx: &mut Context<Self>) -> Option<WorkspaceId> {
        summon_candidates(
            self.most_recent_workspace_id,
            &self.device_windows.window_order,
        )
        .into_iter()
        .find(|id| self.is_live_workspace(id) && self.window_is_on_screen(id, cx) == Some(false))
    }

    /// `Some(false)` is the only state worth summoning; `None` means the window
    /// is gone and there is nothing to bring back.
    fn window_is_on_screen(&self, id: &WorkspaceId, cx: &mut Context<Self>) -> Option<bool> {
        self.windows
            .get(id)?
            .handle
            .update(cx, |_, window, _| privacy_lock::is_on_screen(window))
            .ok()
    }

    fn is_live_workspace(&self, id: &WorkspaceId) -> bool {
        self.windows.contains_key(id) && !self.closing_workspaces.contains(id)
    }

    // The lock host may have been borrowed from the hidden set. Put it back
    // before the privacy shield permits workspace content to paint again.
    pub(super) fn hide_quake_lock_host(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.privacy_lock.lock_window() else {
            return;
        };
        if self
            .quake
            .hidden
            .keys()
            .any(|id| self.windows.get(id).is_some_and(|w| w.handle == host))
        {
            let _ = host.update(cx, |_, window, _| {
                #[cfg(target_os = "linux")]
                crate::platform::linux::hide_to_tray(window);
                #[cfg(not(target_os = "linux"))]
                privacy_lock::conceal(window);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{QuakeMode, quake_press_summons, summon_candidates};
    use crate::platform::privacy_lock::WindowConcealment;
    use nyaterm_core::WorkspaceId;

    #[test]
    fn quake_mode_restores_only_its_windows_and_focuses_the_most_recent() {
        let [first, tray, last, closed] = std::array::from_fn(|_| WorkspaceId::new());
        let order = [first, tray, last];
        for (recent, expected) in [(first, first), (tray, last), (closed, last)] {
            let mut quake = QuakeMode::default();
            for id in [first, last] {
                quake.hidden.insert(id, WindowConcealment::Unsupported);
            }
            let mut shown = Vec::new();
            let target = quake.restore(&order, Some(recent), |id, _| {
                shown.push(id);
                true
            });
            assert_eq!(shown, [first, last]);
            assert_eq!(target, Some(expected));
            assert!(quake.hidden.is_empty());
        }
    }

    #[test]
    fn quake_press_summons_a_window_hidden_by_the_tray() {
        // Close to tray hides the window without a Quake record, so "no record"
        // must never be read as "on screen and ready to hide".
        assert!(quake_press_summons(0, false));
        // A press with a record always brings the hidden windows back, whatever
        // the platform visibility probe reports.
        assert!(quake_press_summons(2, false));
        assert!(quake_press_summons(2, true));
        // Visible with no record: the only state a press hides from.
        assert!(!quake_press_summons(0, true));
    }

    #[test]
    fn summon_prefers_the_most_recent_workspace_then_window_order() {
        let [first, second, third, recent, gone] = std::array::from_fn(|_| WorkspaceId::new());
        let order = [first, second, third];
        assert_eq!(
            summon_candidates(Some(second), &order),
            [second, first, third]
        );
        // A recent workspace that already left the window order is not repeated.
        assert_eq!(
            summon_candidates(Some(third), &order),
            [third, first, second]
        );
        assert_eq!(
            summon_candidates(Some(gone), &order),
            [gone, first, second, third]
        );
        assert_eq!(summon_candidates(None, &order), order);
        assert_eq!(summon_candidates(Some(recent), &[]), [recent]);
    }
}
