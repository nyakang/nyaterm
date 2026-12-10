use super::window_state::AppShellStartup;

impl AppShellStartup {
    /// Call before creating GPUI: its first glyph paint caches the native preference.
    /// The database is authoritative; drafts and running windows never write the
    /// preference. This also reconciles restored backups on the next launch.
    #[cfg(all(target_os = "macos", not(test)))]
    pub fn init_native_text_rendering(&self) -> anyhow::Result<()> {
        self.init_native_text_rendering_with(crate::platform::macos::apply_font_smoothing)
    }

    fn init_native_text_rendering_with(
        &self,
        apply: impl FnOnce(bool) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let Some(runtime) = &self.store_runtime else {
            // Recovery has no authoritative configuration to apply.
            return Ok(());
        };
        let enabled = runtime
            .blocking_client()
            .request_fn(nyaterm_store::StoreDomain::Settings, |store| {
                store
                    .load_app_settings_summary()
                    .map(|settings| settings.font_smoothing)
            })
            .map_err(|error| anyhow::anyhow!("font rendering settings: {}", error.category()))?;
        // Runs before the UI event loop; CFPreferences synchronization may block.
        apply(enabled)
    }
}

#[cfg(test)]
mod tests {
    use super::AppShellStartup;
    use crate::test_support::TestConfigDir;
    use nyaterm_core::{AppRuntime, RuntimeMode};
    use nyaterm_store::StoreDomain;

    fn startup(root: &TestConfigDir) -> AppShellStartup {
        AppShellStartup::prepare(&AppRuntime::from_parts_for_test(
            RuntimeMode::Portable,
            root.path().to_path_buf(),
            root.join("config"),
            root.join("logs"),
            root.join("cache"),
            None,
        ))
    }

    fn applied_value(startup: &AppShellStartup) -> bool {
        let mut applied = None;
        startup
            .init_native_text_rendering_with(|enabled| {
                applied = Some(enabled);
                Ok(())
            })
            .unwrap();
        applied.expect("native preference must be reconciled before GPUI starts")
    }

    #[test]
    fn font_smoothing_startup_reads_committed_settings_including_legacy_default() {
        let root = TestConfigDir::new("nyaterm-font-rendering-startup");
        let startup = startup(&root);
        assert!(!applied_value(&startup));
        let runtime = startup.store_runtime.as_ref().unwrap();
        for enabled in [true, false] {
            runtime
                .blocking_client()
                .request_fn(StoreDomain::Settings, move |store| {
                    let mut settings = store.load_app_settings_summary()?;
                    settings.font_smoothing = enabled;
                    store.save_appearance_settings(&settings)
                })
                .unwrap();
            assert_eq!(applied_value(&startup), enabled);
        }
    }

    #[test]
    fn font_smoothing_startup_uses_restored_backup_instead_of_previous_preference() {
        let root = TestConfigDir::new("nyaterm-font-rendering-restore");
        let startup = startup(&root);
        let runtime = startup.store_runtime.as_ref().unwrap();
        let backup = root.join("font-rendering.nya");
        runtime
            .blocking_client()
            .request_fn(StoreDomain::Settings, move |store| {
                let mut settings = store.load_app_settings_summary()?;
                settings.font_smoothing = true;
                store.save_appearance_settings(&settings)?;
                store.export_encrypted_portable_snapshot_from_open_store(
                    &backup,
                    "fixture",
                    "test",
                    "fixture-password",
                )?;
                settings.font_smoothing = false;
                store.save_appearance_settings(&settings)?;
                store
                    .import_encrypted_portable_snapshot_into_open_store(&backup, "fixture-password")
            })
            .unwrap();
        runtime.close_blocking().unwrap();
        drop(startup);
        let restarted = self::startup(&root);
        assert!(applied_value(&restarted));
    }

    #[test]
    fn font_smoothing_startup_does_not_overwrite_native_preference_when_store_is_unavailable() {
        let recovery = AppShellStartup::prepare_failed("fixture".into());
        recovery
            .init_native_text_rendering_with(|_| panic!("no committed settings"))
            .unwrap();
        let root = TestConfigDir::new("nyaterm-font-rendering-unavailable");
        let startup = startup(&root);
        startup
            .store_runtime
            .as_ref()
            .unwrap()
            .close_blocking()
            .unwrap();
        assert!(
            startup
                .init_native_text_rendering_with(|_| panic!("read failed"))
                .is_err()
        );
    }

    #[test]
    fn font_smoothing_startup_reports_native_synchronization_failure() {
        let root = TestConfigDir::new("nyaterm-font-rendering-sync-failure");
        let startup = startup(&root);
        assert!(
            startup
                .init_native_text_rendering_with(|_| anyhow::bail!("fixture failure"))
                .is_err()
        );
    }
}
