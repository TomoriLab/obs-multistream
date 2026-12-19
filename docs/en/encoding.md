# Encoder sharing and preflight checks

English · [한국어](../ko/encoding.ko.md)

Both [the Qt dock and the GPUI window](features.md) use the same calculation when starting a stream or changing settings. The calculation runs in two phases. The pre-check determines the required encoders and estimated bitrate. The actual start re-verifies the current stream and device state and acquires resources.

## Inputs and Outputs

For each destination, the calculation takes the settings version, control mode, stream session to start, encoder source, current video and audio information, and service requirements. The output contains start eligibility, exclusion reasons, effective video and audio parameters, whether an existing encoder is reused, additional session count, and estimated kbps. Stream keys and passwords are excluded from the calculation.

1. If the current OBS profile or settings version has changed, the planner discards previous pre-check results. Linked destinations verify the OBS main stream status and delay. Destinations canceled before the pre-check finishes do not start.
2. When a preset is assigned, the destination uses the entire preset configuration. Custom editing copies the effective settings and detaches the destination from the preset. [Route resolution](../../crates/obs-multistream-encoding/src/domain/route.rs) checks hardware encoder registration, device selection, audio track range, and the 16-bit bitrate limit of QSV.
3. Plugin-managed video and audio encoders are compared independently. Two destinations share an encoder when all effective values match, even if their preset names or destination names differ. When configurations cannot be compared, the planner keeps them separate and displays the reason.
4. "Use OBS Main Encoder" applies to Linked destinations only. After the main output becomes active, the plugin checks both video and audio. Direct reuse in v1 requires one H.264 video stream and one AAC audio stream. Multiple video tracks, extra audio tracks, or packet format mismatches block direct reuse and direct the user to a plugin preset. The plugin never modifies the OBS main output or creates a new encoder on its own.
5. The planner merges the active encoder pool with new requests and deduplicates them. It applies the bandwidth and video encoder session budgets configured for the profile. The plugin never estimates unconfigured limits or available hardware headroom automatically. If resource acquisition fails, only the new destinations that require that encoder fail. Active destinations remain running and never switch automatically to another encoder.

| Category | Values Used for Sharing Comparison |
| --- | --- |
| Video | Profile generation, H.264 backend and device, resolution, frame rate divisor, video bitrate, keyframe interval, B-frame count, NVENC preset, and low-latency settings |
| Audio | Profile generation, mixer track, and AAC bitrate. OBS channel layout and sample rate are shared globally. |
| Excluded | Server URL, stream key, destination ID, Linked or Independent mode, and retry count. The output or controller manages these values. |

Track N creates an encoder at [mixer index N−1](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/utility/AdvancedOutput.cpp#L152-L179) and attaches it to audio slot 0 of the output. You can change the audio track while keeping the video encoder unchanged. When a new audio encoder joins an already active video encoder, the [initial synchronization path](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-output.c#L2608-L2636) can differ, so verify audio-video sync on the receiving side.

The default NVENC preset is P4. P5 uses single-pass encoding with Look-ahead disabled, and P6 uses quarter-resolution two-pass encoding with Look-ahead enabled. Both options disable adaptive quantization. Because P6 uses extra GPU resources for video analysis, try P5 with 0 B-frames first if frame lag occurs on [CI.ME 4K](platforms.md#cime). Even when resolution and bitrate match, different NVENC detail settings produce separate encoders.

## Calculation Examples

The shared baseline uses 1080p video at 6,000 kbps, AAC at 160 kbps, and track 1. The Independent SRT destination uses 720p at 3,000 kbps and track 2. The [MPEG-TS module](../../crates/obs-multistream-encoding/src/domain/mpeg_ts.rs) for SRT inserts SPS and PPS headers on every keyframe and ADTS headers for audio. Destinations using different protocols can share the same source H.264 and AAC encoders.

| ID | Condition | Deduplicated Plugin Video / Audio Count | Additional Output Total |
| --- | --- | --- | --- |
| EN-01 | Linked RTMP and RTMPS share the common settings, and Independent SRT also streams. | 2 / 2 | 15,480 kbps |
| EN-02 | Same as EN-01 with only the RTMPS audio track changed to 2. | 2 / 2 | 15,480 kbps |
| EN-03 | Same as EN-01 with only the RTMPS video bitrate changed to 4,500 kbps. | 3 / 2 | 13,980 kbps |
| EN-04 | RTMP reuses a compatible OBS main encoder, and Linked SRT direct reuse is blocked due to format mismatch. Independent SRT remains active. | 1 / 1 | 9,320 kbps |
| EN-05 | Start request for EN-01 while the OBS main stream delay is active. | 1 / 1 | 3,160 kbps |
| EN-06 | Stop RTMPS in EN-01 while keeping RTMP running. | 2 / 2 | 9,320 kbps |

EN-01 totals `(6,000 + 160) × 2 + (3,000 + 160) = 15,480 kbps`. If the OBS main stream uses the same 1080p settings, the combined nominal total is 21,640 kbps. Transport headers, packet retransmissions, and other application traffic are excluded. When the OBS main stream bitrate cannot be read, only the additional output total is shown.

In EN-02, RTMPS reuses the track 2 AAC encoder already used by SRT. If all three destinations share identical video and audio settings, only one video encoder and one audio encoder are required. Outbound data sent to each server is still counted three times.

### Per-Profile Limits

In [Recommendations](platforms.md), enter the sustained upload speed, OBS main stream and other usage, and the video encoder session budget allocated to the plugin. After selecting "Set as profile limits" and saving, the limits apply to subsequent individual starts, batch starts, Linked auto-starts, and retries. New connections are evaluated in approval order. Adjusting limits does not stop existing streams.

The calculation uses currently active settings. Saved values queued for the next start do not reduce current usage. Destinations that are retrying or shutting down remain included in the calculation. Borrowing the OBS main encoder does not increase the dedicated video encoder session count, while the video and audio bitrate of each connection is still added. When limits are configured and the fixed bitrate of the OBS main stream cannot be verified, the plugin holds the request. Both calculations are verified by the [planning tests](../../tests/encoding/planning.rs) and [snapshot regression tests](../../tests/settings/workflow.rs).

## Execution and Reclamation

The [encoder pool](../../crates/obs-multistream-plugin/src/obs/encoders.rs) holds weak references to each entry. Started outputs and cleanup tasks hold strong references to their encoder pair. Stopping one connection keeps any encoder that still has active references alive. When resolutions differ, the plugin requests OBS GPU scaling. Actual texture passing and memory copy behavior must be verified on the target device and renderer.

### Verification

In the [loopback test](../../tests/obs/loopback.py), `shared-all` uses a single H.264 and AAC pair across RTMP, RTMPS, and SRT. The `audio` case changes only the mixer track of the last destination. The video encoder count must remain unchanged while the AAC encoder count increases by one. The test verifies resolution and codec across all received files and decodes 440 Hz and 880 Hz tones to distinguish tracks. The `limits` case rejects a third start twice when it exceeds the budget and starts it once the budget matches exactly.

## Hardware Video Encoding

v1 uses hardware for video encoding. AAC audio encoding, packet processing, and the UI still require CPU resources. The plugin tests the following paths verified from the [OBS hardware encoding guide](https://obsproject.com/kb/hardware-encoding) and OBS 33.0.3 source code. Each combination enters the supported list only after passing hardware tests.

| Platform | H.264 Paths to Verify | Pass Criteria |
| --- | --- | --- |
| Windows x64 | [NVENC](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-nvenc/nvenc.c#L1404-L1422), [AMF](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-ffmpeg/texture-amf.cpp#L1802-L1825), [Quick Sync](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-qsv11/obs-qsv11.c#L1327-L1357) | Cross-check the selected device, the actual encoding session, and the received H.264 video. |
| Linux x86_64 | NVENC, Intel Quick Sync, Intel and AMD [VAAPI](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-ffmpeg/obs-ffmpeg-vaapi.c#L1207-L1237) | Verify render device access, encoding capability, and actual sessions. Exclude decode-only devices. |
| macOS Apple Silicon arm64 | [VideoToolbox](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/mac-videotoolbox/encoder.c#L518-L525) | Verify hardware usage and CBR behavior in the actual session. |

Windows ARM64 and Linux AArch64 builds use the same discovery logic. They require an H.264 hardware encoder exposed by the native OBS build. Package availability does not guarantee that a particular device or driver can encode. Test each combination on the intended machine.

### Graphics Device Selection

Select a GPU model from the **GPU** dropdown in the [GPUI encoding view](../screenshots/gpu-menu-en.png). The default **Automatic** option lets the encoder choose its own device. Selecting a specific model while in automatic hardware mode also selects that model's backend. When a backend is already specified, only compatible devices appear. **Refresh** preserves unsaved edits.

- NVENC queries model names and device identifiers through the [CUDA Driver API](https://docs.nvidia.com/cuda/cuda-driver-api/group__CUDA__DEVICE.html). Identical models are distinguished by PCI location. Because [OBS GPU properties](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-nvenc/nvenc-properties.c#L205-L207) expose only a numeric range when multiple GPUs are present, the plugin maps CUDA order to each model. Settings store only the SHA-256 hash of the UUID.
- VAAPI reads models from active entries in the [OBS H.264 property list](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-ffmpeg/obs-ffmpeg-vaapi.c#L1027-L1096). It checks that the render node is a character device and identifies it using the system device path along with vendor and model metadata. If a card is replaced with the same model in the same PCI slot without a unique device identifier, the plugin may not distinguish the replacement.
- In this version, OBS selects the device automatically for Quick Sync, AMF, and Apple VideoToolbox. Main encoder reuse follows the device already selected by the OBS main stream. Available H.264 encoders and actual hardware session acquisition are tracked separately.

[Device discovery](../../crates/obs-multistream-plugin/src/obs/devices.rs) runs on a background thread only when opening the Settings window, refreshing the list, or starting a destination with a pinned device. Concurrent requests for the same profile join the in-progress scan. [Device mapping](../../crates/obs-multistream-plugin/src/application/devices.rs) keeps raw device indices and render paths inside OBS. If a device disappears or an older configuration contains only a raw index or path, the plugin never selects another device automatically. Re-select the device from the list or switch to Auto and save.

Pinning a device index explicitly can cause [OBS NVENC to take the non-texture CUDA path](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-nvenc/nvenc.c#L924-L949). In that case, verify the actual NVENC session and memory copy overhead separately. Keep the setting on Auto when explicit device selection is unnecessary. Do not include local device identifiers in files transferred to another PC.

### Selection and Verification

1. The plugin checks the public H.264 encoders registered in the running OBS instance. The automatic selection order is NVENC, Quick Sync, AMF, VAAPI, and VideoToolbox. Registration does not guarantee successful device initialization. A user-selected GPU is re-verified against the current discovery results. On failure, the plugin notifies the user and terminates that request.
2. Direct input texture passing takes priority when available. [PASS_TEXTURE](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-encoder.h#L35-L41) indicates only the frame delivery mechanism. The [resolved encoder ID](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-encoder.c#L2045-L2048) alone does not confirm hardware execution. Hardware encoding that routes frames through CPU memory is recorded separately as a copy path.
3. Borrowing the OBS main stream encoder enforces the same hardware requirements. If the main encoder is x264 or its hardware status cannot be verified, direct reuse is blocked. The user then chooses a separate hardware video encoder session. The OBS main stream settings remain unchanged.
4. The plugin distinguishes Apple's [hardware requirement option](https://developer.apple.com/documentation/videotoolbox/kvtvideoencoderspecification_requirehardwareacceleratedvideoencoder) from the [active session property](https://developer.apple.com/documentation/videotoolbox/kvtcompressionpropertykey_usinghardwareacceleratedvideoencoder). The default VideoToolbox encoder in OBS 33.0.3 does not abort when checking the hardware property fails. If public APIs cannot enforce and verify hardware acceleration, that path is not released. A dedicated VideoToolbox adapter experiment that requires hardware at session creation and verifies the property takes priority.
5. Starting begins only after finalizing the preset encoder, device, and parameters. If initialization fails, only that new output is cleaned up. Any backend that cannot guarantee actual hardware execution stays marked unverified and is excluded from automatic recommendations. Silent fallback to CPU encoding or switching to another GPU without user consent is prohibited.

### Hardware Tests

| ID | Procedure | Pass Criteria |
| --- | --- | --- |
| HW-01 | Test all 12 combinations of Linked and Independent × RTMP, RTMPS, and SRT × shared and custom settings on each OS. | Confirm both the actual hardware session and H.264 decoding on the receiving side. Encoder names or low CPU usage alone do not pass. |
| HW-02 | Run EN-01 through EN-06 and record new session counts and memory transfers. | Identical effective settings are never created twice. Changing an audio track does not increase the video encoder session count. |
| HW-03 | Reproduce new session acquisition failure on both the mock adapter and dedicated test hardware. | Only the new destination fails. Existing streams and recordings experience no additional interruption or software fallback. |
| HW-04 | Inject an encoder failure and manually restart on a recoverable device. | Affected sharing groups are reported accurately with no runaway automatic restarts or reference leaks. |
