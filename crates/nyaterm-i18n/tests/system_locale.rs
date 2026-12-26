#![cfg(target_os = "linux")]

use std::process::Command;

use nyaterm_i18n::detect_system_locale;

#[test]
fn linux_locale_environment_precedence() {
    const EXPECTED: &str = "NYATERM_TEST_EXPECTED_SYSTEM_LOCALE";
    if let Ok(expected) = std::env::var(EXPECTED) {
        assert_eq!(detect_system_locale(), expected);
        return;
    }

    // Each probe gets its own environment; changing the test runner's process
    // environment would race other tests and is unsafe in Rust 2024.
    let cases: &[(&[(&str, &str)], &str)] = &[
        (&[("LC_ALL", "C"), ("LANG", "zh_CN.UTF-8")], "en"),
        (&[("LC_ALL", "POSIX"), ("LANG", "zh_CN.UTF-8")], "en"),
        (&[("LC_ALL", "C"), ("LANGUAGE", "zh_CN")], "en"),
        (&[("LC_MESSAGES", "C"), ("LANGUAGE", "zh_CN")], "en"),
        (&[("LANG", "POSIX"), ("LANGUAGE", "zh_CN")], "en"),
        (
            &[
                ("LC_ALL", "ja_JP.UTF-8"),
                ("LC_MESSAGES", "C"),
                ("LANG", "zh_CN"),
            ],
            "ja",
        ),
        (
            &[
                ("LC_ALL", ""),
                ("LC_MESSAGES", "fr_FR.UTF-8"),
                ("LANG", "zh_CN"),
            ],
            "fr",
        ),
        (&[("LC_ALL", "de_DE.UTF-8"), ("LANG", "zh_CN")], "en"),
        (&[("LC_MESSAGES", "de_DE.UTF-8"), ("LANG", "zh_CN")], "en"),
        (&[("LANGUAGE", "de:zh_CN")], "zh-CN"),
        (&[("LANGUAGE", "en_US:zh_CN")], "en"),
        (&[("LANGUAGE", "de:C:zh_CN")], "en"),
        (&[("LANGUAGE", "de:POSIX:zh_CN")], "en"),
        (
            &[("LANGUAGE", "de:zh_CN"), ("LC_ALL", "ja_JP.UTF-8")],
            "zh-CN",
        ),
        (&[("LANGUAGE", "de:es"), ("LANG", "ja_JP.UTF-8")], "ja"),
        (&[("LANGUAGE", ":  :"), ("LANG", "zh_CN.UTF-8")], "zh-CN"),
        // C.UTF-8 supports translated messages, unlike the C/POSIX locales.
        (&[("LANGUAGE", "zh_CN"), ("LANG", "C.UTF-8")], "zh-CN"),
        (&[("LANG", "C.UTF-8")], "en"),
        (&[("LANG", "zh_TW.UTF-8")], "zh-TW"),
        (&[("LANG", "ru_RU.UTF-8")], "ru"),
        (&[("LANGUAGE", "de:ru_RU:en")], "ru"),
        (&[], "en"),
    ];
    for (variables, expected) in cases {
        let mut probe = Command::new(std::env::current_exe().unwrap());
        probe.args([
            "--exact",
            "linux_locale_environment_precedence",
            "--nocapture",
        ]);
        for name in ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"] {
            probe.env_remove(name);
        }
        probe
            .envs(variables.iter().copied())
            .env(EXPECTED, expected);
        let output = probe.output().expect("locale probe must start");
        assert!(
            output.status.success(),
            "locale probe failed for {variables:?}:\n{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
        );
    }
}
