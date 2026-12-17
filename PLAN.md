# OBS Multistream v1 development plan

English · [한국어](docs/ko/PLAN.ko.md)

Target OBS Studio 33.0.3 and Rust 1.100.1. Evaluate **stream continuity first, hardware encoding second and resource use third**. The [verification report](docs/en/verification.md) records implementation and test coverage separately for each operating system.

## User controls

- Mix linked and independent streams in the same profile. Choose separately whether each linked destination should start with OBS. New destinations have auto-start disabled.
- Use RTMP, RTMPS and SRT caller together. Use H.264 and AAC by default. Keep encryption enabled if certificate or password verification fails.
- Support shared presets, per-destination resolutions, bitrates and mixer tracks, and reuse of compatible main-stream encoders. Record the [hardware paths](docs/en/encoding.md) for each platform.
- Provide a [Qt dock and a GPUI settings window](docs/en/design.md), [preflight checks and partial startup](docs/en/features.md), and [CHZZK, CI.ME, Twitch and YouTube recommendations](docs/en/platforms.md). Editing settings leaves running encoders unchanged.

## Architecture

```text
OBS program video and audio mixer
  └─ Hardware H.264 and AAC pool or compatible main-stream encoders
       └─ libobs encoded packet references → bounded queue per destination
            ├─ FLV and RTMP → TCP or rustls
            └─ MPEG-TS and SRT → UDP

OBS frontend events and Qt dock ─┐
GPUI settings ↔ private IPC ─────┴─ Rust controller ↔ profile store and OS keychain
```

The [OBS module](https://docs.obsproject.com/reference-modules) is a Rust `cdylib`. Limit C++ to the SDK boundary, device discovery, Qt widgets and host resolution. Separate streaming rules from external integrations [within each domain](docs/en/architecture.md). All tests live under the root [tests/](tests) directory. [Translation catalogs](i18n/README.md) mirror the source tree.

## Stream lifetime and safety

1. The [controller](docs/en/output-control.md) checks the profile generation, command sequence and connection attempt. Delayed callbacks or credential replies from previous attempts cannot open a new connection.
2. Block linked streams when OBS stream delay is enabled or active. Stopping the main stream stops only linked destinations. Switching profiles or scene collections drains all plugin outputs.
3. [Resource limits](docs/en/encoding.md) include running encoders and reservations for retries. Defer a new destination if it exceeds the bandwidth or video session budget.
4. If a slow destination fills its queue, stop only that destination. Keep [regression tests](docs/en/reliability.md) for late RTMPS publication after cancellation and the crash during SRT shutdown reproduced with the built-in outputs. Test shared OS and driver failures separately.

## Credentials and communication

Use the [OS keychain](docs/en/settings.md#os-keychain). Bind credentials to a destination, protocol and address. Require new approval after a change. Keep keys and passwords out of GPUI, configuration files, exports, command lines and diagnostics. The [security review](docs/en/security.md) covers protection in memory and in transit, file locks and external dependencies.

## Implementation and acceptance criteria

| Stage | Acceptance criteria | Evidence |
| --- | --- | --- |
| Domains and storage | Reproduce failures and test state transitions, encoder sharing, input validation, profile isolation, credential rotation and recovery. | [Domain tests](.github/workflows/tests.yml) |
| Native integration | Load the actual module. Verify the dock, settings window, locales and restart after forced termination. | [Native builds](.github/workflows/native.yml) · [Run instructions](docs/en/build.md) |
| Transport and fault isolation | Receive and decode all three protocols. Verify cancellation, delays, failed authentication, congestion and reconnection. | [Receiver tests](tests/obs) |
| Performance and endurance | Compare CPU, RSS and session count on the same build. Check long-running streams and recording, then ensure repeated starts and stops release all resources. | [Reliability criteria](docs/en/reliability.md#release-tests) |
| Distribution | Verify OBS loading, keychain access and hardware encoding on each OS. Check signing, notarization, notices and source availability. | [Platform coverage](docs/en/verification.md) · [Distribution requirements](THIRD_PARTY.md) |

### Mixed-output test

Run the OBS main stream, linked RTMP and RTMPS, independent SRT and a local recording in one process. Check video dimensions, frame counts, DTS gaps and test tones for each audio track at the receivers. Stop the main stream and verify that both linked outputs stop while SRT continues. Test shared settings, separate tracks, direct reuse of the main encoder and OBS stream delay. Delay or disconnect a receiver and compare connection counts and timestamps at all unaffected receivers.

## Joint design and implementation

Gemini 4 Neon and GPT-6.3-Astra agree on interfaces and file ownership before editing. When one model writes code and tests, the other reviews failure paths against actual build and receiver results. Exclude real stream keys, user profiles and raw OBS logs from model inputs.

| Area | Gemini 4 Neon | GPT-6.3-Astra |
| --- | --- | --- |
| Streaming | Write state transitions, budget checks, MPEG-TS packetization and regression tests. | Integrate the OBS entry points, hardware encoder pool, packet references, cancellable transport and controller. |
| UI and data | Implement the settings editor, portable format and input validation. Review the workflow. | Verify the minimal Qt dock, GPUI lifetime, IPC, profiles and localization boundaries. |
| Security and testing | Write checks for key rotation and storage failures, inject faults and measure receiver behavior. Review FFI and transport. | Review keychain and profile access, transport bounds and packet lifetimes. Run hardware tests, CI checks and packaging. |

### Model fallback

Quota includes the service's existing usable credits. Check each service separately and switch only when both the included allowance and those credits are exhausted. Timeouts and temporary rate limits do not qualify. This permission covers existing credits and does not authorize new purchases.

| Service | Check in `pi` | Continue the assignment |
| --- | --- | --- |
| Gemini through `agy` | `pi --list-models neon` | Use Gemini 4 Neon. The model listed on December 18, 2026 was `continuum-router/gemini-4-neon`. |
| Codex | `pi --list-models astra`, then `pi --list-models` if needed | Prefer `continuum-router/gpt-6.3-astra`, verified in the catalog on December 18, 2026. Use an available alternative if needed and record its name. |

Refresh the catalog with `pi update --models --no-approve` before checking availability. A catalog entry alone does not verify inference access.

Run `pi --model <provider/model> --no-session --no-tools --no-mcp --no-context-files --no-skills -p` from a private temporary directory outside the project with a sanitized task description and only the required code. Exclude account data, keys, profiles and raw logs. Record the actual model and scope of the handoff. Keep the same tests, review process and repository permissions.

A human must review each change and its verification results before merging.
