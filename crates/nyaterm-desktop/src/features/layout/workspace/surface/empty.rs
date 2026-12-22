use rust_i18n::t;

use crate::features::view_widgets::connection_failure::FailedConnectionTarget;
use gpui::{Context, IntoElement, SharedString, div, prelude::*, px, rgb};

use crate::features::NyaTermApp;
use crate::features::view_widgets::{connection_spinner, empty_workspace_action};
use crate::models::NavItem;
use nyaterm_ui::icons::NyaAnimatedLogoMark;

impl NyaTermApp {
    pub(in crate::features) fn workbench_workspace_state(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        // Match Tauri EmptyWorkspaceState: large faded logo + label|shortcut rows.
        let temporary_ssh = self.display_shortcut_for("tab.temporarySshLink", "Ctrl+Alt+N");
        let open_chat = self.display_shortcut_for("view.openChat", "Ctrl+Alt+I");
        let show_commands = self.display_shortcut_for("view.showAllCommands", "Ctrl+Shift+P");
        let switch_terminal = self.display_shortcut_for("tab.quickSwitch", "Ctrl+Shift+S");
        let temporary_ssh_label = t!("temporarySsh.title");
        let open_chat_label = t!("app.openChat");
        let show_commands_label = t!("app.showAllCommands");
        let switch_terminal_label = t!("app.switchTerminal");

        let palette = self.theme_palette();
        let terminal_palette = self.terminal_theme_palette();
        let mascot_playback = self
            .start_workspace
            .mascot_playback(cx.background_executor().now(), cx.reduce_motion());
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .items_center()
            .justify_center()
            .px_6()
            .child(
                div()
                    .w(px(544.))
                    .max_w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .when(!self.wallpaper_enabled(), |this| {
                        this.child(
                            div().mb_9().child(
                                NyaAnimatedLogoMark::new(
                                    "empty-workspace-logo",
                                    terminal_palette,
                                    256.,
                                    0.13,
                                    mascot_playback,
                                )
                                .debug_selector("empty-workspace-logo")
                                .on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.trigger_startup_mascot_animation(cx);
                                    },
                                )),
                            ),
                        )
                    })
                    .child(
                        // Tauri EmptyWorkspaceState: grid w-fit max-w-[30rem] gap-x-4 gap-y-3
                        div()
                            .w(px(480.))
                            .max_w_full()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .child(empty_workspace_action(
                                palette,
                                temporary_ssh_label,
                                temporary_ssh,
                                cx.listener(|this, _, window, cx| {
                                    this.ensure_panel_open(NavItem::Connections, cx);
                                    this.open_temporary_ssh_link_dialog(window, cx);
                                }),
                            ))
                            .child(empty_workspace_action(
                                palette,
                                open_chat_label,
                                open_chat,
                                cx.listener(|this, _, window, cx| {
                                    this.ensure_panel_open(NavItem::AiAssistant, cx);
                                    window.focus(this.ai.chat_focus(), cx);
                                    this.ai.set_panel_status("AI assistant focused");
                                    cx.notify();
                                }),
                            ))
                            .child(
                                empty_workspace_action(
                                    palette,
                                    show_commands_label,
                                    show_commands,
                                    cx.listener(|this, _, window, cx| {
                                        this.open_quick_commands_panel(window, cx);
                                    }),
                                )
                                .debug_selector(|| "empty-workspace-quick-commands".to_string()),
                            )
                            .child(empty_workspace_action(
                                palette,
                                switch_terminal_label,
                                switch_terminal,
                                cx.listener(|this, _, window, cx| {
                                    this.open_quick_switch(window, cx);
                                }),
                            )),
                    ),
            )
    }

    pub(in crate::features) fn pending_workspace_state(&self) -> impl IntoElement {
        let palette = self.theme_palette();
        let name = self
            .session
            .start_pending_display_name()
            .unwrap_or_else(|| t!("terminal.connecting").to_string());

        div()
            .debug_selector(|| "pending-workspace-state".into())
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_3()
            .bg(self.shell_terminal_surface_color(self.theme_palette().ui_terminal_bg))
            .child(connection_spinner(
                SharedString::from("pending-workspace-spinner"),
                rgb(palette.primary).into(),
                24.,
            ))
            .child(
                div()
                    .debug_selector(|| "pending-workspace-name".into())
                    .max_w(px(320.))
                    .px_4()
                    .text_center()
                    .text_size(nyaterm_ui::typography::UI_CAPTION_REMS)
                    .text_color(rgb(palette.text_dimmed))
                    .child(name),
            )
    }

    pub(in crate::features) fn failed_workspace_state(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let request_id = self.session.active_failed_request_id().map(str::to_string);
        let cancelled = request_id
            .as_deref()
            .is_some_and(|id| self.session.start_request_cancelled(id));
        let error = self
            .session
            .start_active_failed()
            .map(|failed| failed.error.clone())
            .or_else(|| self.shell.last_connect_failure_error().map(str::to_string))
            .unwrap_or_default();
        self.connection_failure_state(
            request_id.map(FailedConnectionTarget::Start),
            error,
            cancelled,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use gpui::{
        AppContext as _, Context, Entity, IntoElement, Modifiers, Render, TestAppContext, Window,
        div, prelude::*, px,
    };
    use nyaterm_core::{AppRuntime, RuntimeMode};
    use nyaterm_store::FlushBarrier;
    use nyaterm_ui::icons::CatMascotPlayback;
    use nyaterm_ui::nya_root;

    use crate::entities::{OverlayStore, StartupRestoreStore, UiStoreHandles};
    use crate::features::NyaTermApp;
    use crate::test_support::{TestAppCleanup, TestConfigDir};

    struct WorkbenchEmptyFixture {
        app: Entity<NyaTermApp>,
    }

    impl Render for WorkbenchEmptyFixture {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let body = self
                .app
                .update(cx, |app, cx| app.workbench_workspace_state(cx));
            div().w(px(900.)).h(px(700.)).flex().flex_col().child(body)
        }
    }

    #[test]
    fn clicking_empty_workspace_logo_plays_non_repeating_mascot_animations_and_respects_reduced_motion()
     {
        let root = TestConfigDir::new("nyaterm-empty-workspace-mascot");
        let mut cx = TestAppContext::single();
        let _cleanup = TestAppCleanup::new(&cx);
        let runtime = AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.path().to_path_buf(),
            root.path().join("config"),
            root.path().join("logs"),
            root.path().join("cache"),
            None,
        );
        let stores = UiStoreHandles {
            startup_restore: cx.new(|_| StartupRestoreStore::default()),
            overlays: cx.new(|_| OverlayStore::default()),
        };
        let app = cx.new(|cx| NyaTermApp::new(runtime, stores, cx));
        let store = app.read_with(&cx, |app, _| app.store_blocking_client());
        store
            .request(0, FlushBarrier)
            .expect("store barrier")
            .outcome
            .expect("store initialized");

        app.update(&mut cx, |app, cx| {
            app.sync_component_theme(cx);
            let now = cx.background_executor().now();
            app.start_workspace.reseed_mascot_for_test(2026, now);
        });

        let fixture = cx.new(|_| WorkbenchEmptyFixture { app: app.clone() });
        let (_, cx) = cx.add_window_view(move |window, cx| nya_root(fixture, window, cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let logo_bounds = cx
            .debug_bounds("empty-workspace-logo")
            .expect("mounted empty-workspace-logo");

        // Initial render is static at generation 0.
        app.read_with(cx, |app, cx| {
            assert_eq!(app.start_workspace.mascot_generation(), 0);
            assert_eq!(
                app.start_workspace
                    .mascot_playback(cx.background_executor().now(), false),
                CatMascotPlayback::Static
            );
        });

        // First click triggers random mascot animation #1.
        cx.simulate_click(logo_bounds.center(), Modifiers::default());
        cx.run_until_parked();
        let first_anim = app.read_with(cx, |app, cx| {
            assert_eq!(app.start_workspace.mascot_generation(), 1);
            match app
                .start_workspace
                .mascot_playback(cx.background_executor().now(), false)
            {
                CatMascotPlayback::Animate {
                    generation: 1,
                    animation,
                } => animation,
                other => panic!("expected active mascot animation #1, got {other:?}"),
            }
        });

        // Mid-animation click is ignored while drawing frames smoothly.
        cx.executor().advance_clock(Duration::from_millis(120));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(logo_bounds.center(), Modifiers::default());
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(app.start_workspace.mascot_generation(), 1);
        });

        // After completion, playback settles back to Static and the next click picks a distinct kind.
        cx.executor().advance_clock(first_anim.duration());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        app.read_with(cx, |app, cx| {
            assert_eq!(
                app.start_workspace
                    .mascot_playback(cx.background_executor().now(), false),
                CatMascotPlayback::Static
            );
        });

        cx.simulate_click(logo_bounds.center(), Modifiers::default());
        cx.run_until_parked();
        let second_anim = app.read_with(cx, |app, cx| {
            assert_eq!(app.start_workspace.mascot_generation(), 2);
            match app
                .start_workspace
                .mascot_playback(cx.background_executor().now(), false)
            {
                CatMascotPlayback::Animate {
                    generation: 2,
                    animation,
                } => animation,
                other => panic!("expected active mascot animation #2, got {other:?}"),
            }
        });
        assert_ne!(second_anim.kind, first_anim.kind);

        // Advance past second animation and verify reduced-motion mode ignores clicks.
        cx.executor().advance_clock(second_anim.duration());
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            window.draw(cx).clear(cx);
        });
        cx.simulate_click(logo_bounds.center(), Modifiers::default());
        cx.run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(app.start_workspace.mascot_generation(), 2);
        });
    }
}
