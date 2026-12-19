# OBS Multistream 0.1.0 verification report

English · [한국어](../ko/verification.ko.md)

[Build instructions](build.md) · [Reliability criteria](reliability.md) · [Hardware encoding](encoding.md) · [Security review](security.md)

Tests ran on December 18–19, 2026, Korea Standard Time. Network tests used a private loopback network, temporary OBS profiles, test certificates and synthetic keys. They do not measure platform account approval, viewer playback quality or public network conditions.

## Coverage

| Platform | Verified locally or on GitHub Actions | Still to verify |
| --- | --- | --- |
| Linux x86_64 | Release build on Ubuntu 26.04 with the OBS 33.0.3 SDK and Qt 6.10.2. Module loading, reception and decoding on Debian forky/sid with OBS 33.0.3, Qt 6.11.2 and FFmpeg 9.1. | Production accounts, complex game scenes, sustained WAN streaming, multi-GPU setups and physical VAAPI devices |
| Windows x64 MSVC | Native debug and release builds, GPUI settings tests, staged DLL, exported symbols and OBS 33 ABI | Running OBS on Windows, Credential Manager access, D3D11 rendering, NVENC, QSV, AMF and signing |
| macOS on Apple Silicon | Native debug and release builds with the Metal toolchain, settings tests, arm64 checks on both binaries, Info.plist validation, module loading and OBS 33 ABI | Running OBS on Apple Silicon, Keychain access, Metal rendering, VideoToolbox, signing and notarization |

The Linux machine has an Intel Core i9-14900K with 32 logical CPUs and a GeForce RTX 5080 with driver 620.85.02. OBS rendered synthetic scenes with Mesa software rendering on a virtual display and encoded H.264 on the physical NVENC device. CPU usage may differ from a desktop with GPU compositing.

| Linux release artifact under test | SHA-256 |
| --- | --- |
| `obs-multistream.so` | `9d705b1d40169edd2694cc79a8d388d864136b5ded176f5b978856cd23b1a04b` |
| `obs-multistream-settings` | `7234cc77c7120588f6d630f8d0089529ae5e3fffbf81bbe83164b40e3cc7d9f6` |

### Offline rebuilds

A clean Ubuntu 26.04 build from the [d220012 source tree](https://github.com/TomoriLab/obs-multistream/tree/d22001206534c4e2e089f3188441abd75e691d8b) with the locked dependencies and networking disabled reproduced the Linux module byte for byte. The GPUI executable had the same ELF `.text` section but a different hash. Its dependency path through `zed-xim` uses [aHash compile-time randomness](https://github.com/tkaitchuck/aHash/blob/36f6c8a5ddea73ddbb1b9a5db770211c171b0739/src/random_state.rs#L86-L103).

Two further clean builds with the same disposable [`CONST_RANDOM_SEED`](https://github.com/tkaitchuck/constrandom/blob/b6876593f065c19478dd0a5da214c8d249b2755f/README.md#L19-L23) produced identical packages. The project does not set a fixed seed. The hashes above identify the original tested files. A fresh default build of the settings executable can have a different hash.

### Native builds on GitHub Actions

[Native builds](https://github.com/TomoriLab/obs-multistream/actions/runs/50390776557) compiled the OBS plugin and the GPUI application for all three targets at [b94ae9f](https://github.com/TomoriLab/obs-multistream/commit/b94ae9ffe91c5883f3b62cd66473bfdc122009c8). Each runner staged separate debug and release packages and ran the [ABI check](../../tests/obs/load.py) on both. The check opens the binary, reads the plugin name and API version and resolves the required symbols. Only the Linux integration tests launched a full OBS instance. The Windows and macOS runners did not invoke `obs_module_load`.

## Automated tests

- Rust 1.100.1 passed `cargo fmt-check`, `cargo lint` and Clippy across all native targets. The default debug and release runs passed 272 tests each. Native debug and release runs passed 308 each. The same cases run in multiple configurations.
- Three tests require an external test environment, with two more when building native features. Separate runs covered [RTMP and TLS](../../tests/rtmp/loopback.py), [SRT](../../tests/srt/loopback.py), [Secret Service](../../tests/credentials/linux-secret-service.sh), the [settings window and parent process](../../tests/settings/launch.rs) and [GPUI input and saves](../../tests/settings/native_ipc.rs).
- Native tests exercised the Qt dock, name resolution, CUDA and VAAPI device enumeration and [encoder callback lifetime](../../tests/obs/test-capture.sh). Callback tests ran under AddressSanitizer and UndefinedBehaviorSanitizer. Linux credential tests used a private D-Bus session and GNOME Keyring.
- Python discovery covered 24 packaging, SDK, Git ignore, workflow and documentation tests, 122 tests for the OBS harness and six [file dialog and IPC tests](../../tests/settings/test_native_transfer.py). [Per-platform trace tests](../../tests/obs/test_platform_media.py) match each video encoder to its intended output regardless of log order.
- Catalog checks covered 478 messages per language across 72 PO files. In English, Korean and Japanese, the settings window retained the selected GPU after save, forced termination, restart and a clean exit from OBS.
- [Rust domain tests](https://github.com/TomoriLab/obs-multistream/actions/runs/50390776486) passed on Linux, Windows and Apple Silicon. [CodeQL](https://github.com/TomoriLab/obs-multistream/actions/runs/50390776522) reported zero findings in its four categories. `actionlint` checked all four workflows. [Dependency Review](security.md#dependency-review) runs only on pull requests, so the push did not exercise it.

The [FLV clock test](../../tests/encoding/flv.rs) and [RTMP peer test](../../tests/rtmp/protocol.rs) inject timestamps at the extended 24-bit field threshold, at eight hours and across the 32-bit wrap. The peer reassembles multi-chunk video and checks the timestamps in the resulting FLV tags. The endurance test below measures actual elapsed time separately.

### Native file dialogs

Delaying the synthetic GPUI window by 1.8 seconds reproduced the missing save dialog reported by the [Linux job](https://github.com/TomoriLab/obs-multistream/actions/runs/50395616176/job/155484704104). The [driver](../../tests/settings/native_transfer.py) now waits for the review screen and a single portal request before changing profiles. It sends the late response to a separate path and checks that the file is still absent after the app exits. On Ubuntu 26.04 the repeat run passed five normal starts, three delayed starts and a release build. Each run used a private Xvfb display and D-Bus session.

## Platform profiles

The [platform fixtures](../../tests/obs/platform_media.py) configure OBS and send H.264 High and AAC-LC to local RTMPS receivers. FFmpeg decoded each stream. The table lists target video rates and audio rates measured from the received packets. Each run covered at least six seconds. The test checked CBR, preset, B-frames and Look-ahead in the NVENC log and keyframe times in the recording. The 4K cases test a 4K output with a synthetic source.

| Profile | Received video | Video kbps | AAC kbps | Keyframes | NVENC |
| --- | --- | ---: | ---: | --- | --- |
| CHZZK | 1080p60 | 8,000 | 192 | 1 s | P4, ultra-low latency, B0 |
| YouTube | 1080p60 | 17,000 | 128 | 2 s | P4, B2 |
| CI.ME Premium | 1080p60 | 8,500 | 320 | 1 s | P4, B2 |
| CI.ME 4K Stable | 2160p60 | 25,000 | 320 | 1 s | P5, single pass, B0 |
| CI.ME 4K Balanced, Quality and Maximum | 2160p60 | 28,000 · 32,000 · 35,000 | 320 | 1 s | P6, quarter-resolution two-pass, B2 |
| Twitch | 1080p60 · 720p50 · 720p25 | 6,000 · 4,500 · 3,000 | 96 | 2 s | P5, B2 |

All tests kept the OBS audio format at 48 kHz stereo. YouTube recommends 44.1 kHz. Configure CI.ME Standard with Amazon IVS Multitrack Video or Twitch Enhanced Broadcasting on the OBS main stream. See [platform requirements](platforms.md).

Starting Twitch and then YouTube at 1080p60 kept separate video and audio settings at both RTMPS receivers. The first receiver observed only one publication across the second destination's startup.

The `platforms` scenario ran all four 1080p60 profiles at once. It started CHZZK first and then added YouTube, Twitch and CI.ME Premium. Each local TLS receiver accepted one publication and decoded its own stream. Their target video and audio rates totaled 40,236 kbps before transport overhead. Distinct encoding settings required four NVENC sessions and four AAC encoders. This test does not establish account eligibility for simulcasting.

One CI.ME 4K Balanced trial ended with a broken pipe on the TLS test relay after Stop All. The [relay](../../tests/obs/rtmps.py) now distinguishes a publisher socket closed by an explicit stop after publication from a failure during the broadcast. Receiver failure, failure before stop and undecodable media still fail the test. The 28,000 kbps case passed three repeats with the same module.

## Encoder sharing and fault isolation

- At the configured maximum of 32 RTMPS destinations with identical 720p30 settings, all 32 receivers published once and decoded H.264 and AAC. The plugin used one NVENC session and one AAC encoder. All rows reported zero drops. OBS RSS at the sample was 763,768 KiB, including the host. This was a short capacity check on loopback.
- Three destinations using RTMP, RTMPS and SRT with matching settings shared a single additional video encoder and one AAC encoder. Selecting a different mixer track added only a second AAC encoder. The receivers identified the expected 440 Hz and 880 Hz tones.
- With one video session and a 9,384 kbps budget, the third stream was held when its video settings differed. Matching settings still exceeded a 9,383 kbps budget. The same stream started at exactly 9,384 kbps. Main and plugin encoders are accounted for separately.
- The [three-receiver test](../../tests/obs/pressure.py) reset one connection and stopped reading from another. The healthy receiver connected once and recorded 632 video packets with a maximum DTS gap of 34 ms. The disconnected destination published again after 2.10 seconds. Only the slow destination stopped due to congestion.
- Releasing a delayed TLS handshake after Stop All produced no publication or media. A hostname mismatch caused no plaintext fallback. When a shared encoder's first consumer stopped before the second TLS handshake completed, the second destination still received decodable audio and video.
- Two linked destinations reused the main H.264 and AAC encoders and opened one additional video encoder for independent SRT. Stopping the main stream stopped both linked outputs and kept SRT running. Enabling OBS stream delay blocked linked connection attempts.
- [SRT shutdown](../../tests/obs/srt-stop.py) passed nine cases covering normal and encrypted sessions, loss, incorrect secrets, silence, exit, cancellation and late responses. [Repeated RTMPS and SRT cancellation](../../tests/obs/cancel-cycles.py) produced zero late publications in 100 cycles and 200 canceled connections. After invoking Stop All from the OBS Tools menu, p95 acknowledgment was 15.3 ms and p95 time to idle was 164.1 ms. The longest drain was 175.3 ms. File descriptor count stayed level relative to cycle four.
- The [start/stop test](../../tests/obs/cycles.py) completed 100 RTMP and SRT cycles. The longest drain was 0.417 s. The test confirmed that the default Cancel button retained the synthetic credential and explicit removal cleared it. All output and encoder creation counts matched their destruction counts. Open file descriptors remained at 63. OBS RSS increased by 13.1 MiB between cycles 10 and 100. RSS includes the host, drivers and allocators, so matched handle counts alone cannot rule out memory growth.
- A [late-join probe](../../tests/obs/joins.py) joined an existing RTMP stream, forced a connection reset, waited for a new publication and used the individual Stop button in the OBS dock. A 205-second trial with main encoder reuse, encrypted SRT and recording completed four cycles and eight publications. The longest time from clicking Stop in the dock to idle was 0.391 s. The three protected destinations stayed live. The single additional video encoder was released at shutdown.

### Hardware encoder refusal

The [NVENC rejection test](../../tests/obs/hardware.py) started the OBS main stream and one independent 720p30 destination. The next destination requested 128×72 H.264, below the supported minimum on this RTX 5080. The driver returned `NV_ENC_ERR_INVALID_PARAM` during encoder initialization. This tested a device rejection separately from the configured session and bandwidth limits.

In three runs, the rejected destination opened no TCP connection and did not retry or fall back to software. The two existing NVENC session IDs stayed the same. The independent receiver's largest video DTS gap was 34 ms in all three runs. After correcting the resolution to 1280×720 and explicitly starting the destination, it shared the active plugin encoder. Each receiver accepted a single publication. A follow-up run also left the corrected destination idle for 2.5 seconds before the explicit start. No TCP connection or start attempt occurred during that interval. The test did not exhaust the physical session limit.

### Credential checks during reconnect

In the [retry test](../../tests/obs/keychain.py), two RTMP destinations shared one video encoder. One used a saved key in a temporary GNOME Keyring and the other used a session key. The test reset the first connection and waited for the plugin to enter the retry state.

- **Keyring lock** — The first destination reconnected once with the approval for the current broadcast. The other connection kept receiving media. After Stop All, a manual start failed at the locked keyring without a new connection.
- **OBS profile switch** — Switching to a second synthetic profile released the old outputs and NVENC session. A new settings process reported a new profile generation with no inherited destinations. Neither receiver saw a second publication.
- **OBS exit** — Quitting during the pending retry closed both outputs without a second connection. All seven clips across the three cases decoded. The generated key did not appear in the inspected OBS log, IPC reports or JSON and INI settings.

These tests used an isolated Linux D-Bus session. They did not exercise desktop account switching or the Windows and macOS credential stores.

### Sustained receiver faults

The [isolation test](../../tests/obs/isolation.py) restricted one destination at a time to 10% of its nominal media rate for 300 seconds, then blocked reads for 60 seconds. The affected RTMP, RTMPS and SRT outputs stopped after 10.320 s, 10.722 s and 2.105 s respectively. Each resumed after a manual start. The main stream and a healthy destination stayed connected throughout, each reporting 33,666 frames. All 20 retained clips decoded.

SRT transmitted 1.215 times its nominal byte budget during the feedback outage, including headers and retransmissions. The receiver blocked 224 ACK/NAK packets. Original payload accounted for 0.975 times the target rate. Seven pairs of marked samples covered the initial state, rate limits and blackouts. Across 1,589 matched frames, the healthy output added no missing or duplicate frames. The worst p95 A/V offset was 14 ms on the main stream and 9 ms on the healthy output. The largest presentation interval in the matched samples was 34 ms.

### Audio and video synchronization

The [synchronization fixture](../../tests/obs/markers.py) embeds frame numbers and timed flashes with a matching audio pulse. All four receivers delivered the same 1,024 frames in the overlapping interval, without added losses or duplicates relative to the main stream. The p95 absolute A/V offset was 4 ms for the main stream, 9 ms for RTMP, 9 ms for RTMPS and 4 ms for encrypted SRT. These values measure synchronization within the received media. End-to-end viewer latency requires a separate measurement.

An earlier build rounded the FLV composition offset and the decode timestamp against different origins. In a 30 fps clip, each RTMP receiver saw 341 intervals of 32 ms and 341 of 35 ms. The maximum full-clip interval in a separate run was 101 ms. The [corrected clock](../../crates/obs-multistream-encoding/src/domain/flv.rs) now quantizes both timestamps relative to the first packet, then computes their difference before wrapping the wire timestamp. In the repeat test, each RTMP stream had 721 intervals of 33 ms, 360 of 34 ms and a single 67 ms gap at shutdown. The maximum interval inside the common comparison window was 34 ms on all four outputs. The original 100 ms full-clip limit still applies.

Two runs before the clock fix also exceeded the 50 ms A/V target. Both the main OBS stream and SRT measured p95 offsets of 54 ms in one run and 56 ms in the other. The FLV change affects only RTMP and RTMPS, so it does not explain those offsets. During the next three trials, a second OBS instance repeatedly started and stopped streams. Each comparison covered 1,024 frames without extra losses or duplicates. The table gives the p95 absolute A/V offset in milliseconds.

| Repeat | OBS main | RTMP | RTMPS | Encrypted SRT |
| --- | ---: | ---: | ---: | ---: |
| 1 | 8 | 13 | 13 | 7 |
| 2 | 9 | 4 | 4 | 9 |
| 3 | 13 | 18 | 18 | 13 |

## Eight-hour streaming and recording tests

The current harness compares one `nvidia-smi encodersessions` report with a separate session count for each GPU. If another process starts or stops an encoder between queries, the totals can disagree. Treat that sample as inconclusive and rerun the test with other GPU sessions held steady. A mismatch alone does not prove an encoder leak.

Two [endurance tests](../../tests/obs/endurance.py) used the same Linux module and physical GPU. They overlapped in time but ran in separate OBS processes on isolated loopback networks. The first reused the main encoder. The second shared a separate encoder between the two linked destinations and used stricter recording and cleanup checks. Both runs kept the main 720p30 stream, linked RTMP and RTMPS outputs, an independent encrypted 360p30 SRT output and split MKV recording active for eight hours.

Every 15 minutes a fourth destination joined mid-stream. A test relay reset that TCP connection. After the retry delivered at least 1,600,000 bytes on the new connection, including protocol overhead, the test clicked Stop in that dock row. Both runs completed 32 cycles and 64 publications on that destination. The other receivers continued to receive media. Stopping the main stream stopped both linked destinations. SRT remained active until Stop All. OBS and all receivers exited cleanly.

| Observation | Reuse OBS main encoder | Share a separate plugin encoder |
| --- | ---: | ---: |
| NVENC sessions per OBS process at start and end, including the main stream | 2 | 3 |
| Longest time from reset request to 1.6 MB received on retry | 7.014 s | 7.260 s |
| Longest individual dock stop to idle | 359 ms | 359 ms |
| OBS RSS median change after warm-up | +2.27 MiB | +3.54 MiB |
| Change in median file descriptor and thread counts | 0 / 0 | 0 / 0 |
| MKV file rotations observed | 2,618 | 2,618 |
| Largest media clock lag across receivers | 327 ms | 203 ms |

Both RSS changes were below the [32 MiB limit](reliability.md#release-tests) when comparing the first 30 minutes after a 10-minute warm-up with the final 30 minutes. Media clock lag measures how far progress fell behind elapsed time relative to the first report from each receiver. It does not measure viewer latency. RTMP and RTMPS reported zero drops. SRT did not supply a drop counter. All four receivers advanced their frame counts and media clocks between consecutive reports in each set of 481 samples.

Both runs sampled the beginning and end of each continuous stream and the first and last join cycles. The first decoded up to three seconds per retained clip, including the recording samples, and verified the release of one plugin video encoder. The second decoded the complete retained clips and [all 2,619 local recording files](../../tests/obs/test_recordings.py). The plugin created and destroyed 67 outputs, two video encoders and two audio encoders in that run. Neither run stored the full eight hours of network traffic.

## Cost of sharing an encoder

With one additional RTMP output running, adding a second matching destination increased median OBS RSS by **0.78 MiB** and required **no additional NVENC session**. Changing only the second output's keyframe interval from one second to two forced a separate encoder. Sharing saved one session, 161.55 MiB of OBS RSS and 290 MB of GPU frame buffer memory compared with separate encoders.

The [benchmark](../../tests/obs/benchmark.py) started after both endurance tests finished. Each of the 15 runs used a fresh OBS process, a synthetic 720p30 scene, local RTMP receivers, H.264 at 3,000 kbps and AAC at 128 kbps. Recording was off and the settings window was closed. Each run warmed up for 10 minutes before a 15-minute measurement. The second of three rounds reversed the order of the five configurations.

| Configuration including OBS main | CPU median | CPU mean | CPU p95 | RSS (MiB) | NVENC sessions | GPU frame buffer (MB) | Encoder use |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Main only, plugin absent | 148.885% | 148.657% | 150.904% | 752.83 | 1 | 320 | 2% |
| Plugin loaded, idle | 147.914% | 148.446% | 150.903% | 755.31 | 1 | 320 | 1% |
| One extra output | 150.890% | 150.667% | 152.896% | 919.03 | 2 | 609 | 2% |
| Two extra outputs, shared | 150.899% | 151.190% | 153.865% | 919.81 | 2 | 609 | 3% |
| Two extra outputs, separate | 151.899% | 152.362% | 154.882% | 1,081.36 | 3 | 899 | 3% |

Each cell is the median of three run summaries. CPU percentages cover the OBS process, including software compositing, with one logical CPU equal to 100%. The mean uses process CPU time over the full measurement interval. The table summarizes 13,485 CPU intervals and 465 GPU samples for the tested process. Frame buffer memory uses the driver's reported MB units.

The [CPU and RSS targets](reliability.md#resource-savings-evaluation) were met. Idle RSS rose by 2.48 MiB. The median CPU differences of −0.971 percentage points at idle and +0.009 points for the second matching destination are small relative to run-to-run variation. The idle result does not establish a speedup. All 30 receiver clips decoded. This benchmark did not instrument raw frame copies or measure every dropped frame.

## Reproduction

Follow the [build instructions](build.md) to stage a release. Linux integration tests need OBS, the NVIDIA driver, FFmpeg, OpenSSL, Bubblewrap, Xvfb, xauth, xdotool, D-Bus, Python and unprivileged user namespaces. Use the isolated launcher with synthetic profiles. The file dialog checks also require ImageMagick, Pillow, Python D-Bus bindings and PyGObject.

```sh
cargo fmt-check
cargo lint
cargo test-all
cargo test-release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --locked --features native --no-deps
cargo clippy --workspace --all-targets --locked --features native -- -D warnings
cargo test --workspace --locked --features native
cargo test --workspace --locked --release --features native
python3 tests/policy/workspace.py
python3 scripts/sync_i18n.py --check
python3 -B -m unittest discover -s tests -p 'test_*.py'
python3 -B -m unittest discover -s tests/obs -p 'test_*.py'
/usr/bin/python3 -B -m unittest discover -s tests/settings -p 'test_*.py'
```

```sh
plugin=target/staged/obs-multistream/obs-multistream.so
settings=target/staged/obs-multistream/obs-multistream-settings
python3 tests/obs/load.py --check-abi "$plugin"
tests/obs/run.sh load "$plugin"
/usr/bin/python3 tests/settings/native_transfer.py "$settings"
tests/obs/run.sh native-settings "$plugin" "$settings" --check-gpu --locale ko-KR en-US ja-JP
for scenario in gpu limits audio encrypted cancel bad-cert handoff shared-all shared-main delay markers twitch-youtube platforms fanout \
    twitch twitch-50 twitch-25 chzzk youtube cime-premium cime-uhd-stable \
    cime-uhd-balanced cime-uhd cime-uhd-max; do
    tests/obs/run.sh loopback "$plugin" --scenario "$scenario" || exit 1
done
tests/obs/run.sh pressure "$plugin"
tests/obs/run.sh hardware "$plugin"
tests/obs/run.sh srt-stop "$plugin"
tests/obs/run.sh cancel-cycles "$plugin" --count 100
tests/obs/run.sh cycles "$plugin" --count 100
for scenario in lock profile exit; do
    tests/obs/run.sh keychain "$plugin" --scenario "$scenario" || exit 1
done
tests/obs/run.sh isolation "$plugin" --seconds 300 --blackout 60 --markers
tests/obs/run.sh endurance "$plugin" --seconds 28800 --record --srt-encrypted --reuse-main --join-interval 900
tests/obs/run.sh endurance "$plugin" --seconds 28800 --record --srt-encrypted --join-interval 900
tests/obs/run.sh benchmark "$plugin" --warmup 600 --seconds 900 --rounds 3
```
