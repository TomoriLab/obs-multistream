# Stream Stability and Resource Budgets

English · [한국어](../ko/reliability.ko.md)

First, verify the continuity of active broadcast receivers and recordings. Rejecting a new connection or stopping one destination does not change the encoder or reconnect healthy outputs. The [verification record](verification.md) separates completed tests from conditions that remain unverified.

## Output Path Selection

Evaluating the built-in outputs reproduced two real failures in OBS 33.0.3. Each reproduction used only isolated receivers and synthetic video. The plugin replaces both built-in paths for its additional outputs. The user-configured OBS main stream remains unchanged.

| Reproduction | Observation | Current Handling |
| --- | --- | --- |
| [Stop after delayed RTMPS response](../../tests/obs/loopback.py) | In the built-in `rtmp_output`, sending a TLS response after a stop request allowed publishing and media transmission to continue. [Built-in RTMP output](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-outputs/rtmp-stream.c) | The [Rust RTMP sender](../../crates/obs-multistream-rtmp/) checks a cancellation token and closes the TCP socket. It applies deadlines to certificate, publish, and write waits. |
| [Stop after delayed SRT connection](../../tests/obs/srt-stop.py) | In the built-in `ffmpeg_mpegts_muxer`, the connection procedure continued after stop confirmation. During cleanup, the first packet read freed video info and terminated OBS with SIGSEGV. [Initialization and stop](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-ffmpeg/obs-ffmpeg-mpegts.c#L998-L1157) and [packet handling order](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-ffmpeg/obs-ffmpeg-mpegts.c#L1320-L1348) | The [Rust SRT sender](../../crates/obs-multistream-srt/) handles connection, retransmission, and shutdown in a single worker. It avoids capturing before approval and drains queued media on cancellation. |
| [Stop last consumer while sharing an encoder](../../tests/obs/loopback.py) | While a new destination is connecting, [removing the last callback](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-encoder.c#L848-L881) clears the encoder active state even though the encoder object still exists. | The plugin delays joining a pair that is cleaning up and re-verifies the plugin encoder right before capture. It never starts an inactive main encoder as a substitute. |
| [Duplicate stop request on the same output](../../tests/obs/stop.cpp) | libobs resets the completion event on every call, which can cause output teardown to stall. [Stop implementation](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-output.c#L477-L521) | An already stopped output still returns a completion signal. Rust records only the first exit reason per attempt. |

The [encoder callback](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-encoder.c#L1439-L1448) acquires only packet references and the initial header. It performs no network, keychain, file, or UI operations and never waits for worker threads to exit. Each transport thread performs its own FLV or MPEG-TS muxing.

The [queue](../../crates/obs-multistream-plugin/src/application/buffer.rs) enforces per-destination limits of 256 items, 16 MiB, and 2 seconds of wait time. It also enforces a global 64 MiB reservation cap across all plugin queues, including packets already handed to a sender. Queue size and packet lifetime are separate criteria. These figures do not cap encoder surfaces, packet muxing buffers, internal TLS state, SRT send windows, OS sockets, or total process RSS.

## Overload Handling

1. Check the [profile limits](encoding.md#per-profile-limits) for upload bandwidth and video encoder sessions first. Keep active streaming configurations and reservations under retry. Reject only new requests when a limit is exceeded.
2. The controller serializes encoder initialization. When an encoder with matching settings is already active, it adds a strong reference. The plugin never automatically lowers the quality of existing streams even when GPU or network headroom runs out.
3. Apply [bounded retries](output-control.md#retries-and-error-handling) only to dropped connections. Congestion, authentication failure, and timeouts stop the affected destination and request review.
4. SRT judges progress by the decrease in **sent** packets acknowledged by the peer. To prevent retransmissions from delaying original video when acknowledgments stall, the [retransmission budget](../../crates/obs-multistream-srt/src/network/recovery.rs) caps retransmissions at 20% of the nominal media bitrate. The burst allowance equals 100 ms of traffic and stays clamped between 4 and 32 packets of 1,500 bytes. Actual source bitrate and instantaneous throughput fluctuate.
5. A [hardware error](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-encoder.c#L1372-L1402) on a shared encoder can affect every consumer of that encoder. Uninterrupted reception cannot be guaranteed across driver failures on the same GPU, physical link drops, forced OBS termination, or platform-side outages.

## Dock and Diagnostics

The controller processes frontend commands and worker results serially. While jobs are active, it checks transport state at intervals of up to 50 ms and updates transfer statistics every 1 second. An idle controller waits for new commands. A Qt timer checks every 200 ms for newly delivered UI state. The GPUI Settings process runs only when the user opens the window.

Estimated output kbps uses the formula `8 × byte delta ÷ elapsed seconds ÷ 1,000`. The baseline resets on the first sample, after a reconnect, or when a counter decreases. Because payload statistics include different protocol overhead across transports, measure actual wire traffic separately at the receiver. Unknown SRT drop counts appear as unavailable. An open connection alone does not confirm media delivery.

## Release Tests

Record the same hardware, driver, OBS version, scene, frame rate, recording state, and network conditions across runs. Compare five conditions covering the OBS main stream alone, the plugin idle, a single additional output, a second identical output, and a split output with a changed keyframe interval. Run the second pass in reverse order. After a 10-minute warm-up, repeat a 15-minute measurement three times and record the median and p95. Mixed protocols and track splitting are verified in [separate receiver tests](encoding.md#verification).

Embed an 11-bit frame number, a visual marker lit for 3 frames every second, and a 100 ms test tone into the [synthetic video](../../tests/obs/markers.py). On a separate receiver, log the decoded frame number, presentation timestamp, audio pulse, and session start and end times. A/V skew is the time difference between the visual marker and the audio pulse. Relative latency uses the difference in receive timestamps for the same frame. Never interpret a single-sided clock comparison as absolute latency.

| ID | Reproduction | Proposed Pass Criteria |
| --- | --- | --- |
| ST-01 | Throttle one RTMP, RTMPS, or SRT destination at a time to 10% of target bitrate for 5 minutes, pause reads for 60 seconds, then recover | Zero additional stops or reconnects on healthy destinations and the OBS main stream. Frame drop rate increases by at most 0.1 percentage points over each solo baseline, and A/V skew p95 stays at or below 50 ms. Latency on healthy destinations does not grow continuously. |
| ST-02 | Run all three protocols plus recording for 8 hours while repeating mid-stream joins, manual stops, and reconnects | Zero crashes, deadlocks, unexpected stream interruptions, or corrupted recordings. Zero leaked outputs or sessions after shutdown. Median RSS in the final 30 minutes rises by no more than 32 MiB over the first 30 minutes after warm-up. Investigate any sustained upward trend. |
| ST-03 | Inject device failure to allocate a new session and network budget exhaustion separately | Only the new destination pauses or fails. Zero configuration changes on healthy destinations, zero fallbacks to CPU encoding, and zero reconnect bursts. |
| ST-04 | Delay connection responses and repeat cancel and stop-all 100 times | UI command handling p95 stays within 100 ms. Cleanup finishes within 5 seconds or isolates the destination as delayed cleanup. Continued actual transmission during isolation counts as a failure. Zero new streams start after cancellation. |
| ST-05 | Trigger keychain lock, session switch, and application exit separately while one output is auto-retrying | Satisfies both the [keychain tests](settings.md#security-tests) and the [controller tests](output-control.md#controller-acceptance-tests). |

During [ST-02](../../tests/obs/endurance.py), OBS splits its local MKV recording at 4 MiB. A test worker decodes both tracks of each closed file before the monitor removes it. The monitor retains the active file and three recent segments. It checks the last files after OBS exits. A decode error, an empty track or a backlog of more than six files fails the test. The receiver rings retain only selected clips. Throughout the run, the monitor checks the frame count and media clock of each receiver. A missing SRT drop counter remains unknown.

The test compares the initial and final NVENC session IDs and resolutions. On exit, the number of plugin video encoders, audio encoders and outputs created must match the expected counts and the corresponding destruction counts. These checks cover OBS objects visible in verbose test logs. They cannot prove that the driver freed every allocation.

## Resource Savings Evaluation

Calculate CPU usage by dividing the process CPU time delta by elapsed wall time, with one logical core equal to 100%. Record memory as process RSS, and record GPU encode, render, and copy engines separately from dedicated memory. On Apple Silicon, measure unified memory and memory pressure and do not double-count them as VRAM.

The [benchmark](../../tests/obs/benchmark.py) reports the median and p95 of per-interval CPU usage. The supplementary mean divides the total CPU time between the first and last measured samples by the actual elapsed time. It is less sensitive to tick quantization and uneven sampling. Peak RSS, file descriptor and thread counts refer to the OBS process at the sampled times. The acceptance criteria still use the median.

A separate test worker checks NVENC session IDs and requests per-process encoder utilization and frame buffer memory from `nvidia-smi pmon` every 30 seconds during measurement. It filters on the OBS process ID and GPU. A missing value or conflicting values for the same counter are excluded from that counter's median. A zero reading remains a valid sample. The report includes the number of usable samples for each counter. A driver that lacks these optional counters must still report the expected NVENC sessions.

| Comparison | Initial Target |
| --- | --- |
| OBS main stream alone to plugin idle | Zero additional HW sessions and median CPU increase at or below 1 percentage point |
| One destination to two destinations with identical encoding settings | Zero additional video or audio encoders, zero additional raw frame copies, median CPU increase at or below 5 percentage points, and RSS increase at or below 32 MiB |
| Audio track split only | Zero new video encoder sessions and zero video scaling jobs |
| Separate encoding to shared identical settings | Confirm a reduction in HW session count and record CPU, GPU, and memory deltas alongside frame drops. Reject the optimization if existing stream stability degrades. |

### Development PC Pre-Check

A test on Linux x86_64 with an RTX 5080, driver 620.85.02, and FFmpeg 9.1 processed 6 seconds of 1080p60 synthetic video with H.264 NVENC. In every case, FFmpeg reported 360 frames and 0 drops on the first video output. Five 1-per-second samples from `nvidia-smi` recorded the following device-wide encoding session counts.

| FFmpeg Test | Session Count |
| --- | --- |
| Single 1080p output | 1 |
| Single 1080p encode split to two outputs with tee | 1 |
| Two separate encodes of the same 1080p input | 2 |
| 1080p split to two outputs plus a separate 720p encode | 2 |

All outputs wrote to the null device. These results do not count as verification of the OBS plugin, network reception, audio, long-term stability, or actual resource savings.
