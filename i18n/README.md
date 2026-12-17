# OBS Multistream localization

English · [한국어](README.ko.md)

The Qt dock, Rust plugin and GPUI settings window share one set of catalogs under this directory. Replace the source extension with `.po` and prefix its repository-relative path with `i18n/<locale>/`. For example, [stream commands](../crates/obs-multistream-plugin/src/runtime/commands.rs) have [Korean](ko/crates/obs-multistream-plugin/src/runtime/commands.po), [English](en/crates/obs-multistream-plugin/src/runtime/commands.po) and [Japanese](jp/crates/obs-multistream-plugin/src/runtime/commands.po) catalogs. The [Qt dock](../crates/obs-multistream-plugin/native/presentation/dock.cpp) uses the same layout.

| Directory | PO header | Example locales |
| --- | --- | --- |
| `ko/` | `Language: ko` | `ko`, `ko-KR`, `ko_KR.UTF-8` |
| `en/` | `Language: en` | `en`, `en-US`, unsupported locales |
| `jp/` | `Language: ja` | `ja`, `ja-JP`, `ja_JP.UTF-8`, `jp` |

The plugin reads the OBS language at startup and passes the selected locale to the settings window in `OBS_MULTISTREAM_LOCALE`. A standalone launch checks this variable first, then `LC_ALL`, `LC_MESSAGES` and `LANG`. Restart OBS after changing languages. Unsupported locales fall back to English.

## Add and move messages

1. Use static IDs under `dock.`, `plugin.` or `settings.`. Keep the ID stable when the wording changes but the meaning stays the same. Avoid dynamically constructing IDs.
2. Use `tr("plugin.saved")` in Rust or `translated("dock.start")` in the Qt bridge. For substitutions, use `trf` with named arguments such as `{attempt}` in Rust, and `%1`, `%2` in Qt. Translate complete sentences. Never pass secrets or raw server errors to a translation.
3. Run `python3 scripts/sync_i18n.py --sync` at the repository root. New IDs get an empty translation in every language and a failing exit status until filled in. When a source moves, existing translations and comments move with it. If several files use one ID, the first path in sort order owns the entry.
4. Fill in each `msgstr`. The tool retains unused IDs. Check for removals or renames and update all languages together. Resolve duplicate IDs first.
5. Check the source changes alongside all three catalogs.

```sh
python3 scripts/sync_i18n.py --check
find i18n -name '*.po' -exec msgfmt --check -o /dev/null {} \;
cargo test --locked -p obs-multistream-i18n
```

## File format and validation

Use UTF-8 gettext PO files. Each entry has a singular `msgid` and `msgstr`. Comments and continued quoted strings are supported. Separate entries with blank lines and use JSON-compatible escapes. Plurals, message contexts, `fuzzy` entries, NUL characters and empty translations are rejected. Placeholders may move within a translation but must keep their names and occurrence counts.

The [build script](../crates/obs-multistream-i18n/build.rs) validates the catalogs and embeds static strings in both binaries. Streaming requires no translation files or remote service. Rebuild both binaries after editing the catalogs. [CI](../.github/workflows/tests.yml) checks paths, IDs, placeholders, gettext syntax and tests.
