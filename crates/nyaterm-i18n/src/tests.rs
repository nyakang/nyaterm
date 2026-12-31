use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};

use regex::Regex;

use crate::locale::detect_locale_from_list;
use crate::registry::CATALOGS;
use crate::{available_locales, locale_display_name, normalize_locale};

/// Translate against an explicit language instead of the process-wide locale,
/// so no test has to touch `rust_i18n::set_locale` and race the others.
fn text(language: &str, key: &'static str) -> Cow<'static, str> {
    let locale = normalize_locale(language);
    crate::t!(key, locale = locale.as_ref())
}

fn catalog_source(locale: &str) -> &'static str {
    CATALOGS
        .iter()
        .find(|(id, _)| *id == locale)
        .expect("registered catalog")
        .1
}

fn flatten(json: &str) -> HashMap<String, String> {
    crate::source::parse(json).expect("catalog must contain unique string translations")
}

const INLINE_ELLIPSIS_KEYS: &[&str] = &[
    "ai.placeholder",
    "serialSend.shellPlaceholder",
    "settings.syncConflictGroupMoreFields",
];

#[test]
fn shipped_ui_catalogs_use_single_typographic_ellipsis() {
    for (locale, json) in CATALOGS {
        for (key, value) in flatten(json) {
            assert!(
                !value.contains(".."),
                "{locale}: {key} contains consecutive ASCII dots: {value}"
            );
            assert!(
                !value.contains(".…") && !value.contains("…."),
                "{locale}: {key} mixes ASCII and typographic ellipsis: {value}"
            );
            let ellipsis_count = value.matches('…').count();
            assert!(
                ellipsis_count <= 1,
                "{locale}: {key} contains more than one ellipsis: {value}"
            );
            if ellipsis_count == 1 && !INLINE_ELLIPSIS_KEYS.contains(&key.as_str()) {
                assert!(
                    value.ends_with('…'),
                    "{locale}: {key} places the ellipsis before the end: {value}"
                );
            }
        }
    }
}

/// The set of `%{name}` placeholders a translation references.
fn placeholder_names(value: &str) -> BTreeSet<String> {
    static PLACEHOLDER: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"%\{(\w+)\}").expect("placeholder regex"));
    let placeholder = &*PLACEHOLDER;
    placeholder
        .captures_iter(value)
        .map(|c| c[1].to_string())
        .collect()
}

#[test]
fn every_android_label_and_error_is_translated_in_all_catalogs() {
    crate::preload().unwrap();
    let english = flatten(catalog_source("en"));
    let keys: Vec<_> = english
        .keys()
        .filter(|key| key.starts_with("android."))
        .collect();
    assert!(keys.len() >= 60);
    for (locale, json) in CATALOGS {
        let catalog = flatten(json);
        for key in &keys {
            let value = catalog
                .get(*key)
                .unwrap_or_else(|| panic!("{locale}: missing {key}"));
            assert!(!value.trim().is_empty(), "{locale}: {key}");
            assert_eq!(
                placeholder_names(value),
                placeholder_names(&english[*key]),
                "{locale}: {key}"
            );
            assert_eq!(
                crate::t!(key.as_str(), locale = *locale),
                value.as_str(),
                "{locale}: {key}"
            );
        }
    }
}

#[test]
fn browser_proxy_labels_are_translated_in_all_catalogs() {
    crate::preload().unwrap();
    let english = flatten(catalog_source("en"));
    for key in [
        "connection.browserProxyExternalFallback",
        "browser.proxyRelayFailed",
        "dialog.browserProxyEmbeddedUnavailable",
    ] {
        for (locale, json) in CATALOGS {
            let value = flatten(json)
                .get(key)
                .unwrap_or_else(|| panic!("{locale}: missing {key}"))
                .clone();
            assert!(!value.trim().is_empty(), "{locale}: {key}");
            // The relay-failure message interpolates the error; every locale
            // must use the same placeholder or it renders literally.
            assert_eq!(
                placeholder_names(&value),
                placeholder_names(&english[key]),
                "{locale}: {key} placeholders"
            );
            assert_eq!(
                crate::t!(key, locale = *locale),
                value.as_str(),
                "{locale}: {key}"
            );
        }
    }
}

#[test]
fn resolves_tauri_locale_keys_and_normalizes_chinese_ids() {
    crate::preload().unwrap();
    assert_eq!(text("en", "menu.file"), "File");
    assert_eq!(text("zh-CN", "menu.file"), "文件");
    assert_eq!(text("zh_CN", "common.cancel"), "取消");
    assert_eq!(text("zh-Hans", "settings.title"), "设置");
    assert_eq!(text("en", "common.copyToClipboard"), "Copy");
    assert_eq!(text("zh-CN", "common.copyToClipboard"), "复制");
    assert_eq!(text("en", "common.retry"), "Retry");
    assert_eq!(text("zh-CN", "common.retry"), "重试");
}

#[test]
fn falls_back_to_english_then_the_key() {
    crate::preload().unwrap();
    // `fr` ships a catalog now, so it resolves to its own translation.
    assert_eq!(text("fr", "menu.help"), "Aide");
    // `de` has no shipped catalog, so it resolves back to English.
    assert_eq!(text("de", "menu.help"), "Help");
    assert_eq!(
        text("zh-CN", "missing.translation.key"),
        "missing.translation.key"
    );
}

#[test]
fn every_shipped_locale_translates_secret_input_actions() {
    crate::preload().unwrap();
    for (locale, json) in CATALOGS {
        let catalog = flatten(json);
        for key in ["input.showSecret", "input.hideSecret"] {
            let label = catalog
                .get(key)
                .expect("secret input action must be translated");
            assert!(!label.trim().is_empty(), "{locale}: {key}");
            assert_eq!(text(locale, key), label.as_str(), "{locale}: {key}");
        }
        assert_ne!(catalog["input.showSecret"], catalog["input.hideSecret"]);
    }
}

#[test]
fn operating_system_filter_labels_keep_product_names() {
    crate::preload().unwrap();
    for (locale, json) in CATALOGS {
        let catalog = flatten(json);
        assert_eq!(catalog["assets.linux"], "Linux", "{locale}: assets.linux");
        assert_eq!(
            catalog["assets.windows"], "Windows",
            "{locale}: assets.windows"
        );
        assert_eq!(
            text(locale, "assets.windows"),
            "Windows",
            "{locale}: assets.windows"
        );
    }
}

#[test]
fn normalizes_region_and_script_aliases_onto_canonical_ids() {
    crate::preload().unwrap();
    for simplified in [
        "zh",
        "zh-CN",
        "zh_CN",
        "zh-Hans",
        "zh-hans-cn",
        "zh-SG",
        " zh-cn ",
        "zh_CN.UTF-8",
    ] {
        assert_eq!(normalize_locale(simplified), "zh-CN", "for {simplified:?}");
    }
    for traditional in ["zh-TW", "zh_TW", "zh-Hant", "zh-hant-tw", "zh-HK", "zh-MO"] {
        assert_eq!(
            normalize_locale(traditional),
            "zh-TW",
            "for {traditional:?}"
        );
    }
    assert_eq!(normalize_locale("ja"), "ja");
    assert_eq!(normalize_locale("ja-JP"), "ja");
    assert_eq!(normalize_locale("ko"), "ko");
    assert_eq!(normalize_locale("ko-KR"), "ko");
    assert_eq!(normalize_locale("fr"), "fr");
    assert_eq!(normalize_locale("fr-FR"), "fr");
    for russian in ["ru", "ru-RU", "ru_RU", "ru_RU.UTF-8", " RU-ru "] {
        assert_eq!(normalize_locale(russian), "ru", "for {russian:?}");
    }
    for portuguese in ["pt", "pt-BR", "pt_BR", "pt-PT", "pt-BR ", " PT "] {
        assert_eq!(normalize_locale(portuguese), "pt-BR", "for {portuguese:?}");
    }
    assert_eq!(normalize_locale("en"), "en");
    assert_eq!(normalize_locale("en-US"), "en");
    assert_eq!(normalize_locale("en_US.UTF-8"), "en");
    for unknown in ["", "nonsense", "de", "es-ES", "C", "POSIX"] {
        assert_eq!(normalize_locale(unknown), "en", "for {unknown:?}");
    }
}

#[test]
fn system_locale_detection_maps_to_shipped_catalogs() {
    for (raw, expected) in [
        ("en-US", "en"),
        ("zh-CN", "zh-CN"),
        ("zh-Hans-CN", "zh-CN"),
        ("zh-TW", "zh-TW"),
        ("ja-JP", "ja"),
        ("ko-KR", "ko"),
        ("fr-FR", "fr"),
        ("pt-PT", "pt-BR"),
        ("ru-RU", "ru"),
        ("de-DE", "en"),
        ("zh_CN.UTF-8", "zh-CN"),
        ("en_US.UTF-8", "en"),
        ("C", "en"),
        ("POSIX", "en"),
    ] {
        assert_eq!(detect_locale_from_list([raw]), expected, "for {raw:?}");
    }
    assert_eq!(detect_locale_from_list(std::iter::empty::<&str>()), "en");
    assert_eq!(detect_locale_from_list(["de-DE", "zh-CN"]), "zh-CN");
    assert_eq!(detect_locale_from_list(["en-US", "zh-CN"]), "en");
    assert_eq!(detect_locale_from_list(["de-DE"]), "en");
}

#[test]
fn untranslated_locale_preferences_stop_catalog_fallback() {
    for locale in ["C", "POSIX", "C.UTF-8"] {
        assert_eq!(detect_locale_from_list(["de-DE", locale, "zh-CN"]), "en");
    }
    assert_eq!(detect_locale_from_list(["zh-CN", "C"]), "zh-CN");
}

#[test]
fn every_canonical_locale_normalizes_to_itself() {
    crate::preload().unwrap();
    // A canonical id must be a fixed point of normalization, or storing the
    // value the picker offers would silently rewrite it to something else.
    for (canonical, _) in CATALOGS {
        assert_eq!(
            normalize_locale(canonical),
            *canonical,
            "canonical id {canonical:?} did not normalize to itself"
        );
    }
}

#[test]
fn available_locales_follow_the_canonical_menu_order() {
    crate::preload().unwrap();
    // The pickers must expose every shipped catalog exactly once in the
    // product-defined order, rather than rust-i18n's unspecified order.
    let available = available_locales();
    assert_eq!(
        available,
        CATALOGS
            .iter()
            .map(|(locale, _)| *locale)
            .collect::<Vec<_>>(),
        "language picker catalogs changed"
    );

    let loaded = crate::available_locales()
        .into_iter()
        .map(|locale| locale.into_owned())
        .collect::<HashSet<_>>();
    let canonical = CATALOGS
        .iter()
        .map(|(locale, _)| (*locale).to_string())
        .collect::<HashSet<_>>();
    assert_eq!(canonical.len(), CATALOGS.len(), "duplicate catalog ids");
    assert_eq!(
        loaded, canonical,
        "rust-i18n loaded an unexpected catalog set"
    );
}

#[test]
fn shared_backend_matches_every_source_translation_without_fallback() {
    use rust_i18n::Backend;

    crate::preload().unwrap();
    for (locale, json) in CATALOGS {
        let source = flatten(json);
        let entries = crate::SharedCatalogBackend
            .messages_for_locale(locale)
            .expect("registered catalog");
        assert!(
            entries.windows(2).all(|pair| pair[0].0 < pair[1].0),
            "{locale} keys must be strictly sorted"
        );
        for (key, text) in &entries {
            assert_eq!(crate::tr_locale(locale, key), *text, "{locale}: {key}");
        }
        let loaded = entries
            .into_iter()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect::<HashMap<_, _>>();
        assert_eq!(loaded, source, "compiled catalog differs for {locale}");
    }
}

/// Entries whose `{{..}}` is literal text rather than an i18n slot.
///
/// Quick-command and macro help document NyaTerm's own variable syntax.
/// These examples must render literally, never be interpolated by `t!`.
const HANDLEBARS_IS_LITERAL: &[&str] = &["quickCommands.syntaxHelp", "macro.variableHint"];

#[test]
fn every_shipped_locale_names_itself_for_the_language_pickers() {
    crate::preload().unwrap();
    // The selector and the title-bar menu label each entry with
    // `language.name` read in that entry's own locale, so a catalog without
    // one would show a bare key.
    for (locale, json) in CATALOGS {
        let flattened = flatten(json);
        let name = flattened
            .get("language.name")
            .unwrap_or_else(|| panic!("{locale} has no language.name"));
        assert!(
            !name.trim().is_empty(),
            "{locale} has a blank language.name"
        );
        // The loaded catalog must agree with the on-disk file.
        assert_eq!(
            locale_display_name(locale),
            name.as_str(),
            "{locale} language.name disagrees between file and catalog"
        );
    }
    assert_eq!(locale_display_name("en"), "English");
    assert_eq!(locale_display_name("zh-CN"), "中文 (简体)");
    assert_eq!(locale_display_name("zh-TW"), "繁體中文");
    assert_eq!(locale_display_name("ja"), "日本語");
    assert_eq!(locale_display_name("ko"), "한국어");
    assert_eq!(locale_display_name("fr"), "Français");
    assert_eq!(locale_display_name("pt-BR"), "Português (Brasil)");
    assert_eq!(locale_display_name("ru"), "Русский");
}

#[test]
fn brazilian_portuguese_catalog_keeps_technical_terms_and_curations() {
    crate::preload().unwrap();
    let catalog = flatten(catalog_source("pt-BR"));
    // A literal machine translation of these words would change the meaning
    // of connection, sync and shell actions (Port->Porto, Apply->inscrever).
    for (key, expected) in [
        ("language.name", "Português (Brasil)"),
        ("dialog.host", "Host"),
        ("dialog.port", "Porta"),
        ("network.listenPortDynamic", "Porta SOCKS"),
        ("settings.actionLinksMatcherHostPort", "Host:Porta"),
        ("settings.syncV3Apply", "Confirmar, aplicar e publicar"),
        ("android.shell", "Shell do Android"),
        ("titleBar.weekday.monday", "seg."),
    ] {
        assert_eq!(catalog[key], expected, "on-disk catalog: {key}");
        assert_eq!(text("pt-BR", key), expected, "loaded catalog: {key}");
    }
}

#[test]
fn no_catalog_leaves_handlebars_placeholders_behind() {
    crate::preload().unwrap();
    // A leftover `{{name}}` would render literally: rust-i18n only substitutes
    // `%{name}`, and nothing else interpolates these strings any more.
    let mut stragglers = Vec::new();
    for (locale, json) in CATALOGS {
        for (key, value) in flatten(json) {
            if value.contains("{{") && !HANDLEBARS_IS_LITERAL.contains(&key.as_str()) {
                stragglers.push(format!("{locale}/{key}: {value}"));
            }
        }
    }
    stragglers.sort();
    assert!(
        stragglers.is_empty(),
        "handlebars placeholders left behind: {stragglers:#?}"
    );
}

#[test]
fn no_catalog_has_blank_translations() {
    crate::preload().unwrap();
    let mut blanks = Vec::new();
    for (locale, json) in CATALOGS {
        for (key, value) in flatten(json) {
            if value.trim().is_empty() {
                blanks.push(format!("{locale}/{key}"));
            }
        }
    }
    blanks.sort();
    assert!(blanks.is_empty(), "blank translations: {blanks:#?}");
}

#[test]
fn every_catalog_agrees_with_english_on_placeholders() {
    crate::preload().unwrap();
    // A translation that drops or renames a placeholder leaves the argument
    // unsubstituted for that locale only, which no other test would catch.
    let english = flatten(catalog_source("en"));
    let mut mismatched = Vec::new();
    for (locale, json) in CATALOGS {
        if *locale == "en" {
            continue;
        }
        let catalog = flatten(json);
        for (key, en_value) in &english {
            if HANDLEBARS_IS_LITERAL.contains(&key.as_str()) {
                continue;
            }
            let Some(value) = catalog.get(key) else {
                continue; // covered by the key-parity test
            };
            let (want, got) = (placeholder_names(en_value), placeholder_names(value));
            if want != got {
                mismatched.push(format!("{locale}/{key}: en {want:?} vs {got:?}"));
            }
        }
    }
    mismatched.sort();
    assert!(
        mismatched.is_empty(),
        "placeholder mismatch: {mismatched:#?}"
    );
}

#[test]
fn every_catalog_has_the_same_keys_as_english() {
    crate::preload().unwrap();
    let english = flatten(catalog_source("en"))
        .into_keys()
        .collect::<HashSet<_>>();
    for (locale, json) in CATALOGS {
        if *locale == "en" {
            continue;
        }
        let catalog = flatten(json).into_keys().collect::<HashSet<_>>();
        let missing = english.difference(&catalog).cloned().collect::<Vec<_>>();
        let extra = catalog.difference(&english).cloned().collect::<Vec<_>>();
        assert!(
            missing.is_empty() && extra.is_empty(),
            "{locale} key mismatch — missing {missing:?}, extra {extra:?}"
        );
    }
}

#[test]
fn title_bar_date_keys_are_present_and_shaped_for_every_catalog() {
    crate::preload().unwrap();
    // The header clock feeds `date`, `time`, and `weekday` into
    // `titleBar.dateTime`, and looks weekday short names up per locale, so
    // every catalog must carry all seven weekday keys and a template that
    // references the three slots.
    let weekday_keys = [
        "titleBar.weekday.monday",
        "titleBar.weekday.tuesday",
        "titleBar.weekday.wednesday",
        "titleBar.weekday.thursday",
        "titleBar.weekday.friday",
        "titleBar.weekday.saturday",
        "titleBar.weekday.sunday",
    ];
    for (locale, json) in CATALOGS {
        let flattened = flatten(json);
        for key in weekday_keys {
            let value = flattened
                .get(key)
                .unwrap_or_else(|| panic!("{locale} missing {key}"));
            assert!(!value.trim().is_empty(), "{locale}/{key} is blank");
        }
        let template = flattened
            .get("titleBar.dateTime")
            .unwrap_or_else(|| panic!("{locale} missing titleBar.dateTime"));
        let slots = placeholder_names(template);
        for slot in ["date", "time", "weekday"] {
            assert!(
                slots.contains(slot),
                "{locale} titleBar.dateTime is missing %{{{slot}}}: {template:?}"
            );
        }
    }
}

#[test]
fn title_bar_date_renders_through_the_catalog() {
    crate::preload().unwrap();
    assert_eq!(text("en", "titleBar.weekday.monday"), "Mon");
    assert_eq!(text("zh-CN", "titleBar.weekday.monday"), "周一");
    assert_eq!(
        crate::t!(
            "titleBar.dateTime",
            locale = "en",
            date = "2026-07-27",
            time = "09:05",
            weekday = "Mon"
        ),
        "Mon, 2026-07-27 09:05"
    );
    assert_eq!(
        crate::t!(
            "titleBar.dateTime",
            locale = "zh-CN",
            date = "2026-07-27",
            time = "09:05",
            weekday = "周一"
        ),
        "2026-07-27 09:05 周一"
    );
}

#[test]
fn connection_editor_algorithm_and_telnet_labels_are_localized() {
    crate::preload().unwrap();
    assert_eq!(text("en", "dialog.sshAlgorithms"), "SSH algorithms");
    assert_eq!(text("zh-CN", "dialog.sshAlgorithms"), "SSH 算法");
    assert_eq!(text("en", "dialog.telnetAutoLogin"), "Auto Login");
    assert_eq!(text("zh-CN", "dialog.telnetAutoLogin"), "自动登录");
    assert_eq!(
        crate::t!(
            "dialog.algorithmUnsupportedError",
            locale = "en",
            algorithm = "future-kex",
            category = "key exchanges"
        ),
        "future-kex is not supported in key exchanges."
    );
}

#[test]
fn command_target_picker_labels_resolve_from_shared_backend_in_every_locale() {
    use rust_i18n::Backend;
    crate::preload().unwrap();
    let backend = crate::SharedCatalogBackend;
    for (locale, json) in CATALOGS {
        let catalog = flatten(json);
        for key in [
            "chooseSessions",
            "selectedTargets",
            "selectAllTargets",
            "clearTargets",
            "targetPayloadStats",
            "targetUnavailable",
            "unavailableTargets",
        ] {
            let key = format!("serialSend.{key}");
            assert_eq!(
                backend.translate(locale, &key).as_deref(),
                Some(catalog[key.as_str()].as_str()),
                "{locale}: {key}"
            );
        }
    }
}

#[test]
fn duplicate_menu_labels_stay_distinct_from_clipboard_copy_labels() {
    crate::preload().unwrap();
    assert_eq!(text("en", "savedConnections.copy"), "Copy");
    assert_eq!(text("zh-CN", "savedConnections.copy"), "复制");
    assert_eq!(text("en", "savedConnections.duplicate"), "Duplicate");
    assert_eq!(text("zh-CN", "savedConnections.duplicate"), "复制副本");
    assert_eq!(
        text("en", "savedConnections.copySelected"),
        "Duplicate Selected"
    );
    assert_eq!(
        text("zh-CN", "savedConnections.copySelected"),
        "复制所选副本"
    );
    assert_eq!(text("en", "quickCommands.duplicate"), "Duplicate");
    assert_eq!(text("zh-CN", "quickCommands.duplicate"), "复制副本");
    assert_eq!(text("en", "quickCommands.copyCommand"), "Copy command");
    assert_eq!(text("zh-CN", "quickCommands.copyCommand"), "复制命令");
}

#[test]
fn activity_bar_short_labels_resolve_in_every_locale_while_preserving_full_tooltips() {
    use rust_i18n::Backend;
    crate::preload().unwrap();
    let backend = crate::SharedCatalogBackend;
    let short_keys = [
        "activeSessions",
        "aiAssistant",
        "commandHistory",
        "dockerManager",
        "fileExplorer",
        "gpuMonitor",
        "lock",
        "network",
        "networktools",
        "notes",
        "npuMonitor",
        "plugins",
        "ports",
        "processManager",
        "quickCommands",
        "recording",
        "resourceMonitor",
        "savedConnections",
        "securityAuth",
        "serialSend",
        "services",
        "settings",
        "syncBackupHistory",
        "workspace",
    ];
    for (locale, json) in CATALOGS {
        let catalog = flatten(json);
        for item in short_keys {
            let key = format!("activityBar.shortLabels.{item}");
            let label = catalog
                .get(&key)
                .unwrap_or_else(|| panic!("{locale}: missing {key}"));
            assert!(!label.trim().is_empty(), "{locale}: {key}");
            assert_eq!(
                backend.translate(locale, &key).as_deref(),
                Some(label.as_str()),
                "{locale}: {key}"
            );
        }
    }

    assert_eq!(
        text("zh-CN", "activityBar.shortLabels.fileExplorer"),
        "文件"
    );
    assert_eq!(text("zh-CN", "panel.fileExplorer"), "文件浏览器");
    assert_eq!(
        text("zh-CN", "activityBar.shortLabels.savedConnections"),
        "连接"
    );
    assert_eq!(text("zh-CN", "panel.savedConnections"), "已保存的连接");
    assert_eq!(text("zh-CN", "activityBar.shortLabels.gpuMonitor"), "GPU");
    assert_eq!(text("zh-CN", "panel.gpuMonitor"), "NVIDIA GPU");
    assert_eq!(text("zh-CN", "activityBar.shortLabels.npuMonitor"), "NPU");
    assert_eq!(text("zh-CN", "panel.npuMonitor"), "Ascend NPU");
    assert_eq!(text("zh-CN", "activityBar.shortLabels.lock"), "锁屏");
    assert_eq!(text("zh-CN", "statusBar.lock"), "锁定屏幕");
}
