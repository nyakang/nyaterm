use crate::entities::OverlayStore;
use crate::entities::StartupRestoreStore;
use crate::entities::UiStoreHandles;
use crate::features::NyaTermApp;
use gpui::AppContext as _;
use gpui::TestAppContext;
use nyaterm_core::AppRuntime;
use nyaterm_core::RuntimeMode;
use nyaterm_core::uuid;

mod appearance;
mod cloud;
mod concurrency;
mod keyword_import;
mod lifecycle;
mod terminal;
mod workspace_layout;

/// A real store runtime, because these tests are about what reaches disk.
pub(super) fn app(cx: &mut TestAppContext) -> gpui::Entity<NyaTermApp> {
    // A uuid rather than a clock reading: these tests run in parallel and
    // Windows' ~15ms clock granularity lets a nanosecond timestamp repeat,
    // which would share one config dir and so one settings database.
    let root = std::env::temp_dir().join(format!(
        "nyaterm-settings-draft-{}-{}",
        std::process::id(),
        uuid()
    ));
    let runtime = AppRuntime::from_parts_for_test(
        RuntimeMode::Portable,
        root.clone(),
        root.join("config"),
        root.join("logs"),
        root.join("cache"),
        None,
    );
    let stores = UiStoreHandles {
        startup_restore: cx.new(|_| StartupRestoreStore::default()),
        overlays: cx.new(|_| OverlayStore::default()),
    };
    cx.new(|cx| NyaTermApp::new(runtime, stores, cx))
}

pub(super) fn stored_header_status(
    app: &gpui::Entity<NyaTermApp>,
    cx: &mut TestAppContext,
) -> (String, bool) {
    let summary = cx
        .update_entity(app, |app, _| {
            app.store_blocking_client()
                .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                    store.load_app_settings_summary()
                })
        })
        .expect("load stored settings");
    (
        summary.ui_header_status_mode,
        summary.ui_header_status_visible,
    )
}

pub(super) fn finish_theme_jobs(app: &gpui::Entity<NyaTermApp>, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if !cx.update_entity(app, |app, _| app.settings.theme_designer().submitting) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "theme commit did not complete"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    cx.run_until_parked();
}

pub(super) fn stage_invalid_cloud_draft(app: &mut NyaTermApp, cx: &mut gpui::Context<NyaTermApp>) {
    app.settings
        .toggle_master_password(false)
        .expect("stage master password");
    assert!(
        app.settings
            .edit_master_password_draft("fixture password".into())
    );
    app.cloud_sync.toggle_enabled();
    app.apply_cloud_sync_input(
        crate::models::CloudSyncInputField::WebdavEndpoint,
        "   ".into(),
        cx,
    );
    assert!(app.settings_draft_dirty());
    assert!(app.pending_settings_validation_error().is_some());
}

pub(super) fn stored_settings_and_cloud(
    app: &gpui::Entity<NyaTermApp>,
    cx: &mut TestAppContext,
) -> (
    nyaterm_core::AppSettingsSummary,
    nyaterm_core::CloudSyncSettings,
) {
    app.update(cx, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                Ok((
                    store.load_app_settings_summary()?,
                    store.load_cloud_sync_settings()?,
                ))
            })
            .expect("load saved settings and cloud configuration")
    })
}

pub(super) fn finish_settings_apply(app: &gpui::Entity<NyaTermApp>, cx: &mut TestAppContext) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if app.read_with(cx, |app, _| {
            app.settings.store_status().message == nyaterm_i18n::t!("settings.applied")
        }) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "settings apply did not complete"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

/// Write settings straight into the store, the way a cloud pull does.
pub(super) fn pull_terminal_scrollback_into_store(
    app: &gpui::Entity<NyaTermApp>,
    cx: &mut TestAppContext,
) {
    cx.update_entity(app, |app, _| {
        app.store_blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                let mut settings = store.load_app_settings_summary()?;
                settings.terminal_scrollback_lines = 4242;
                store.save_terminal_settings(&settings)
            })
            .unwrap();
    });
}

/// Store replies are delivered from another thread, so `run_until_parked`
/// alone does not wait for them (`applying_a_draft_persists_the_header_status_mode`).
pub(super) fn wait_for_the_pulled_settings(
    app: &gpui::Entity<NyaTermApp>,
    cx: &mut TestAppContext,
) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        cx.run_until_parked();
        if cx.update_entity(app, |app, _| {
            app.settings.summary().terminal_scrollback_lines == 4242
        }) {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the store refresh never reached the in-memory settings"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}
