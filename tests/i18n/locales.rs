use obs_multistream_i18n::{Language, locale, set_language, tr, tr_cstr, trf};

#[test]
fn english_fallback_japan_country_alias_and_obs_locale_spellings() {
    for (tag, lang) in [
        ("ko-KR", Language::Korean),
        ("KO_kr.UTF-8", Language::Korean),
        ("en-US", Language::English),
        ("jp", Language::Japanese),
        ("ja-JP", Language::Japanese),
        ("ja_JP.utf8", Language::Japanese),
        ("JP-jp", Language::Japanese),
        ("", Language::English),
        ("fr", Language::English),
        ("koala", Language::English),
    ] {
        assert_eq!(Language::from_tag(tag), lang);
    }
}

#[test]
fn native_and_rust_get_the_same_static_translations_without_format_injection() {
    for (tag, expected) in [
        ("ko-KR", "OBS 다중 송출"),
        ("en", "OBS Multistream"),
        ("jp", "OBS マルチ配信"),
    ] {
        set_language(tag);
        assert_eq!(tr("plugin.title"), expected);
        assert_eq!(tr_cstr("plugin.title").to_bytes(), expected.as_bytes());
        let notice = trf(
            "plugin.retry",
            &[("limit", &5), ("attempt", &"{limit}"), ("seconds", &13)],
        );
        assert!(notice.contains("{limit}") && notice.contains('5') && notice.contains("13"));
        assert_eq!(
            locale(),
            if tag == "jp" {
                "ja"
            } else {
                tag.trim_suffix("-KR")
            }
        );
    }
    assert_eq!(tr("not.registered"), "");
}

#[path = "../../crates/obs-multistream-i18n/compiler/po.rs"]
mod po;

#[test]
fn catalog_parser_rejects_duplicate_keys_malformed_nul_and_missing_messages() {
    assert!(po::parse("msgid \"a\"\nmsgstr \"A\"\nmsgid \"a\"\nmsgstr \"B\"").is_err());
    assert!(po::parse("msgid \"a\"\nmsgstr \"\\u0000\"").is_err());
    assert!(po::parse("msgid \"a\"\nmsgstr \"\"").is_err());
    assert!(po::parse("msgid \"a\"\nmsgstr \"A\"\nmsgstr[2] \"extra\"").is_err());
    let input = "msgid \"a\"\nmsgstr \"Hello \"\n\"world\"";
    assert!(
        po::parse(input)
            .is_ok_and(|dict| dict.get("a").is_some_and(|value| value == "Hello world"))
    );
}

#[test]
fn named_and_qt_tokens_must_survive_an_arbitrary_reordering() {
    assert_eq!(
        po::placeholders("하나 {one} %1 %2"),
        po::placeholders("%2 %1 1 {one}")
    );
    assert_ne!(
        po::placeholders("{version} {version}"),
        po::placeholders("{version}")
    );
    assert_ne!(po::placeholders("%1"), po::placeholders("%2"));
}

#[test]
fn stream_id_warns_about_public_handshake_data_in_every_native_ui() {
    for (lang, term) in [
        (Language::English, "public"),
        (Language::Korean, "공개"),
        (Language::Japanese, "公開"),
    ] {
        for key in ["dock.stream_id", "settings.connection.srt_key_hint"] {
            assert!(
                lang.text(key).to_lowercase().contains(term),
                "missing SRT warning: {lang:?} {key}"
            );
        }
    }
}
