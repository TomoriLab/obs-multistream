# Rust 1.100.1 Usage Standards

English · [한국어](../ko/rust.ko.md)

The [toolchain](../../rust-toolchain.toml) pins Rust `1.100.1`, and the [workspace](../../Cargo.toml) `rust-version` field specifies the full patch version. The project uses Rust edition 2024 and dependency resolver 3. Rustup selects the toolchain automatically inside this repository. You do not need to change the global default version.

The codebase uses standard library APIs stabilized in [Rust 1.100.0](https://blog.rust-lang.org/2026/11/12/Rust-1.100.0/). [1.100.1](https://blog.rust-lang.org/2026/11/27/Rust-1.100.1/) fixed an issue where the compiler failed to infer `Iterator` implementations for some types. The codebase adopts new features when they clarify lifetimes and failure handling or reduce duplication.

| Location | Applied API and Rationale |
| --- | --- |
| [OBS paths](../../crates/obs-multistream-plugin/src/obs/frontend.rs) and [AVC headers](../../crates/obs-multistream-plugin/src/obs/publish.rs) | Register deallocation of libobs-allocated buffers with `std::mem::DropGuard`. The same release path runs even if UTF-8 validation or header processing fails. |
| [Profile storage](../../crates/obs-multistream-profiles/src/storage/file.rs) and [export](../../crates/obs-multistream-settings/src/storage/mod.rs) | Register cleanup immediately after creating a temporary file. After publishing the target file, distinguish the temporary name to clean up from the published name. |
| [Address normalization](../../crates/obs-multistream-destinations/src/domain/endpoint.rs) | Apply `trim_prefix('[')` and `trim_suffix(']')` to a validated host to remove only one pair of IPv6 brackets. |
| [Queue budget](../../crates/obs-multistream-plugin/src/application/buffer.rs) | Use `AtomicUsize::try_update` and `checked_add` to handle concurrent reservations and overflow. Release the first reservation when the second reservation fails. |
| [SRT transmission](../../crates/obs-multistream-srt/src/network/mod.rs) | Validate MPEG-TS packet boundaries with `as_chunks::<188>()`. Reject partial packets before transmission. |
| [Shutdown handling](../../crates/obs-multistream-plugin/src/obs/media.rs) | Reclaim only finished tasks with `HashMap::extract_if`. Reclaiming does not wait for connection cleanup on other destinations to finish. |
| [Concurrent reservation tests](../../tests/plugin/queue.rs) | Use `Vec::from_fn` to give each queue a separate sender-receiver pair while sharing the same total budget. |

## Boundaries and Checks

Domain crates and general integrations inherit the workspace `unsafe_code = "forbid"` setting. The plugin crate defaults to `deny` and allows explicit exceptions only under [obs/](../../crates/obs-multistream-plugin/src/obs/). Use Rust 2024 `#[unsafe(no_mangle)]`, `unsafe extern "C"`, and individual `unsafe` blocks, and document the caller, target pointers, ownership, and deallocation conditions. Handle errors from external input through return values. Verify native builds that include macros and FFI separately.

```sh
rustc -vV
cargo fmt-check
cargo lint
cargo test-all
cargo test-release
cargo clippy --workspace --locked --all-targets --features native -- -D warnings
cargo test --workspace --locked --features native
```

When upgrading the Rust version, update the toolchain, workspace, metadata checks, the [domain](../../.github/workflows/tests.yml), [native](../../.github/workflows/native.yml) and [CodeQL](../../.github/workflows/codeql.yml) workflows, and this document in a single change. For separate `Cargo.lock` updates, verify the difference between direct and transitive dependencies. Repeat [host-specific builds](build.md) and [dependency review](security.md) before release.
