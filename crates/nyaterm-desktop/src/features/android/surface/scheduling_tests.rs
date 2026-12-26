use gpui::{AppContext as _, Entity, Render, TestAppContext, VisualTestContext, WindowVisibility};
use nyaterm_android::ipc::{Control, Frame};
use nyaterm_android::screen::test_support::ScreenPeer;

use crate::features::NyaTermApp;
use crate::features::android::ScreenState;
use crate::features::android::surface::AndroidSurface;
use crate::features::test_support::app_with_visible_android_session;
use crate::test_support::{TestAppCleanup, TestConfigDir};

fn frame(sequence: u64, binding_generation: u64) -> Frame {
    Frame {
        sequence,
        binding_generation,
        generation: 1,
        pts: 0,
        capture_width: 2,
        capture_height: 2,
        width: 2,
        height: 2,
        stride: 8,
        format: Default::default(),
        color: Default::default(),
        pixels: vec![0; 16],
    }
}

struct ReadsApp(Entity<NyaTermApp>);
impl Render for ReadsApp {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        cx: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        let _ = self.0.read(cx).android.screens.len();
        gpui::div()
    }
}

#[test]
fn receive_schedules_before_render_and_hidden_owner_releases_credit_without_drawing() {
    let root = TestConfigDir::new("nyaterm-android-frame-scheduling");
    let mut cx = TestAppContext::single();
    let _cleanup = TestAppCleanup::new(&cx);
    cx.update(nyaterm_ui::init_components);
    let app = app_with_visible_android_session(&mut cx, root.path(), "screen", "/sdcard/");
    let (handle, peer) = ScreenPeer::new();
    let generation = app.update(&mut cx, |app, cx| {
        let generation = app
            .android_config_for_session("screen")
            .unwrap()
            .generation();
        let mut screen = ScreenState::new(cx.focus_handle(), 1, Default::default());
        screen.handle = Some(handle);
        app.android.screens.insert("screen".into(), screen);
        generation
    });
    let surface = cx.new(|cx| AndroidSurface::new(app.downgrade(), "screen".into(), cx));
    app.update(&mut cx, |app, _| {
        app.android
            .surfaces
            .insert("screen".into(), surface.clone());
    });
    let surface_clone = surface.clone();
    let owner = cx.add_window(move |window, cx| nyaterm_ui::nya_root(surface_clone, window, cx));
    VisualTestContext::from_window(owner.into(), &cx).update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    peer.controls();

    // Rebind the app's implicit window by drawing a child. Frame scheduling must
    // still use the surface's explicitly recorded owner.
    let child_app = app.clone();
    let child = cx.add_window(move |window, cx| {
        let view = cx.new(|_| ReadsApp(child_app));
        nyaterm_ui::nya_root(view, window, cx)
    });
    VisualTestContext::from_window(child.into(), &cx).update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    peer.frame(frame(1, generation));
    cx.run_until_parked();
    surface.read_with(&cx, |surface, _| {
        assert_eq!(surface.owner_window, Some(owner.into()));
        assert!(
            surface.presentation.pending.is_some(),
            "receive task must schedule without a render"
        );
    });
    assert!(
        !peer
            .controls()
            .iter()
            .any(|c| matches!(c, Control::FrameAck { .. }))
    );

    cx.platform()
        .window(owner.into())
        .expect("owner window")
        .simulate_visibility_change(WindowVisibility::Hidden);
    cx.run_until_parked();
    app.read_with(&cx, |app, _| {
        let screen = &app.android.screens["screen"];
        assert!(!screen.visible);
        assert!(screen.frame.is_none());
    });
    surface.read_with(&cx, |surface, _| {
        assert!(surface.presentation.pending.is_none())
    });
    let commands = peer.controls();
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Control::FrameAck { sequence: 1 }))
    );
    assert!(
        commands
            .iter()
            .any(|c| matches!(c, Control::Presentation { visible: false }))
    );

    peer.frame(frame(2, generation));
    cx.run_until_parked();
    assert!(
        peer.controls()
            .iter()
            .any(|c| matches!(c, Control::FrameAck { sequence: 2 }))
    );
    // A replacement handle can arrive while the owner is hidden and will not
    // render. Its wake binding and frame ACK must still become live.
    let (replacement, peer) = ScreenPeer::new();
    app.update(&mut cx, |app, cx| {
        let screen = app.android.screens.get_mut("screen").unwrap();
        screen.attempt += 1;
        screen.handle = Some(replacement);
        cx.notify();
    });
    cx.run_until_parked();
    peer.frame(frame(3, generation));
    cx.run_until_parked();
    assert!(
        peer.controls()
            .iter()
            .any(|c| matches!(c, Control::FrameAck { sequence: 3 }))
    );
    surface.read_with(&cx, |surface, _| {
        assert_eq!(surface.bound_attempt, Some(2));
        assert!(surface.presentation.pending.is_none());
    });
    cx.platform()
        .window(owner.into())
        .expect("owner window")
        .simulate_visibility_change(WindowVisibility::Visible);
    cx.run_until_parked();
    peer.frame(frame(4, generation));
    cx.run_until_parked();
    surface.read_with(&cx, |surface, _| {
        assert!(surface.presentation.pending.is_some())
    });
    peer.event(Control::Fatal {
        code: "FixtureFailure".into(),
    });
    cx.run_until_parked();
    surface.read_with(&cx, |surface, _| {
        assert!(surface.presentation.pending.is_none())
    });
    assert!(
        peer.controls()
            .iter()
            .any(|c| matches!(c, Control::FrameAck { sequence: 4 }))
    );
}
