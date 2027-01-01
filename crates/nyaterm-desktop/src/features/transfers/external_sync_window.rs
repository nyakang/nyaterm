use crate::features::local_form::FormAppearance;
use gpui::{AnyElement, WeakEntity};
use nyaterm_file_browser_gpui::external_sync::{Decision, prompt};
use nyaterm_i18n::t;

use std::rc::Rc;

use gpui::{
    App, AppContext, Context, Entity, FocusHandle, IntoElement, Render, Subscription, Window, div,
    prelude::*, px, rgb,
};
use nyaterm_ui::{NyaWindowHandle, activate_child_window, nya_root};

use crate::features::{
    NyaTermApp,
    view_widgets::{
        ChildWindowChrome, ChildWindowCloseHandler, ChildWindowSpec, child_window_header,
        child_window_options, child_window_root, focus_child_window_shell_if_idle,
    },
};

#[derive(PartialEq)]
struct PromptSnapshot {
    appearance: FormAppearance,
    path: String,
    conflict: bool,
}

impl PromptSnapshot {
    fn read(app: &NyaTermApp, id: &str) -> Option<Self> {
        let state = app.transfer.external_sync_prompt(id)?;
        Some(Self {
            appearance: FormAppearance::from_app(app),
            path: state.remote_path.clone(),
            conflict: app
                .transfer
                .external_edit_target(&state.job_id)
                .is_some_and(|target| target.has_conflict()),
        })
    }
}

pub(super) struct TransferExternalSyncWindow {
    snapshot: PromptSnapshot,
    focus: FocusHandle,
    app: WeakEntity<NyaTermApp>,
    prompt_id: String,
    shell_focus: FocusHandle,
    chrome: ChildWindowChrome,
    _owner_release: Subscription,
}

fn resolve_prompt(
    owner: &WeakEntity<NyaTermApp>,
    id: &str,
    origin: Option<gpui::AnyWindowHandle>,
    decision: Decision,
    cx: &mut App,
) -> bool {
    owner
        .update(cx, |app, cx| {
            if !app.transfer.external_sync_origin_matches(id, origin) {
                return true;
            }
            match decision {
                Decision::Ignore => app.ignore_external_editor_sync_prompt(id, cx),
                Decision::AlwaysUpload | Decision::UploadOnce => {
                    app.upload_external_editor_sync_prompt(
                        id,
                        decision == Decision::AlwaysUpload,
                        cx,
                    );
                }
            }
            // Busy privilege transitions leave the prompt actionable.
            app.transfer.external_sync_prompt(id).is_none()
        })
        .unwrap_or(true)
}

impl Render for TransferExternalSyncWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.snapshot.appearance.palette;
        let font = self.snapshot.appearance.font.clone();
        let font_size = self.snapshot.appearance.size;
        let title = t!("fileExplorer.fileModified").to_string();
        let owner = self.app.clone();
        let id = self.prompt_id.clone();
        let content = prompt(
            palette,
            &self.focus,
            &self.snapshot.path,
            self.snapshot.conflict,
            None,
            move |decision, window, cx| {
                if resolve_prompt(&owner, &id, Some(window.window_handle()), decision, cx) {
                    window.remove_window();
                }
            },
        );
        window.set_window_title(&title);
        let close_app = self.app.clone();
        let close_prompt_id = self.prompt_id.clone();
        let on_close: ChildWindowCloseHandler =
            Rc::new(move |window: &mut Window, cx: &mut App| {
                resolve_prompt(
                    &close_app,
                    &close_prompt_id,
                    Some(window.window_handle()),
                    Decision::Ignore,
                    cx,
                );
                window.remove_window();
            });
        let header_close = on_close.clone();
        focus_child_window_shell_if_idle(&self.shell_focus, window, cx);

        child_window_root(&self.shell_focus, true, on_close)
            .bg(rgb(palette.bg))
            .text_color(rgb(palette.text))
            .font(font)
            .text_size(px(font_size))
            .child(child_window_header(
                palette,
                title,
                Some("icons/sync.svg"),
                self.chrome,
                window,
                cx,
                move |_, window, cx| header_close(window, cx),
            ))
            .child(div().flex_1().min_h_0().overflow_hidden().child(content))
            .into_any_element()
    }
}

impl NyaTermApp {
    pub(in crate::features) fn transfer_external_sync_prompt_overlay(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some((id, state)) = self.active_external_editor_sync_prompt() else {
            return div().into_any_element();
        };
        let owner = cx.weak_entity();
        let palette = self.theme_palette();
        let conflict = self
            .transfer
            .external_edit_target(&state.job_id)
            .is_some_and(|target| target.has_conflict());
        let id = gpui::SharedString::from(id.to_owned());
        prompt(
            palette,
            self.transfer.external_sync_focus(),
            &state.remote_path,
            conflict,
            Some(self.shell_surface_color(palette.bg)),
            move |decision, _, cx| {
                resolve_prompt(&owner, &id, None, decision, cx);
            },
        )
    }

    pub(in crate::features) fn open_transfer_external_sync_window(
        &mut self,
        prompt_id: String,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(handle) = self.transfer.external_sync_window(&prompt_id) {
            // The same watcher can report a later conflict while its prompt is open.
            refresh_prompt(self, &prompt_id, cx);
            let slot_prompt_id = prompt_id.clone();
            activate_child_window(
                &cx.entity(),
                handle,
                move |app: &mut NyaTermApp| app.transfer.external_sync_window_slot(&slot_prompt_id),
                cx,
            );
            return true;
        }
        if !self.transfer.begin_external_sync_window_open(&prompt_id) {
            return false;
        }
        cx.notify();
        let app = cx.entity();
        cx.defer(move |cx| {
            let should_open = app
                .read(cx)
                .transfer
                .external_sync_window_open_is_pending(&prompt_id);
            if should_open {
                open_transfer_external_sync_window_now_from_app(app, prompt_id, cx);
            }
        });
        true
    }
}

fn open_transfer_external_sync_window_now_from_app(
    app: Entity<NyaTermApp>,
    prompt_id: String,
    cx: &mut App,
) {
    if let Some(handle) = app.read(cx).transfer.external_sync_window(&prompt_id) {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        app.update(cx, |app, cx| {
            app.transfer
                .finish_external_sync_window_open(prompt_id.clone(), handle);
            cx.notify();
        });
        return;
    }
    let Some(snapshot) = PromptSnapshot::read(app.read(cx), &prompt_id) else {
        app.update(cx, |app, cx| {
            app.transfer.clear_external_sync_window_tracking(&prompt_id);
            cx.notify();
        });
        return;
    };

    let title = t!("fileExplorer.fileModified").to_string();
    // Always on top: this fires while the user is in an external editor, and a
    // prompt they cannot see is a prompt that never gets answered. The pre-GPUI
    // implementation set `alwaysOnTop` for exactly these windows and nothing else.
    let spec = ChildWindowSpec::topmost_prompt(title, 440., 240.);
    let chrome = spec.chrome();
    let parent = app.read(cx).shell.main_window();
    let options = child_window_options(&spec, parent, cx);
    let close_app = app.downgrade();
    let close_prompt_id = prompt_id.clone();
    let view_app = app.clone();
    let view_prompt_id = prompt_id.clone();
    let result: anyhow::Result<NyaWindowHandle> =
        cx.open_window_sync(options, move |window, cx| {
            if let Some(parent) = parent {
                nyaterm_ui::sizing::inherit_window_metrics(parent.into(), window, cx);
            }
            window.on_window_should_close(cx, move |window, cx| {
                resolve_prompt(
                    &close_app,
                    &close_prompt_id,
                    Some(window.window_handle()),
                    Decision::Ignore,
                    cx,
                )
            });
            let prompt_focus = cx.focus_handle();
            window.focus(&prompt_focus, cx);
            let view = cx.new(|cx| TransferExternalSyncWindow {
                app: view_app.downgrade(),
                prompt_id: view_prompt_id.clone(),
                snapshot,
                focus: prompt_focus,
                shell_focus: cx.focus_handle(),
                chrome,
                _owner_release: cx.observe_release_in(&view_app, window, |_, _, window, _| {
                    window.remove_window()
                }),
            });
            view_app.update(cx, |app, _| {
                app.transfer
                    .mount_external_sync_view(&view_prompt_id, view.downgrade())
            });
            cx.new(|cx| nya_root(view, window, cx))
        });

    app.update(cx, |app, cx| match result {
        Ok(handle) => {
            app.transfer
                .finish_external_sync_window_open(prompt_id.clone(), handle);
            cx.notify();
        }
        Err(error) => {
            app.transfer.clear_external_sync_window_tracking(&prompt_id);
            app.shell
                .set_status(format!("failed to open auto-upload window: {error}"));
            cx.notify();
        }
    });
}

fn refresh_prompt(app: &NyaTermApp, id: &str, cx: &mut App) {
    if let Some(view) = app.transfer.external_sync_view(id)
        && let Some(snapshot) = PromptSnapshot::read(app, id)
        && view.read(cx).snapshot != snapshot
    {
        view.update(cx, |view, cx| {
            view.snapshot = snapshot;
            cx.notify();
        });
    }
}

impl NyaTermApp {
    pub(in crate::features) fn refresh_external_sync_windows(&self, cx: &mut App) {
        for (id, _) in self.transfer.external_sync_windows() {
            refresh_prompt(self, id, cx);
        }
    }
}

impl super::state::TransferFeatureState {
    pub(in crate::features) fn close_external_sync_for_session(
        &mut self,
        session_id: &str,
        cx: &mut App,
    ) {
        for (id, handle) in self.external_sync_windows() {
            if self
                .external_sync_prompt(id)
                .and_then(|prompt| prompt.session_id.as_deref())
                == Some(session_id)
            {
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                });
            }
        }
        self.clear_external_sync_for_session(session_id);
    }
}
