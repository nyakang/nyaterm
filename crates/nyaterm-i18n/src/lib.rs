//! Shared NyaTerm catalogs. No UI or application state is owned here.

mod catalog;
mod locale;
mod registry;
#[cfg(test)]
mod source;

// Preserve the public facade used by the desktop and presentation crates.
pub use catalog::{
    SharedCatalogBackend, catalog_entry, preload, tr, tr_args, tr_locale, tr_locale_args,
    tr_locale_static, tr_static,
};
pub use locale::{
    active_locale, apply_locale, available_locales, current_locale, detect_system_locale,
    locale_display_name, normalize_locale,
};

/// Declarative drop-in replacement for `rust_i18n::t!` that expands directly
/// to a single non-generic function call in `nyaterm-i18n`.
///
/// Avoiding the `rust-i18n` proc-macro across thousands of desktop call sites
/// removes `syn`/`quote` expansion overhead and eliminates duplicated per-site
/// fallback branches and unwind landing pads.
#[macro_export]
macro_rules! t {
    ($key:literal $(,)?) => {
        $crate::tr_static($key)
    };
    ($key:expr $(,)?) => {
        $crate::tr(::core::convert::AsRef::<str>::as_ref(&$key))
    };
    ($key:literal, locale = $locale:expr $(,)?) => {
        $crate::tr_locale_static(::core::convert::AsRef::<str>::as_ref(&$locale), $key)
    };
    ($key:expr, locale = $locale:expr $(,)?) => {
        $crate::tr_locale(
            ::core::convert::AsRef::<str>::as_ref(&$locale),
            ::core::convert::AsRef::<str>::as_ref(&$key),
        )
    };
    ($key:expr, locale = $locale:expr, $($rest:tt)+) => {
        $crate::t!(@collect_locale $key, $locale; []; []; $($rest)+)
    };
    ($key:expr, $($rest:tt)+) => {
        $crate::t!(@collect $key; []; []; $($rest)+)
    };
    (@collect $key:expr; [$($k:expr),*]; [$($v:expr),*];) => {
        $crate::tr_args(
            ::core::convert::AsRef::<str>::as_ref(&$key),
            &[$($k),*],
            &[$($v),*],
        )
    };
    (@collect $key:expr; [$($k:expr),*]; [$($v:expr),*]; $name:ident = $value:expr $(, $($rest:tt)*)?) => {
        $crate::t!(
            @collect $key;
            [$($k,)* ::core::stringify!($name)];
            [$($v,)* ::std::string::ToString::to_string(&$value)];
            $($($rest)*)?
        )
    };
    (@collect $key:expr; [$($k:expr),*]; [$($v:expr),*]; $name:ident => $value:expr $(, $($rest:tt)*)?) => {
        $crate::t!(
            @collect $key;
            [$($k,)* ::core::stringify!($name)];
            [$($v,)* ::std::string::ToString::to_string(&$value)];
            $($($rest)*)?
        )
    };
    (@collect $key:expr; [$($k:expr),*]; [$($v:expr),*]; $name:literal => $value:expr $(, $($rest:tt)*)?) => {
        $crate::t!(
            @collect $key;
            [$($k,)* $name];
            [$($v,)* ::std::string::ToString::to_string(&$value)];
            $($($rest)*)?
        )
    };
    (@collect_locale $key:expr, $locale:expr; [$($k:expr),*]; [$($v:expr),*];) => {
        $crate::tr_locale_args(
            ::core::convert::AsRef::<str>::as_ref(&$locale),
            ::core::convert::AsRef::<str>::as_ref(&$key),
            &[$($k),*],
            &[$($v),*],
        )
    };
    (@collect_locale $key:expr, $locale:expr; [$($k:expr),*]; [$($v:expr),*]; $name:ident = $value:expr $(, $($rest:tt)*)?) => {
        $crate::t!(
            @collect_locale $key, $locale;
            [$($k,)* ::core::stringify!($name)];
            [$($v,)* ::std::string::ToString::to_string(&$value)];
            $($($rest)*)?
        )
    };
    (@collect_locale $key:expr, $locale:expr; [$($k:expr),*]; [$($v:expr),*]; $name:ident => $value:expr $(, $($rest:tt)*)?) => {
        $crate::t!(
            @collect_locale $key, $locale;
            [$($k,)* ::core::stringify!($name)];
            [$($v,)* ::std::string::ToString::to_string(&$value)];
            $($($rest)*)?
        )
    };
    (@collect_locale $key:expr, $locale:expr; [$($k:expr),*]; [$($v:expr),*]; $name:literal => $value:expr $(, $($rest:tt)*)?) => {
        $crate::t!(
            @collect_locale $key, $locale;
            [$($k,)* $name];
            [$($v,)* ::std::string::ToString::to_string(&$value)];
            $($($rest)*)?
        )
    };
}

#[cfg(test)]
mod tests;
