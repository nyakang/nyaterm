//! Shared translations loaded from one embedded JSON document.

use std::{borrow::Cow, collections::HashMap, io::Read, sync::OnceLock};

use flate2::read::GzDecoder;

use crate::{locale::FALLBACK_LOCALE, normalize_locale, registry::CANONICAL_LOCALES};

type Messages = HashMap<String, String>;
type Translations = HashMap<String, Messages>;

fn load(resource: &[u8]) -> Result<Translations, String> {
    let mut json = Vec::new();
    GzDecoder::new(resource)
        .read_to_end(&mut json)
        .map_err(|err| format!("Cannot unpack translations: {err}"))?;
    let translations: Translations =
        serde_json::from_slice(&json).map_err(|err| format!("Cannot read translations: {err}"))?;
    for &language in CANONICAL_LOCALES {
        if !translations.contains_key(language) {
            return Err(format!("Missing translation catalog for {language}"));
        }
    }
    Ok(translations)
}

fn translations() -> Result<&'static Translations, &'static String> {
    static BUNDLE: OnceLock<Result<Translations, String>> = OnceLock::new();
    BUNDLE
        .get_or_init(|| {
            load(include_bytes!(concat!(
                env!("OUT_DIR"),
                "/translations.json.gz"
            )))
        })
        .as_ref()
}

/// Prepare all translations before the first UI render.
pub fn preload() -> Result<(), String> {
    translations().map(|_| ()).map_err(Clone::clone)
}

fn resolve<'a>(bundle: &'a Translations, language: &str, key: &str) -> Option<&'a str> {
    let find = |id: &str| bundle.get(id)?.get(key).map(String::as_str);
    find(normalize_locale(language).as_ref()).or_else(|| find(FALLBACK_LOCALE))
}

fn lookup(language: &str, key: &str) -> Option<&'static str> {
    resolve(translations().ok()?, language, key)
}

#[derive(Clone, Copy, Default)]
pub struct SharedCatalogBackend;

impl rust_i18n::Backend for SharedCatalogBackend {
    fn available_locales(&self) -> Vec<Cow<'_, str>> {
        crate::available_locales()
    }

    fn translate(&self, locale: &str, key: &str) -> Option<Cow<'_, str>> {
        lookup(locale, key).map(Cow::Borrowed)
    }

    fn messages_for_locale(&self, locale: &str) -> Option<Vec<(Cow<'_, str>, Cow<'_, str>)>> {
        let messages = translations()
            .ok()?
            .get(normalize_locale(locale).as_ref())?;
        let mut entries: Vec<_> = messages
            .iter()
            .map(|(key, text)| (Cow::Borrowed(key.as_str()), Cow::Borrowed(text.as_str())))
            .collect();
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        Some(entries)
    }
}

pub fn tr_static(key: &'static str) -> Cow<'static, str> {
    tr_locale_static(&rust_i18n::locale(), key)
}

pub fn tr_locale_static(locale: &str, key: &'static str) -> Cow<'static, str> {
    lookup(locale, key)
        .map(Cow::Borrowed)
        .unwrap_or(Cow::Borrowed(key))
}

pub fn tr(key: &str) -> Cow<'static, str> {
    tr_locale(&rust_i18n::locale(), key)
}

pub fn tr_locale(locale: &str, key: &str) -> Cow<'static, str> {
    lookup(locale, key)
        .map(Cow::Borrowed)
        .unwrap_or_else(|| Cow::Owned(key.to_owned()))
}

pub fn tr_args(key: &str, keys: &[&str], values: &[String]) -> Cow<'static, str> {
    tr_locale_args(&rust_i18n::locale(), key, keys, values)
}

pub fn tr_locale_args(
    locale: &str,
    key: &str,
    keys: &[&str],
    values: &[String],
) -> Cow<'static, str> {
    let source = lookup(locale, key).unwrap_or(key);
    Cow::Owned(rust_i18n::replace_patterns(source, keys, values))
}

#[cfg(test)]
mod tests {
    use super::{Messages, Translations, load, resolve};
    use flate2::{Compression, write::GzEncoder};
    use std::io::Write;

    #[test]
    fn absent_messages_fall_back_but_empty_strings_are_translations() {
        let bundle = Translations::from([
            (
                "en".into(),
                Messages::from([
                    ("title".into(), "Title".into()),
                    ("label".into(), "Label".into()),
                ]),
            ),
            (
                "fr".into(),
                Messages::from([("label".into(), String::new())]),
            ),
        ]);
        assert_eq!(resolve(&bundle, "fr-FR", "label"), Some(""));
        assert_eq!(resolve(&bundle, "fr", "title"), Some("Title"));
        assert_eq!(resolve(&bundle, "fr", "unknown"), None);
    }

    #[test]
    fn rejects_corrupt_or_incomplete_resources() {
        fn pack(json: &[u8]) -> Vec<u8> {
            let mut gzip = GzEncoder::new(Vec::new(), Compression::fast());
            gzip.write_all(json).unwrap();
            gzip.finish().unwrap()
        }
        assert!(load(b"invalid").is_err());
        assert!(load(&pack(b"{")).is_err());
        assert!(load(&pack(br#"{"en":{"title":"Title"}}"#)).is_err());
    }
}
