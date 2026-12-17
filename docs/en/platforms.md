# Platform Streaming Recommendations

English · [한국어](../ko/platforms.ko.md)

Selecting a platform in the [GPUI Settings window](features.md) displays official recommended values alongside your current configuration. Recommendations target SDR streams that use H.264 hardware encoding and AAC stereo audio. All platform references were verified on December 18, 2026. The interface distinguishes platform-published values, OBS service settings, and plugin compromises.

## CHZZK

Values were cross-checked against pages 1 to 4 of the February 2025 edition of the [Naver CHZZK OBS Setup Guide](https://ssl.pstatic.net/static/nng/glive/doc/%EC%B9%98%EC%A7%80%EC%A7%81_%EC%A0%84%EC%9A%A9_OBS_%EC%84%A4%EC%A0%95_%EA%B0%80%EC%9D%B4%EB%93%9C.pdf) and the [OBS 33.0.3 CHZZK service definition](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/rtmp-services/data/services.json#L2292-L2314). Bitrates and per-encoder options follow the settings screens shown in the PDF.

| Item | Suggested value |
| --- | --- |
| Video | 1920×1080, 60 fps. Under heavy device load, 30 fps is suggested as an alternative. |
| H.264 | CBR 8,000 kbps, 1 s keyframe interval, 0 B-frames, High profile |
| Audio | AAC 192 kbps, 48 kHz, stereo |
| NVENC | P4, Ultra Low Latency, Single Pass, Look-ahead off, Psycho Visual Tuning on. The device is selected by its detected model name. |
| Quick Sync | TU4, Ultra Low Latency, Subjective Video Enhancement on. Only options exposed by that encoder are applied. |
| Apple Silicon | Verifies the Apple hardware encoder and CBR. Software encoders are excluded. |
| AMF and VAAPI | The PDF provides no dedicated option examples. The plugin compares only common values and actually exposed properties, and displays platform verification status separately. |

Use your issued server address and stream key. The plugin never alters the address or automatically replaces the URL scheme. According to the guide, changing broadcast settings requires stopping the CHZZK destination and checking the new ingest address. The plugin does not automatically reconnect to the previous address and does not stop the OBS main stream on your behalf.

## YouTube Live

These video values come from the H.264 column of the [official YouTube live encoder guide](https://support.google.com/youtube/answer/2853702?hl=ko). Minimum values are kept separate from recommended values. The plugin does not apply AV1 or HEVC column values to H.264.

| Resolution | fps | Min kbps | Recommended kbps |
| --- | --- | --- | --- |
| 2160p | 60 | 14,000 | 50,000 |
| 2160p | 30 | 11,000 | 42,000 |
| 1440p | 60 | 8,000 | 34,000 |
| 1440p | 30 | 7,000 | 21,000 |
| 1080p | 60 | 6,000 | 17,000 |
| 1080p | 30 | 5,000 | 14,000 |
| 720p | 60 | 3,000 | 8,000 |
| 720p | 30 | 3,000 | 8,000 |
| 480p | 30 | 400 | 4,000 |
| 360p | 30 | 400 | 4,000 |

The plugin prefers RTMPS. It compares CBR, a 2 s recommended and 4 s maximum keyframe interval, 2 B-frames, 1 reference frame, CABAC, Rec.709 8-bit color, and progressive scan. For stereo audio, it suggests AAC 128 kbps at 44.1 kHz. For 4K, it also notes the Normal latency mode constraint. HDR input is excluded from these SDR recommendations.

## CI.ME

CI.ME defines separate [settings by streaming mode](https://guide.ci.me/streamer-guide/stream-settings/recommended-streaming-settings). Confirm your target mode and streaming permissions in CI.ME Studio first. For additional destinations, use the RTMP or RTMPS server address issued by Studio and register the stream key in the OBS secure input dialog.

| Mode | Video | Audio | Application method |
| --- | --- | --- | --- |
| [Standard stream](https://guide.ci.me/streamer-guide/stream-settings/1080p-stream-settings) | Up to 1080p60, automatic bitrate | AAC up to 160 kbps | Uses Amazon IVS and Multitrack Video on the OBS main stream. Detailed settings display the procedure only. |
| [1080p Premium](https://guide.ci.me/streamer-guide/stream-settings/premium-1080p-stream-settings) | 1080p60, CBR 8,500 kbps | AAC 320 kbps | Verify the dedicated server address. Keeps existing hardware and B-frame settings. |
| [4K](https://guide.ci.me/streamer-guide/stream-settings/setting-up-4k-streams) | 3840×2160, 60 fps, CBR 25,000 to 35,000 kbps | AAC 320 kbps | Offered when the OBS output dimensions match and NVENC is registered. |

Both directly applied modes recommend a 1 s keyframe interval and 48 kHz stereo audio. The 4K guide uses track 1 in its audio example. The plugin preserves your selected audio track and GPU. When actual output runs at 59.94 fps, the interface displays that value. The plugin does not change OBS sample rate, resolution, or monitor settings.

- **4K Stable** uses 25,000 kbps, NVENC P5, Single Pass, Look-ahead off, and 0 B-frames.
- **4K Balanced** and **4K Quality** use 28,000 kbps and 32,000 kbps, respectively. The **Maximum** option uses the guide's upper limit of 35,000 kbps. Both use P6, Quarter Resolution Two-Pass, and Look-ahead. Out of the 0 to 2 B-frames permitted by the guide, this project selects 2. All 4K candidates apply the High profile and High Quality tuning with Adaptive Quantization turned off.
- The 4K guide specifies at least 500 Mbps symmetrical bandwidth and recommends 1 Gbps. Calculations on the Recommendations screen compare your configured additional streaming budget against media throughput. You must verify line symmetry and sustained throughput yourself.

Under the [CI.ME multistreaming policy](https://guide.ci.me/streamer-guide/stream-settings/multi-streaming-and-third-party-policies), streaming simultaneously to platforms other than YouTube requires enabling the corresponding option in Studio and increases the commission rate by 8 percentage points. Partners and Founding Creators face restrictions on simultaneous and cross-platform streaming to platforms other than YouTube. Review the [setup procedure](https://guide.ci.me/streamer-guide/stream-settings/setting-up-multi-streaming) and your contract terms. The plugin does not query or modify account permissions or commission rates.

![CI.ME Premium and 4K options with the 25,000 kbps Stable preset selected](../screenshots/cime-4k-en.png)

## Twitch

The plugin uses `rtmps://ingest.global-contribute.live-video.net/app`, which is the secure address provided by the [Twitch Ingest API](https://dev.twitch.tv/docs/video-broadcast/reference/ingest/) without the stream key. The server field is populated only when you select it explicitly on the connection screen. You can also specify another ingest host. Allowed paths end at `/app` or `/app/`. Register your [stream key](https://dashboard.twitch.tv/settings/stream) separately in the OBS secure input dialog. Full ingest URLs that include a stream key are rejected during save and import.

Recommendations follow the single H.264 NVENC settings from the [Twitch Broadcasting Guidelines](https://help.twitch.tv/articles/en_US/Knowledge/broadcasting-guidelines). The values below use CBR, a 2 s keyframe interval, and 2 B-frames. When NVENC is explicitly selected, the quality preset uses P5. Automatic encoder selection and other hardware backends are preserved.

| Resolution | 60 or 50 fps | 30 or 25 fps |
| --- | --- | --- |
| 1920×1080 | 6,000 kbps | 4,500 kbps |
| 1280×720 | 4,500 kbps | 3,000 kbps |

Audio is suggested at AAC-LC 96 kbps for broad compatibility. The official guide maximum is 160 kbps. One 1080p60 stream requires a media budget of 6,096 kbps. For 50 fps input, the plugin suggests 50 fps and 25 fps. For 100 fps input, it suggests only 50 fps. It never converts 60 fps input to 50 fps and never upscales video.

An additional destination sends one video stream and one audio track. Use the OBS main stream if you need [Enhanced Broadcasting](https://help.twitch.tv/s/article/enhanced-broadcasting?language=en_US) or a [VOD audio track](https://obsproject.com/kb/twitch-vod-track-guide). Review [Section 11 of the Twitch Terms of Service](https://legal.twitch.com/en/legal/terms-of-service/) and the [Simulcasting Guidelines FAQ](https://help.twitch.tv/s/article/simulcasting-guidelines?language=en_US). You must provide a viewing experience and engagement on Twitch comparable to other platforms. Do not direct viewers to other simultaneous streams and do not merge external chat into the Twitch broadcast.

[Official server selection screen](../screenshots/twitch-server-en.png)

![Comparing four candidates for 50 fps OBS input on Twitch](../screenshots/twitch-50-en.png)

## Streaming to CHZZK and YouTube Simultaneously

This scenario assumes 1080p60 input sent to both destinations separately from the OBS main stream. Totals in the table exclude transport overhead. Encoder counts represent encoders owned by the plugin. The shared option in the example shares only video and separates audio to match each platform's bitrate.

| ID | CHZZK | YouTube | Video / Audio | Total | Assessment |
| --- | --- | --- | --- | --- | --- |
| RC-01 | 1080p60 8,000 | 1080p60 17,000 | 2 / 2 | 25.320 Mbps | Applies each platform's recommended video settings. |
| RC-02 | 1080p60 8,000 | 720p60 8,000 | 2 / 2 | 16.320 Mbps | Reduces uplink load. Different resolutions and keyframe intervals require 2 video encoders. |
| RC-03 | 1080p60 8,000 | 1080p60 8,000 | 1 / 2 | 16.320 Mbps | Shares CHZZK's 1 s keyframe interval and 0 B-frames. Exceeds YouTube's video minimum and differs from its 17,000 kbps, 2 s, and 2 B-frame recommendation. Requires live ingest verification and explicit user confirmation. |

When OBS audio is set to 48 kHz, the plugin notes that it differs from YouTube's 44.1 kHz recommendation. Creating two audio encoders does not imply separate resampling. The plugin does not modify global OBS settings to adjust resolution, frame rate, audio sample rate, or color space.

## Recommendation Order

Leave all three budget fields empty to compare individual profiles without a bandwidth estimate. If you fill in one field, complete all three. The editor checks the combined video and audio rate and the available hardware session count for each profile. It checks again at selection time, including whether OBS still lists a compatible hardware encoder. Applying a suggestion edits only the draft. The saved profile limits govern actual starts.

1. Read the OBS output resolution, fractional frame rate, HDR color space status, sample rate, and channel count. The [format detection code](../../crates/obs-multistream-settings/src/application/recommend.rs) identifies 30, 60, and 120 fps along with their 1000/1001 multiples using integer ratios. For Twitch, it also supports integer 25, 50, and 100 fps. Producing 30 fps from 30 fps input uses a divisor of 1. Producing 29.97 fps from 59.94 fps input uses a divisor of 2.
2. Single-platform views show only candidates that do not exceed the source resolution and can be produced with a divisor of 1 or 2. Combined CHZZK and YouTube comparisons require an input capable of producing 1080p60 or 1080p59.94 output. Automatic application is blocked for HDR, unrecognized inputs, and non-stereo audio layouts. Manual editing remains available. When the audio sample rate differs from the recommendation, the plugin displays a notice and leaves global OBS settings unchanged.
3. The plugin suggests 80% of your upload capacity as the initial operating budget, calculated as `additional budget = max(0, sustained upload × 0.8 − OBS main stream − other reserved bandwidth)`. The 20% headroom is a project operating assumption. Bandwidth already used by the plugin is computed separately at startup, so do not count it again in external usage.
4. When adding CHZZK and YouTube together, candidates are compared in the order RC-01, RC-02, and RC-03. If only one hardware video encoder session is available, the first two candidates are held back. Applying the RC-03 compromise requires a confirmation dialog. Video sharing occurs only when actual session keys, such as the backend and device, match.
5. Applying to the draft affects only the selected destination. Server addresses, credentials, audio tracks, the OBS main stream, and presets for other destinations remain unchanged. You can revert changes before saving. If the input format or streaming generation changes during Review, the plugin re-validates. [Resource limits](encoding.md#per-profile-limits) take effect only after you assign them with the separate button and save.
6. Recommendation tables and sources are maintained together in this document and the [CHZZK](../../crates/obs-multistream-recommendations/src/domain/platforms/chzzk.rs), [YouTube](../../crates/obs-multistream-recommendations/src/domain/platforms/youtube.rs), [CI.ME](../../crates/obs-multistream-recommendations/src/domain/platforms/cime.rs), and [Twitch](../../crates/obs-multistream-recommendations/src/domain/platforms/twitch.rs) modules. No remote lookups or automatic changes occur while live. Additional encoder options, color settings, and sample rates must be verified on actual hardware.

![Showing only 30 fps candidates for 1080p30 input](../screenshots/recommendations-30-en.png)

### Recommendation Tests

With 40 Mbps sustained upload and a 6.16 Mbps OBS main stream, the 25.84 Mbps additional budget fits RC-01. With 30 Mbps sustained upload, the 17.84 Mbps budget fits RC-02. Restricting additional video encoder sessions to 1 under that same budget evaluates only RC-03. With 25 Mbps sustained upload, the 13.84 Mbps budget holds back all three candidates. A test fails if two encoders with different keyframe intervals or B-frame counts are merged incorrectly, or if applying a recommendation modifies credentials, server addresses, or the OBS main stream.
