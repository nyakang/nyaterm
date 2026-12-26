use crate::features::{NyaTermApp, test_support::app_with_visible_local_session};
use gpui::{
    AppContext as _, ClipboardItem, Context, Entity, IntoElement, Render, TestAppContext,
    VisualTestContext, Window, div,
};
use nyaterm_core::test_support::TestTempDir;
use nyaterm_transport::ssh_keys::PublicKeyCopyError;
use nyaterm_ui::{NyaDialogWindowExt as _, nya_root};

struct Workspace;
impl Render for Workspace {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn hosted(
    cx: &mut TestAppContext,
    root: &std::path::Path,
) -> (Entity<NyaTermApp>, VisualTestContext) {
    let app = app_with_visible_local_session(cx, root, "pkcs8-copy");
    app.update(cx, |app, cx| {
        app.sync_component_theme(cx);
        app.security.complete_unlock();
    });
    let (_, mut cx) = cx.add_window_view(|window, cx| {
        let workspace = cx.new(|_| Workspace);
        nya_root(workspace, window, cx)
    });
    cx.update(|_, cx| {
        cx.write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string("unchanged".into()),
        )
    });
    (app, cx)
}

#[gpui::test]
fn pkcs8_copy_prompt_is_masked_retries_and_copies_only_after_success(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-pkcs8-copy-prompt");
    let (app, ref mut cx) = hosted(cx, &root);
    let request = cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let request = app.security.begin_public_key_request("key".into());
            app.finish_public_key_copy(
                request,
                "key".into(),
                Ok((1, Err(PublicKeyCopyError::PassphraseRequired))),
                window,
                cx,
            );
            request
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        let _ = window.draw(cx);
        app.update(cx, |app, cx| {
            let prompt = app.security.public_key_prompt_mut().unwrap();
            assert!(prompt.input.read(cx).is_masked());
            assert!(prompt.input.read(cx).value(cx).is_empty());
            prompt.busy = true;
            app.finish_public_key_copy(
                request,
                "key".into(),
                Ok((1, Err(PublicKeyCopyError::DecryptionFailed))),
                window,
                cx,
            );
            let prompt = app.security.public_key_prompt().unwrap();
            assert!(!prompt.busy);
            assert!(prompt.error.is_some());
            assert_eq!(
                cx.read_clipboard(gpui::ClipboardKind::Standard)
                    .unwrap()
                    .text()
                    .unwrap(),
                "unchanged"
            );
            app.finish_public_key_copy(
                request,
                "key".into(),
                Ok((1, Ok("sm2 public-fixture".into()))),
                window,
                cx,
            );
            assert!(app.security.public_key_prompt().is_none());
        });
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap(),
            "sm2 public-fixture"
        )
    });
}

#[gpui::test]
fn cancelled_locked_or_superseded_copy_cannot_change_clipboard(cx: &mut TestAppContext) {
    let root = TestTempDir::new("nyaterm-pkcs8-copy-cancel");
    let (app, ref mut cx) = hosted(cx, &root);
    let request = cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let request = app.security.begin_public_key_request("key".into());
            app.open_public_key_passphrase(request, "key".into(), 1, None, window, cx);
            request
        })
    });
    cx.run_until_parked();
    cx.update(|window, cx| window.close_nya_dialog(cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(app.security.public_key_prompt().is_none());
            app.finish_public_key_copy(
                request,
                "key".into(),
                Ok((1, Ok("stale".into()))),
                window,
                cx,
            );
            for action in 0..3 {
                app.security.complete_unlock();
                let request = app.security.begin_public_key_request("key".into());
                match action {
                    0 => app.security.lock_secrets(),
                    1 => {
                        app.security.begin_public_key_request("new-key".into());
                    }
                    _ => {
                        app.security
                            .replace_catalog(Vec::new(), Vec::new(), Vec::new(), Vec::new())
                    }
                }
                app.finish_public_key_copy(
                    request,
                    "key".into(),
                    Ok((1, Ok("stale".into()))),
                    window,
                    cx,
                );
            }
        })
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert_eq!(
            cx.read_clipboard(gpui::ClipboardKind::Standard)
                .unwrap()
                .text()
                .unwrap(),
            "unchanged"
        )
    });
}
