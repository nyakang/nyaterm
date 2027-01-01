use nyaterm_i18n::{SharedCatalogBackend, apply_locale, preload};
rust_i18n::i18n!(
    "tests/empty",
    fallback = "en",
    backend = SharedCatalogBackend
);

#[test]
fn shared_backend_preserves_caller_macros_fallback_interpolation_and_global_locale() {
    preload().unwrap();
    preload().unwrap();
    // The consumer's lazy backend also writes rust-i18n's global locale.
    // Initialize it before changing that locale, so a parallel explicit-locale
    // lookup cannot overwrite this test's selection during initialization.
    let _ = rust_i18n::available_locales!();
    let previous = rust_i18n::locale().to_string();
    apply_locale("zh_Hans");
    let initial = nyaterm_i18n::active_locale();
    assert_eq!(&*initial, "zh-CN");
    assert_eq!(rust_i18n::t!("language.name"), "中文 (简体)");
    assert_eq!(rust_i18n::t!("language.name", locale = "ja"), "日本語");
    assert_eq!(
        rust_i18n::t!("language.name", locale = "unsupported"),
        "English"
    );
    let key = "language.name";
    assert_eq!(rust_i18n::t!(key, locale = "fr"), "Français");
    assert_eq!(rust_i18n::t!(key, locale = "pt-BR"), "Português (Brasil)");
    assert_eq!(
        rust_i18n::available_locales!().len(),
        nyaterm_i18n::available_locales().len()
    );
    apply_locale("ru_RU.UTF-8");
    assert_eq!(&*initial, "zh-CN");
    assert_eq!(&*nyaterm_i18n::active_locale(), "ru");
    assert_eq!(nyaterm_i18n::current_locale(), "ru");
    assert_eq!(rust_i18n::t!(key), "Русский");
    assert_eq!(
        rust_i18n::t!(
            "savedConnections.importWizardResultShowing",
            shown = 2,
            total = 5
        ),
        "Показано: 2 из 5"
    );
    assert_eq!(
        rust_i18n::t!("passwordManager.referencedBy", names = "demo")
            .lines()
            .last(),
        Some("demo")
    );
    assert_eq!(
        rust_i18n::t!(
            "updater.releaseDateShort",
            locale = "en",
            year = "2026",
            month = "11",
            day = "15"
        ),
        "2026-11-15"
    );
    rust_i18n::set_locale(&previous);
}

#[test]
fn catalog_checks_require_a_real_entry_in_the_requested_language() {
    use nyaterm_i18n::catalog_entry;
    let key = "language.name";
    assert_eq!(catalog_entry("fr", key), Some("Français"));
    assert_eq!(catalog_entry("fr-FR", key), None);
    assert_eq!(catalog_entry("unsupported", key), None);
    assert_eq!(catalog_entry("en", "missing.declarative.key"), None);
    assert_eq!(nyaterm_i18n::tr_locale("fr-FR", key), "Français");
    assert_eq!(nyaterm_i18n::tr_locale("unsupported", key), "English");
}

#[test]
fn browser_sign_in_error_names_the_rejected_account_once_in_every_locale() {
    preload().unwrap();
    let username = "demo@example.org";
    for locale in nyaterm_i18n::available_locales() {
        let message = rust_i18n::t!(
            "browser.errorCredentialsRejected",
            locale = locale.as_ref(),
            username = username
        );
        assert_eq!(message.matches(username).count(), 1, "{locale}");
        assert!(!message.contains("{username}"), "{locale}");
    }
}

#[test]
fn command_target_picker_uses_shared_catalog_through_caller_macros() {
    preload().unwrap();
    assert_eq!(
        rust_i18n::t!("serialSend.chooseSessions", locale = "zh-CN"),
        "选择会话"
    );
    assert_eq!(
        rust_i18n::t!("serialSend.selectAllTargets", locale = "zh-CN"),
        "全选"
    );
    assert_eq!(
        rust_i18n::t!("serialSend.clearTargets", locale = "zh-CN"),
        "清空"
    );
    assert_eq!(
        rust_i18n::t!("serialSend.selectedTargets", locale = "zh-CN", count = 2),
        "已选 2 个会话"
    );
}

#[test]
fn native_rdp_disconnects_translate_logoff_and_interpolate_both_reason_codes() {
    preload().unwrap();
    assert_eq!(
        rust_i18n::t!("remoteDesktop.nativeLoggedOff", locale = "zh-CN"),
        "远程会话已注销。"
    );
    assert_eq!(
        rust_i18n::t!(
            "remoteDesktop.nativeEndedReason",
            locale = "zh-CN",
            code = 99
        ),
        "远程会话已结束（原因 99）。"
    );
    assert_eq!(
        rust_i18n::t!(
            "remoteDesktop.nativeDisconnectedReason",
            locale = "zh-CN",
            code = 516
        ),
        "远程会话已断开（原因 516）。"
    );
}

#[test]
fn declarative_t_macro_matches_rust_i18n_for_all_call_shapes() {
    preload().unwrap();
    assert_eq!(nyaterm_i18n::t!("language.name", locale = "ja"), "日本語");
    assert_eq!(
        nyaterm_i18n::t!("language.name", locale = "unsupported"),
        "English"
    );
    assert_eq!(
        nyaterm_i18n::t!("missing.declarative.key", locale = "en"),
        "missing.declarative.key"
    );
    let key = String::from("language.name");
    assert_eq!(nyaterm_i18n::t!(key, locale = "fr"), "Français");
    assert_eq!(
        nyaterm_i18n::t!(
            "updater.releaseDateShort",
            locale = "en",
            year = "2026",
            month = "11",
            day = "15",
        ),
        "2026-11-15"
    );
    assert_eq!(
        nyaterm_i18n::t!("serialSend.selectedTargets", locale = "zh-CN", count = 2),
        "已选 2 个会话"
    );
    assert_eq!(
        nyaterm_i18n::t!(
            "dialog.connectionTypeChanged",
            locale = "en",
            "type" => "SSH"
        ),
        rust_i18n::t!(
            "dialog.connectionTypeChanged",
            locale = "en",
            "type" => "SSH"
        )
    );
}
