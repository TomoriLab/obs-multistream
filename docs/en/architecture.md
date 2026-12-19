# Domain Structure and Development Rules

English · [한국어](../ko/architecture.ko.md)

[Development plan](../../PLAN.md) · [UI design](design.md) · [Test workflow](../../.github/workflows/tests.yml)

## Domain Boundaries

This project uses the domain-based layout from [Project Structure and Code Organization](https://wikidocs.net/275509). Following [Domain-Driven Design](https://wikidocs.net/275501), design documents, Rust types, and tests use the same terminology consistently. A "broadcast session" is one cycle of the OBS main stream, a "destination" is a target combining a server and policy, and an "attempt" is an individual connection to a destination. An "encoding preset" and an "OBS profile" are distinct concepts.

Divide the codebase by domain first, then divide responsibilities within each domain. Cargo packages and directory names follow the `obs-multistream-<domain>` pattern. Hyphens convert to underscores only when referencing Rust modules. The `domain/` module holds state and invariants, and `application/` handles workflows and combinations of rules. External integrations use names that state their role directly inside the relevant domain. Do not create empty layers.

| Package | Responsibility | Key Paths |
| --- | --- | --- |
| [obs-multistream-streaming](../../crates/obs-multistream-streaming/src/) | Start, stop, and retry state transitions and broadcast generations | `domain/controller.rs`, `application/group.rs` |
| [obs-multistream-destinations](../../crates/obs-multistream-destinations/src/) | Destinations, presets, URLs, import validation, and IPC wire formats | `domain/`, `ipc/wire.rs` |
| [obs-multistream-encoding](../../crates/obs-multistream-encoding/src/) | Hardware selection, sharing rules, FLV and MPEG-TS, upload and video encoder session limits | `domain/`, `application/capacity.rs` |
| [obs-multistream-recommendations](../../crates/obs-multistream-recommendations/src/) | CHZZK, YouTube, CI.ME, and Twitch recommendations and simulcast budgets | `domain/platforms/`, `domain/rendition.rs`, `domain/admission.rs` |
| [obs-multistream-credentials](../../crates/obs-multistream-credentials/src/) | Credential formats, registration, lookup, deletion, and OS-specific storage | `domain/`, `application/`, `keychain/` |
| [obs-multistream-profiles](../../crates/obs-multistream-profiles/src/) | Profile identifiers, revision numbers, single writer, and atomic saves | `domain/document.rs`, `storage/file.rs` |
| [obs-multistream-rtmp](../../crates/obs-multistream-rtmp/src/) | RTMP publishing and response limits, TLS verification, and cancellation | `domain/`, `rtmp/`, `network/`, `tls/` |
| [obs-multistream-srt](../../crates/obs-multistream-srt/src/) | SRT caller connections, authentication and retransmission, and send deadlines | `domain/`, `srt/`, `network/` |
| [obs-multistream-plugin](../../crates/obs-multistream-plugin/) | OBS module and runtime lifecycle, native dock, and worker composition | `src/obs/`, `src/runtime/`, `src/ipc/`, `src/keychain/`, `native/` |
| [obs-multistream-settings](../../crates/obs-multistream-settings/src/) | Editing drafts, pre-start Review, native window, and portable files | `application/`, `presentation/`, `ipc/`, `storage/` |
| [obs-multistream-i18n](../../crates/obs-multistream-i18n/) | PO validation, embedded catalogs, and language selection | `compiler/`, `src/domain/`, [Root i18n](../../i18n/README.md) |

Apply [Single Responsibility and Dependency Inversion](https://wikidocs.net/347333). Domains never reference libobs, Qt, GPUI, or keychain implementations. When external behavior is required, the consuming domain defines a narrow interface. For example, the controller requests output start and cancellation, and an adapter returns the result and cleanup completion for that attempt. Domain tests replace the adapter with a mock output. The plugin holds final authority over encoder allocation and live streaming state.

### Platform-Specific Recommendations

Place platform-specific rules in `chzzk.rs`, `cime.rs`, `twitch.rs`, and `youtube.rs` under [`domain/platforms/`](../../crates/obs-multistream-recommendations/src/domain/platforms/). Maintain tests with matching names in [`tests/recommendations/platforms/`](../../tests/recommendations/platforms/). The `domain/rendition.rs` module defines shared output formats, and `domain/admission.rs` handles policies for combining multiple platforms. The [Recommendations use case](../../crates/obs-multistream-settings/src/application/recommend.rs) in the Settings domain evaluates candidates against the OBS output and applies them to the draft.

## Separation of the Qt Dock and GPUI

The `obs_frontend_add_dock_by_id` function in the [OBS Frontend API](https://docs.obsproject.com/reference-frontend-api) takes a QWidget. Keep the OBS-owned Qt dock and open detailed Settings in a separate process using [GPUI](https://gpui.rs/). Do not nest the [GPUI event loop](https://gpui.rs/docs/concepts/contexts/) and the OBS main loop on the same thread. Apply the following boundaries from [UI Design](design.md).

1. Launch the verified executable from its installation path directly only when the user opens Settings. Do not use shells, PATH lookups, local HTTP servers, browsers, or webviews. Open at most one instance per OBS process, and activate the existing window on repeat requests. Terminate the process when the last window closes, including on macOS.
2. Pass only the required communication handles to the child process. Use standard input and output pipes on Windows, and use directional Unix socket pairs on macOS and Linux. Limit each frame to 128 KiB. Cap pending commands and responses at 16 each. Do not create open ports or global socket paths. Block only Settings when a protocol version mismatch occurs.
3. Include the request ID, profile generation, settings version, command scope, and destination ID in every message. Enforce upper bounds on message sizes and queues. Reject unknown commands and stale requests. Consume a start approval once, and invalidate it on full stop, profile switch, or child exit. Retain only the latest value for status notifications.
4. Only the plugin saves the active profile and accesses the keychain. GPUI reads and writes only portable files explicitly selected by the user. Requests from GPUI to register or replace a credential open a native secure input dialog on the OBS side. Never send raw keys, tokens, passwords, or keychain references to GPUI, IPC, command-line arguments, environment variables, or logs. Report only registration status and sanitized operation results to the Settings window.
5. Stopping from the dock never waits for child responses, file I/O, or network I/O. Child failures affect only unsaved drafts and pending requests. When the parent exits, it closes the communication channel and terminates the child. Reopening Settings requests the latest snapshot.

## Documentation

English is the default. Keep the repository entry points in the root and their Korean editions under `docs/ko/`. Write manuals as `docs/en/<name>.md` and `docs/ko/<name>.ko.md`. Keep both editions of the [localization guide](../../i18n/README.md) in `i18n/`, next to the catalogs. Reuse images in `docs/screenshots/` and `docs/design/`.

The language link below each title switches to the corresponding document. Other links keep the reader in the selected language. [Documentation tests](../../tests/test_documentation.py) verify file pairs, local links and section anchors. The settings tests pass both JSON examples through the plugin's strict decoder.

## Test-Driven Development

1. **Red.** Choose one observable behavior and write a test first under `tests/<domain>/` at the repository root. Make it fail at the real entry point and confirm the failure matches the expected cause. Reproduce regression fixes against the pre-change code.
2. **Green.** Add the minimal implementation that passes the failing test. Verify boundary values, error paths, and cancellation outcomes together.
3. **Refactor.** Clean up names, ownership, and duplication, then rerun the same test and the full workspace checks. Record the failure cause, verification commands, and any unexecuted live-hardware tests separately in the PR.

Manage [tests](../../tests/) under `tests/<domain>/` at the repository root. Connect public APIs through `[[test]]` entries in each package. Reference private implementations only through `#[cfg(test)]` and `#[path]`. Run [virtual clock and streaming control](../../tests/streaming/), [recommendation boundary values](../../tests/recommendations/), and [live ingest and fault injection](../../tests/obs/) separately.

## Cargo and GitHub Actions

Following [PSBoot's root configuration](https://github.com/psboot-dev/psboot/blob/8f4b7a9c44e5f76b21e29207f7a235c44d47786d/.cargo/config.toml), define workspace check aliases and the relative `OBS_MULTISTREAM_FIXTURES` path in [.cargo/config.toml](../../.cargo/config.toml). Run these commands from the repository root or any subcrate in accordance with [Cargo configuration discovery](https://doc.rust-lang.org/cargo/reference/config.html). PSBoot's WinPE linker and entry-point options do not apply to the OBS plugin.

```sh
cargo fmt-check
cargo lint
cargo test-all
cargo test-release
```

The [test workflow](../../.github/workflows/tests.yml) runs on push, pull request, and manual dispatch. On [GitHub-hosted runners](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) running `ubuntu-latest`, `ubuntu-26.04-arm`, `windows-latest`, `windows-11-arm`, and `macos-latest`, it verifies the Rust host and version 1.100.1, then executes the same four commands. On Linux, it runs the [package name check](../../tests/policy/workspace.py). The workflow grants read-only permissions and does not persist checkout credentials. Standard pull requests never receive streaming credentials or live-hardware access.

The [native workflow](../../.github/workflows/native.yml) prepares the OBS SDK and Qt on all three operating systems, builds the OBS module and GPUI settings application in debug and release mode, and stages each profile in a separate directory. The [native loader check](../../tests/obs/load.py) opens each staged module and verifies its name, libobs API version and required symbols. On macOS, the workflow also checks each Info.plist and the arm64 architecture of both executables. The [packaging tools](../../scripts/packaging/) render [templates](../../packaging/) into a temporary directory. [Distribution tests](../../tests/packaging/) check the actual packages before upload. OBS host initialization and stream startup run in separate integration tests. Both `cargo native` and `cargo native-release` use the same feature set. Refer to [Rust 1.100.1 Usage Standards](rust.md) and [Build Instructions](build.md) alongside this section.

## Rust Security Review

Conduct reviews using the rule numbers from the [ANSSI Rust Security Guide v1.0](https://messervices.cyber.gouv.fr/documents-guides/anssi-guide-programming_rules_to_develop_secure_applications_with_rust-v1.0.pdf). Distinguish mandatory rules from recommendations, and record review items that automated checks cannot replace.

| Rules | Application and Verification |
| --- | --- |
| R1-R6 | Use the Rust 1.100.1 toolchain, default build profiles, rustfmt, and Clippy. A human reviews the diff for every automated fix. |
| R7-R8 | Review dependency changes, versions, and RustSec advisories before adding external crates. Use the [lockfile](../../Cargo.lock) and audit [direct and transitive dependencies](security.md). |
| R10-R16 | Prohibit unsafe in domain crates. Widen arithmetic types or handle bounds explicitly. Return failures through types and test boundary values. Block panic, unwrap, expect, and unchecked indexing outside tests with Clippy. |
| R17-R28 | Audit memory leaks, sensitive buffer zeroization, panics in Drop, and reference cycles. Do not assume Drop alone preserves security on exit or crash. Manual Send and Sync implementations require a written thread-safety rationale. |
| R32-R51 | Confine FFI to `obs/` inside the plugin crate. Review C-compatible types, pointer lifetimes, null and invalid enum values, callback conventions, reference acquisition and release, and panic boundaries. Never export Rust-owned objects as C values. Changes must pass real OBS load, cancellation, and unload tests. |
