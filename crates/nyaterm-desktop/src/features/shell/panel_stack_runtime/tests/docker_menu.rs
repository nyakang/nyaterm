use gpui::{
    Context, Entity, IntoElement, Modifiers, MouseButton, Render, TestAppContext, Window, div,
    prelude::*, px,
};

use crate::features::NyaTermApp;
use crate::features::test_support::app_with_visible_local_session;
use crate::models::NavItem;
use crate::test_support::{TestAppCleanup, TestConfigDir};

struct DockerHeaderFixture {
    app: Entity<NyaTermApp>,
    background_presses: usize,
}

impl Render for DockerHeaderFixture {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let actions = self.app.update(cx, |app, cx| {
            app.side_panel_header_actions(NavItem::Docker, cx)
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .w(px(320.))
                    .h(px(36.))
                    .flex_none()
                    .overflow_hidden()
                    .flex()
                    .justify_end()
                    .children(actions),
            )
            .child(
                div()
                    .id("docker-menu-test-body")
                    .size_full()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| this.background_presses += 1),
                    ),
            )
    }
}

#[test]
fn docker_header_menu_escapes_header_clip_and_receives_clicks_above_panel_body() {
    let root = TestConfigDir::new("nyaterm-docker-header-menu");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    let app = app_with_visible_local_session(&mut cx, root.path(), "docker-menu");
    app.update(&mut cx, |app, cx| {
        app.sync_component_theme(cx);
        app.remote_ops.toggle_docker_header_menu();
    });
    let fixture = cx.new(|_| DockerHeaderFixture {
        app: app.clone(),
        background_presses: 0,
    });
    let (_, ref mut cx) =
        cx.add_window_view(|window, cx| nyaterm_ui::nya_root(fixture.clone(), window, cx));
    cx.run_until_parked();
    cx.update(|window, cx| _ = window.draw(cx));

    let trigger = cx.debug_bounds("docker-header-more").unwrap();
    let action = cx.debug_bounds("docker-header-prune").unwrap();
    assert!(action.top() >= trigger.bottom());
    assert!(action.center().y > px(36.));
    assert!((action.right() - trigger.right()).abs() <= px(1.));

    cx.simulate_mouse_down(action.center(), MouseButton::Left, Modifiers::none());
    cx.read(|cx| {
        assert!(app.read(cx).remote_ops.docker_header_menu_open());
        assert_eq!(fixture.read(cx).background_presses, 0);
    });
    cx.simulate_mouse_up(action.center(), MouseButton::Left, Modifiers::none());
    cx.read(|cx| {
        assert!(!app.read(cx).remote_ops.docker_header_menu_open());
        assert_eq!(fixture.read(cx).background_presses, 0);
    });
}
