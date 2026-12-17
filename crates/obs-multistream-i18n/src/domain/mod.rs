use std::{
    ffi::CStr,
    fmt::{Display, Write},
    sync::atomic::{AtomicU8, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Language {
    English,
    Korean,
    Japanese,
}

static LANGUAGE: AtomicU8 = AtomicU8::new(Language::English as u8);
include!(concat!(env!("OUT_DIR"), "/catalog.rs"));

impl Language {
    pub fn from_tag(tag: &str) -> Self {
        let base = tag
            .trim()
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or_default();
        if base.eq_ignore_ascii_case("ko") {
            Self::Korean
        } else if base.eq_ignore_ascii_case("ja") || base.eq_ignore_ascii_case("jp") {
            Self::Japanese
        } else {
            Self::English
        }
    }
    pub fn text(self, key: &str) -> &'static str {
        lookup(key, self).to_str().unwrap_or_default()
    }
}

fn current() -> Language {
    match LANGUAGE.load(Ordering::Relaxed) {
        n if n == Language::Korean as u8 => Language::Korean,
        n if n == Language::Japanese as u8 => Language::Japanese,
        _ => Language::English,
    }
}
pub fn locale() -> &'static str {
    match current() {
        Language::English => "en",
        Language::Korean => "ko",
        Language::Japanese => "ja",
    }
}
pub fn set_language(tag: &str) {
    LANGUAGE.store(Language::from_tag(tag) as u8, Ordering::Relaxed)
}
pub fn tr_cstr(key: &str) -> &'static CStr {
    lookup(key, current())
}
pub fn tr(key: &str) -> &'static str {
    current().text(key)
}

/// Substitute arguments in one pass. Inserted display names are opaque, even if they contain braces.
pub fn trf(key: &str, args: &[(&str, &dyn Display)]) -> String {
    let mut tail = tr(key);
    let mut result = String::with_capacity(tail.len());
    while let Some((prefix, rest)) = tail.split_once('{')
        && let Some((name, end)) = rest.split_once('}')
    {
        result.push_str(prefix);
        if let Some((_, value)) = args.iter().find(|(id, _)| *id == name) {
            let _ = write!(result, "{value}");
        } else {
            result.push('{');
            result.push_str(name);
            result.push('}');
        }
        tail = end;
    }
    result.push_str(tail);
    result
}
