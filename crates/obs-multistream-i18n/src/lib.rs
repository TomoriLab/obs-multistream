//! Shared, read-only, compile-time translations for the native plugin and GPUI.
pub mod domain;
pub use domain::{Language, locale, set_language, tr, tr_cstr, trf};

/// The parent explicitly supplies OBS's UI language; demo mode follows the user's environment.
pub fn init_from_env() {
    let tag = ["OBS_MULTISTREAM_LOCALE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    set_language(&tag);
}
