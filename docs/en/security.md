# Security Review

English · [한국어](../ko/security.ko.md)

[Architecture and ANSSI Review Items](architecture.md#rust-security-review) · [Settings and Credentials](settings.md) · [Reliability](reliability.md)

## Trust Boundaries

The plugin treats server responses, URLs, imported files, existing settings, child process input, and late callbacks as untrusted inputs that require validation. It trusts the administrator-installed OBS binary, the operating system, executables in the plugin directory, and the current user account. The plugin cannot isolate an attacker who holds the same user privileges and can replace executables or read OBS process memory.

| Area | Defenses and Verification |
| --- | --- |
| Credentials | [Secret](../../crates/obs-multistream-credentials/src/domain/record.rs) stores secrets in a `Zeroizing` buffer and redacts `Debug` output. The plugin handles stream keys and passphrases only inside the secure input dialog and the active broadcast attempt. It sends only status values and opaque identifiers to GPUI and to files on disk. The [credential tests](../../tests/credentials/) and [runtime lifecycle tests](../../tests/plugin/credential_lifecycle.rs) verify these behaviors. |
| Key Rotation | The plugin writes a new version to the operating system store and activates it only after reading it back and confirming a match. When it detects a different value for the same reference, it blocks overwriting and automatic deletion. Tests cover cancellation, lookup failure, conflicts, pending deletions, and restarts. No single atomic transaction spans the OS credential store and the filesystem, so a power loss or double fault during a save can leave pending cleanup entries. |
| Profiles | The plugin isolates each profile using a hash of the directory path containing the actual `basic.ini` file together with a random marker. The [atomic save and writer lock tests](../../tests/profiles/profiles.rs) cover duplication, path reuse, symbolic links, and duplicate keys. Restoring a backup that includes the marker to its original path causes the plugin to recognize it as the same profile. |
| IPC and Files | The plugin restricts child executables to paths sibling to the module. It clears the child environment and allows only required variables. It caps each frame at 128 KiB and limits both incoming commands and unsent replies to 16 entries each. When the generation or sequence number changes, the plugin rejects earlier operations. The [transfer file tests](../../tests/settings/transfer.rs) verify rejection of special files, symbolic links, and overwriting existing files. |
| Network | Plaintext transport requires explicit consent. RTMPS validates certificates against the original hostname and the operating system trust roots, and it declines server-requested redirects. When SRT encryption is enabled, the plugin verifies key negotiation and checks the encryption flag on DATA packets, including retransmissions. Even when media is encrypted, the SRT Stream ID can be exposed during the handshake. Do not place secrets in the Stream ID. |
| Resource Exhaustion | The plugin limits RTMP command, AMF0, and chunk input sizes and nesting depth, as well as the SRT retransmission window and NAK throughput. When an output queue fills up, only that destination stops. The [transport tests](verification.md) verify both stalled receivers and explicit rejections. |
| FFI | The [capture bridge](../../crates/obs-multistream-plugin/native/obs/capture.cpp) acquires individual SDK packet references. Transmission and conversion run outside the callback. The [packet lifetime tests](../../tests/obs/capture.cpp) release the original packet first and then run FLV conversion, raw reads, and cancellation concurrently on separate threads. |

Operational logs omit secrets, raw server responses, and entered keys. The plugin treats display names and server addresses in Settings as public information. Configurations where the URL path itself acts as a token are unsupported. The plugin cannot guarantee complete erasure of internal copies created by Qt, protocol libraries, or the operating system. In particular, an RTMP session holds the publish key in its own string. Classify crash dumps and verbose logs as sensitive material.

Diagnostic formatting omits unvalidated draft IDs, device references, names and endpoints. [Destination tests](../../tests/destinations/model.rs) and [recommendation tests](../../tests/settings/workflow.rs) exercise this with synthetic identifiers. The [Twitch URL tests](../../tests/destinations/transfer.rs) also reject a stream key appended to the public application path.

## Transport Dependency Review

[Cargo.lock](../../Cargo.lock) pins the entire dependency graph, and both native builds and CI pass `--locked`. The table below lists the versions in use on 2026-12-18.

| Component | Versions and Selection Rationale | Verification |
| --- | --- | --- |
| [RTMP](../../crates/obs-multistream-rtmp/) | `rtmp-runtime 0.14.1`, `broadcast-core 0.1.2`, and `mio 1.2.6`. Separating protocol state from network I/O lets the plugin close the socket on stop. | Tests verify invalid state transitions, response length and server redirect rejections, cancellation during handshake and writes, and ingest with FFmpeg 8 and 9. |
| [TLS](../../crates/obs-multistream-rtmp/src/tls/) | `rustls 0.23.49`, `aws-lc-rs 1.20.0`, and `rustls-native-certs 0.8.5`. The plugin uses a per-connection provider and safe default protocols. It preserves the target hostname and never substitutes a DNS-resolved IP address. | Tests verify valid temporary CA connections, untrusted roots, hostname mismatches, delayed certificate responses, and prevention of plaintext fallback. |
| [SRT](../../crates/obs-multistream-srt/) | The plugin enables the `std` and `link` features of `srt-runtime 0.14.1`. It owns the UDP socket and timers and draws fresh OS randomness for every connection. | Tests verify plaintext and encrypted ingest against real FFmpeg and libsrt, wrong passphrases, encryption rejection, delayed acknowledgments, and lost packet retransmission. |
| [Addresses and Storage](../../crates/obs-multistream-credentials/) | The crate uses `url 2.5.9`, `zeroize 1.9.2`, `secret-service 6.0.0`, `security-framework 3.7.0`, and `windows-native-keyring-store 1.1.0`. | Tests verify format, length, and server-binding checks, temporary D-Bus and live Secret Service on Linux, and Rust checks targeting Apple and Windows. |
| [Settings Window](../../crates/obs-multistream-settings/) | The window uses `gpui 0.3.0` and `gpui_platform 0.3.0`. It uses `libc 0.2.191` solely for Unix file-open flag constants. | Tests verify rejection of commands outside local IPC, preview and cancellation, same-path contention, and child process termination. |

```sh
cargo install cargo-audit --version 0.23.0 --locked
cargo audit
cargo tree --workspace --locked --features native -e normal,build
cargo tree -p obs-multistream-plugin --locked --features native -e normal,build
```

On December 19, 2026 (KST), an audit against RustSec database [5b2b785](https://github.com/RustSec/advisory-db/commit/5b2b7853b76ff541d8c5af72de0f8b919abed179) checked 680 packages in the lockfile. It reported 0 known vulnerabilities and 5 unmaintained warnings.

- [paste 1.0.15](https://rustsec.org/advisories/RUSTSEC-2024-0436.html) remains in the lockfile, though it does not appear in the dependency tree for the Linux native feature set.
- [ttf-parser 0.25.1](https://rustsec.org/advisories/RUSTSEC-2026-0192.html), [zvariant 5.15.1](https://rustsec.org/advisories/RUSTSEC-2026-0370.html), [zbus_names 4.3.5](https://rustsec.org/advisories/RUSTSEC-2026-0371.html), and [zvariant_derive 5.15.1](https://rustsec.org/advisories/RUSTSEC-2026-0372.html) are transitive dependencies of the Linux GPUI Settings window. The Linux keychain path uses a separate `zbus 6` dependency. Revisit this dependency path when updating GPUI and the accessibility libraries.

The audit checks against published Rust advisories. C++ libraries, OBS, drivers, and undisclosed vulnerabilities require separate review. [CI](../../.github/workflows/tests.yml) re-runs the audit on every change. The project never ignores dependency warnings globally.

## GitHub security checks

### CodeQL

[CodeQL Analysis](../../.github/workflows/codeql.yml) uses [advanced setup](https://docs.github.com/en/code-security/concepts/code-scanning/setup-types) on pull requests, pushes to `main` and manual runs. The workflow applies `security-extended` to Rust, C/C++, Python and GitHub Actions. A separate result category keeps each language's findings visible. The job reads source and Actions metadata and can write code scanning results. Checkout does not persist credentials.

The [CodeQL build modes](https://docs.github.com/en/code-security/reference/code-scanning/codeql/build-options-for-compiled-languages) differ by language. Rust uses `none` with Rust 1.100.1. The analyzer may execute build scripts and procedural macros. C/C++ uses a manual CMake build of the Linux `oms_bridge` target with Qt and the pinned OBS SDK. Code excluded by platform conditionals needs additional review on Windows and macOS. Python and workflow analysis require no build.

Private organization repositories need GitHub Code Security or equivalent Advanced Security coverage. Use the workflow-based setup. [Default setup can disable custom analysis and block uploads](https://docs.github.com/en/code-security/reference/code-scanning/troubleshoot-analysis-errors/results-different-than-expected). The workflow does not change repository entitlements or security settings.

The first scan flagged 31 constant values in Rust test credentials and the protocol configuration of a Python TLS fixture. The [credential fixtures](../../tests/fixtures/credentials.rs) now generate test values at runtime. The [loopback client and server](../../tests/obs/rtmps.py) require TLS 1.2 or newer. [The follow-up scan](https://github.com/TomoriLab/obs-multistream/actions/runs/50191023395) reported zero findings in all four categories. GitHub marked the 32 alerts as fixed. No findings were dismissed and no paths or queries were excluded.

### Dependency Review

[Dependency Review](../../.github/workflows/dependency-review.yml) compares the base and head of each pull request with read-only repository access. It uses the dependency graph API directly, without checking out the proposed code, posting comments or requesting OpenSSF Scorecard results. New vulnerabilities at low severity or higher fail the check for runtime, development and unknown scopes. The summary includes patched versions when available.

[Enable the dependency graph](https://docs.github.com/en/code-security/how-tos/secure-your-supply-chain/secure-your-dependencies/enable-dependency-graph) before the first pull request. A private organization repository also needs Code Security coverage for [dependency review](https://docs.github.com/en/code-security/concepts/supply-chain-security/dependency-review). A successful push workflow does not exercise this pull request check. The workflow enables license checks without defining a project-specific allowlist. Review license compatibility using the [distribution notices](../../THIRD_PARTY.md). The separate [RustSec audit](../../.github/workflows/tests.yml) continues to check the full lockfile, including existing dependencies.

On December 19, 2026 (KST), GitHub recognized 17 manifests in this repository. The [dependency comparison API](https://docs.github.com/en/rest/dependency-graph/dependency-review#get-a-diff-of-the-dependencies-between-commits) reported both additions of `getrandom` to development dependencies in [the credential fixture change](https://github.com/TomoriLab/obs-multistream/compare/67d789c64bb7f0df37f0952953e318297c649f75...96c7263af38eff5d2213b775f404eb0b2ef6a681). It returned no dependency changes for the later hardware test and native workflow update. This verified access and change detection.

The [pinned action](https://github.com/actions/dependency-review-action/tree/bbc44d14a204704ccc493733616cd1e93a0321ec) also ran under Node.js 24 in a disposable environment with a simulated pull request and a loopback API. The action passed the recorded comparison, an empty comparison and removal of a test dependency. It rejected a synthetic low-severity advisory separately in runtime, development and unknown scopes. A simulated HTTP 403 also failed the check. No real pull request was opened. The test did not exercise GitHub's pull request triggers or branch protection.
