# Developing OBS Multistream

English · [한국어](docs/ko/AGENTS.ko.md)

Gemini 4 Neon and GPT-6.3-Astra collaborate as described in [Joint design and implementation](PLAN.md#joint-design-and-implementation).

1. Before planning or implementation, assign concrete deliverables to Gemini 4 Neon. Confirm the model with `agy models` and start its work in parallel. Assign design proposals and test specifications during planning. Have Neon write its assigned Rust code and regression tests during implementation.
   Check Gemini and Codex separately. Switch to `pi` only after confirming that the relevant service has exhausted both its included quota and all existing credits usable for that work. A timeout or a temporary rate limit does not establish exhaustion. Continue Gemini tasks on `continuum-router/gemini-4-neon` and prefer `continuum-router/gpt-6.3-astra` in `pi` for Codex tasks. Follow the [fallback procedure](PLAN.md#model-fallback) and record the actual model and scope.
2. Agree on file ownership and interfaces before editing. Avoid concurrent edits to the same files. Exclude real stream keys, passwords, user profiles and raw broadcast logs from the material supplied to models.
3. Have the other model review each change and its failure paths. Record reproduction steps and test outcomes for changes that affect security or stream lifetime.
4. Distinguish the work Neon authored from the work it reviewed. If a requested model is unavailable, report that and state which tasks used a fallback.

## Structure and verification

Follow the [domain structure and development rules](docs/en/architecture.md). Place new crates under `crates/obs-multistream-<domain>` with a matching Cargo package name. Keep pure domain code free of OBS, Qt, GPUI and unsafe code.

Start a feature or fix with a failing test. Confirm the failure, make the smallest implementation, refactor and rerun the same test. Before finishing, run `cargo fmt-check`, `cargo lint`, `cargo test-all` and `cargo test-release` from the [shared Cargo configuration](.cargo/config.toml).

Keep the native Qt dock in OBS minimal. Use a separate GPUI process for detailed settings. Do not use WebViews or browser-based interfaces. Respect the [native UI design](docs/en/design.md) and [OS keychain boundary](docs/en/settings.md#os-keychain).

Keep tests, reproduction scripts and fixtures under the repository's root `tests/` tree. Put each test in `tests/<domain>/` and register it with `[[test]]` in the crate manifest. Private tests may use `#[cfg(test)]` and `#[path]` to refer to files in the root test tree. Keep test bodies out of production code. Check paths and package metadata with `python3 tests/policy/workspace.py`.

Keep packaging metadata and templates in `packaging/{debian,rpm,arch,macos,windows}/` and `packaging/manifest.toml`. Put generators under `scripts/packaging/` and checks under `tests/packaging/`. Build and validate all five targets on GitHub-hosted runners. macOS supports Apple Silicon only. Windows and Linux support x86_64 and AArch64.

Use Rust 1.100.1 and Edition 2024. Inherit the version, Rust version, edition and Apache-2.0 license from the workspace.

Use `domain/` for business rules and `application/` for use cases inside each domain. Name integration directories by role, such as `obs/`, `keychain/`, `storage/` and `ipc/`. Keep the GUI in `presentation/`.

Store user-facing strings in PO files under `i18n/{ko,en,jp}/`, mirroring the path of each source file. Follow the [translation rules](i18n/README.md). After moving source files, run `python3 scripts/sync_i18n.py --sync` and verify with `--check`.

Write the default Markdown document in English. Keep English entry points at the root and place their Korean editions in `docs/ko/<name>.ko.md`. Use `docs/en/<name>.md` and `docs/ko/<name>.ko.md` for the manuals. The localization guide stays with the catalogs under `i18n/`. Link the editions to each other and keep internal navigation in the chosen language.

Follow the [official NAVER CHZZK logo guide](https://help.naver.com/service/30044/contents/23364?osType=COMMONOS) and [project branding rules](docs/en/design.md#platform-names-and-logos). Display CHZZK as plain text and use generic protocol icons. Review screenshots in the documentation when changing the UI.
