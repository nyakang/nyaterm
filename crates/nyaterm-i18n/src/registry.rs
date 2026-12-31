//! One registration order for the resource bundle, language picker and tests.

macro_rules! register_languages {
    ($($id:literal),+ $(,)?) => {
        pub(crate) const CANONICAL_LOCALES: &[&str] = &[$($id),+];

        #[cfg(test)]
        pub(crate) const CATALOGS: &[(&str, &str)] = &[
            $(($id, include_str!(concat!("../locales/", $id, ".json")))),+
        ];
    };
}

register_languages!("en", "zh-CN", "zh-TW", "ja", "ko", "fr", "pt-BR", "ru");
