//! AppKit attention belongs to the application, not to an individual workspace.

#[derive(Default)]
pub(super) struct McpApplicationAttention {
    request: Option<isize>,
    #[cfg(all(target_os = "macos", not(test)))]
    activation: Option<(
        crate::platform::macos::ApplicationActivationObserver,
        gpui::Task<()>,
    )>,
}

impl McpApplicationAttention {
    fn reconcile(
        &mut self,
        pending: bool,
        active: bool,
        request: impl FnOnce() -> Option<isize>,
        cancel: impl FnOnce(isize),
    ) {
        if !pending || active {
            if let Some(id) = self.request.take() {
                cancel(id);
            }
        } else if self.request.is_none() {
            self.request = request();
        }
    }
}

#[cfg(all(target_os = "macos", not(test)))]
impl Drop for McpApplicationAttention {
    fn drop(&mut self) {
        if let Some(request) = self.request.take() {
            crate::platform::macos::cancel_user_attention_request(request);
        }
    }
}

#[cfg(target_os = "macos")]
impl super::DesktopController {
    pub(crate) fn refresh_mcp_application_attention(&mut self, cx: &mut gpui::Context<Self>) {
        #[cfg(not(test))]
        if self.mcp_attention.activation.is_none()
            && let Some((observer, mut events)) =
                crate::platform::macos::observe_application_activation()
        {
            use futures::StreamExt as _;
            let task = cx.spawn(async move |controller, cx| {
                while let Some(active) = events.next().await {
                    if controller
                        .update(cx, |controller, cx| {
                            // Activation cancels AppKit's request even if the app has
                            // already resigned again before this queued event is applied.
                            if active {
                                controller.mcp_attention.reconcile(
                                    false,
                                    true,
                                    || None,
                                    crate::platform::macos::cancel_user_attention_request,
                                );
                            }
                            controller.reconcile_mcp_application_attention(cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            });
            self.mcp_attention.activation = Some((observer, task));
        }
        self.reconcile_mcp_application_attention(cx);
    }

    fn reconcile_mcp_application_attention(&mut self, cx: &gpui::App) -> bool {
        let pending = !self.process_quitting
            && !self.screen_locked
            && self.windows.iter().any(|(id, entry)| {
                !self.closing_workspaces.contains(id)
                    && entry.shell.upgrade().is_some_and(|shell| {
                        shell
                            .read(cx)
                            .app
                            .as_ref()
                            .is_some_and(|app| app.read(cx).needs_mcp_approval_attention())
                    })
            });
        #[cfg(not(test))]
        self.mcp_attention.reconcile(
            pending,
            crate::platform::macos::application_is_active(),
            crate::platform::macos::request_critical_user_attention,
            crate::platform::macos::cancel_user_attention_request,
        );
        #[cfg(test)]
        self.mcp_attention
            .reconcile(pending, cx.active_window().is_some(), || Some(1), |_| {});
        pending
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::McpApplicationAttention;

    #[test]
    fn mcp_attention_resumes_after_another_workspace_activates_the_application() {
        let mut attention = McpApplicationAttention::default();
        let starts = Cell::new(0);
        let cancels = Cell::new(0);
        let start = || {
            starts.set(starts.get() + 1);
            Some(starts.get())
        };
        let cancel = |_| cancels.set(cancels.get() + 1);

        attention.reconcile(true, false, start, cancel);
        attention.reconcile(true, false, start, cancel);
        assert_eq!(starts.get(), 1);
        // A different workspace or a child window activates the application.
        attention.reconcile(true, true, start, cancel);
        assert_eq!(cancels.get(), 1);
        attention.reconcile(true, false, start, cancel);
        assert_eq!(starts.get(), 2);
        // Resolving one workspace must not stop another workspace's reminder.
        attention.reconcile(true, false, start, cancel);
        assert_eq!(cancels.get(), 1);
        attention.reconcile(false, false, start, cancel);
        attention.reconcile(false, false, start, cancel);
        assert_eq!(cancels.get(), 2);
        assert!(attention.request.is_none());
    }

    #[test]
    fn mcp_attention_does_not_cache_a_failed_request_or_request_while_active() {
        let mut attention = McpApplicationAttention::default();
        attention.reconcile(true, true, || panic!("active application"), |_| {});
        attention.reconcile(true, false, || None, |_| {});
        attention.reconcile(true, false, || Some(42), |_| {});
        assert_eq!(attention.request, Some(42));
    }
}
