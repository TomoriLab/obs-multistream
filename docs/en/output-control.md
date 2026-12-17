# Streaming Controller Design and Acceptance Tests

English · [한국어](../ko/output-control.ko.md)

The implementation applies the control policy from the [OBS Multistream v1 Development Plan](../../PLAN.md) to [state transitions](../../crates/obs-multistream-streaming/src/domain/controller.rs), [streaming groups](../../crates/obs-multistream-streaming/src/application/group.rs), and the [execution loop](../../crates/obs-multistream-plugin/src/runtime/mod.rs). The [Verification Record](verification.md) tracks individual test results.

## Streaming Controller

The Rust controller processes Qt dock commands, validated GPUI requests, OBS streaming events, output signals, and timers serially. It processes stop commands before pending statistics updates. The controller sends start, stop, and cleanup commands to the output adapter and updates the state read by the dock and Settings window. Only the adapter owns live OBS handles.

For each destination, the controller tracks the user-requested intent (`Run` or `Stop`), the observed output state, and an attempt number `g` separately. Automatic retries also receive a new attempt number. Commands, callbacks, and timers carry the profile generation, destination ID, and attempt number.

Manually stopping a Linked destination records the current OBS main stream session. The controller preserves this record if the OBS main stream reconnects and clears it only when the user starts the destination manually or begins the next stream. Linked destinations cannot start while the OBS main stream is off or has stream delay enabled. Independent destinations do not change state in response to OBS main stream events.

| Current State | Event | Next State and Handling |
| --- | --- | --- |
| `Idle` or `Failed` | Start request | Checks start preconditions and acquires the encoder and output in `Starting(g+1)`. |
| `Starting(g)` | Start signal for the same attempt | Transitions to `Live(g)` only if start intent remains active. The controller does not mark a destination live based on the start function return value alone. |
| `Starting(g)` or `Live(g)` | Stop or cancel | Transitions to `Stopping(g)` and cancels scheduled starts and timers. Sends a stop request to the output. |
| `Starting(g)` or `Live(g)` | Start failure or unexpected disconnect | Records the termination reason and requests cleanup from the adapter in `Stopping(g)`. |
| `Stopping(g)` | Late start or active signal, or stop delay | Continues the stop procedure if the output from the same attempt remains active. Displays a delay status in the dock when delayed and does not open a new connection. |
| `Stopping(g)` | Restart request | Records restart intent only. A subsequent stop request clears this pending restart. |
| `Stopping(g)` | Adapter cleanup completion signal `Drained(g)` | Transitions to `Idle` on a stop request, or rechecks preconditions and transitions to `Starting(g+1)` on a pending restart. Moves transient errors to `RetryWait(g)` within the retry limit and transitions all other errors to `Failed`. |
| `RetryWait(g)` | Timer expiration or manual start | Consumes the timer once, rechecks preconditions, and transitions to `Starting(g+1)`. |
| `RetryWait(g)` | Stop or cancel | Discards the timer and transitions to `Idle`. Ignores any expiration notification that arrives later. |

## Retries and Error Handling

The Rust controller manages retries. Only on plugin-created outputs, the controller sets the [OBS reconnect count](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-output.c#L3007-L3036) to 0 before starting. It allows up to 5 retries by default, excluding the initial connection. Wait intervals from the previous cleanup completion are 2, 4, 8, 16, and 30 seconds. Streaming continuously for 60 seconds resets the retry count. The [retry tests](../../tests/streaming/retry.rs) verify these intervals.

"Retry Now" advances a single scheduled retry. Clicking it at the exact moment the timer expires triggers only one connection attempt. Starting the destination manually after exhausting retries resets the retry count. Settings saved with "Apply on next start" do not take effect during automatic retries. The controller keeps the configuration locked in when the current stream started.

| Observed Signal | Handling | Dock Guidance |
| --- | --- | --- |
| Unexpected `DISCONNECTED` on the current attempt | Retries within the limit if start intent remains active. | Connection lost. Displays the time remaining until the next attempt. |
| User stop, stale attempt, profile switch, or shutdown | Cancels scheduled retries and cleans up only the previous output. | Stopping or Idle. |
| `CONNECT_FAILED`, `INVALID_STREAM`, or `BAD_PATH` | Does not retry automatically. Avoids attributing a specific cause when connection, authentication, and header errors cannot be distinguished. | Check the server address and credential settings. For SRT, also indicates the output format. |
| Encoder initialization failure or unsupported format | Stops only the affected destination. Does not automatically modify settings or fall back to software encoding. | Check the encoder and available video encoder sessions. |
| Encryption error, certificate error, or unrecognized exit code | Prohibits automatic retries and plaintext fallback. Maps external messages to defined error categories. | Check security settings or output details. |
| Send congestion, timeout, or bandwidth and session limit exceeded | Does not retry automatically. Preserves the quality and connections of other destinations. | Displays the destination state and sanitized reason. |

Capture begins only after RTMP publish approval or SRT handshake completion. A destination enters `Live` only after receiving the start signal and transmitting the first video packet. Separate tests verify whether the receiver can play back the stream. Timeouts are 5 seconds for DNS, 8 seconds total for RTMP connection, TLS, and publish, and 1 to 15,000 ms from the profile for SRT connections.

## Stop All and Session Transitions

The Stop All command first blocks new starts and cancels all pending restarts and timers. It also cleans up destinations that are currently connecting. The controller blocks new starts until the final `Drained` signal arrives. Late commands arriving during shutdown do not restore canceled restart reservations.

Regular scene changes do not interrupt streaming. Before switching a profile or scene collection, the plugin prompts the user to stop Independent outputs first. On `CHANGING`, the controller blocks starts for the existing generation and requests cleanup. On `CHANGED`, it rechecks the actual path and generation. Based on the [profile application order](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/widgets/OBSBasic_Profiles.cpp#L698-L727), the event alone does not guarantee that video reconfiguration has completed. The controller blocks resumption if the actual video configuration does not match the new profile, including [when active video exists](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs.c#L1526-L1536).

When OBS [sends `SCRIPTING_SHUTDOWN`](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/widgets/OBSBasic.cpp#L1889-L1901), the plugin blocks new operations and starts full cleanup. On `EXIT`, it finishes remaining frontend cleanup and releases resources only once even if called multiple times. Closing the dock does not trigger shutdown.

## OBS Adapter Drain Conditions

`Drained` is an internal notification confirming that no resources remain for that attempt. A [standard libobs stop](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-output.c#L530-L561) can skip an output that is not yet active. The plugin propagates cancellation first and runs the following steps.

1. The [media manager](../../crates/obs-multistream-plugin/src/obs/media.rs) removes the job from the active list and requests cancellation from the sender. Network teardown never runs on UI or packet callback threads. RTMP closes the socket, and SRT halts new DATA submissions and retransmissions.
2. A per-destination cleanup thread force-stops the custom output and verifies the stop signal, inactive state, and cleared reconnect state. If these release conditions are not met, the destination stays in `Stopping` and displays a delay notice after 5 seconds. For safety during module unload, the plugin waits until all remaining tasks finish.
3. The adapter disconnects signal callbacks, joins the sender thread, and releases the output and encoder references. It then emits `Drained` once for that generation. Responses arriving from already drained attempts are ignored.

## Controller Acceptance Tests

Unit tests use a virtual clock and mock outputs to reorder events and verify the commands issued by the controller. Local tests run OBS 33.0.3 against a separate receiver. The receiver verifies actual connectivity and media delivery.

| ID | Environment | Event Sequence | Pass Criteria |
| --- | --- | --- | --- |
| AT-01 | Unit, Local | Delay the connection response and then cancel it. In a separate run, delay only the start notification of an already streaming destination and request a restart immediately after stopping. | In the first case, zero new streaming sessions and zero media deliveries occur after cancellation. In the second case, only the previous output that received the late start notification is stopped again. No new connection opens before cleanup of the previous output finishes. |
| AT-02 | Unit, Local | Manually stop Linked destination A. Briefly disconnect the OBS main stream and recover with an encoder configuration that Linked destination B cannot reuse. | A remains stopped. B displays a compatibility error and stops. The controller does not switch to the shared pool or create extra encoders or duplicate connections. |
| AT-03 | Unit | Request a manual restart just before the retry timer expires. Deliver the previous attempt's error and timer expiration late, and repeat communication errors on the new attempt. | Previous events do not alter the new output. Only the new retries follow the configured retry count and wait time cap, ending in failure once retries are exhausted. |
| AT-04 | Unit, Local | Turn on an Independent SRT destination, then start and stop an OBS main stream with stream delay enabled. Repeat with stream delay disabled. | While delay is enabled, Linked destinations do not connect. When delay is disabled, only Linked destinations start and stop with the stream. In both cases, the Independent SRT connection and received timestamps remain continuous. |
| AT-05 | Unit, Local | Switch from a profile that has one streaming destination and one destination waiting to retry to a different profile. Test an invalid URL with a fake key and a receiver that rejects encryption separately. | New video frames do not reach the previous server. The new profile does not inherit previous keys or reference IDs. The plugin does not connect to the invalid address or retry in plaintext after an encryption failure. No fake key appears in logs, settings, or exports. |
| AT-06 | Unit, Local | Request a stop during a burst of statistics updates. Reorder the stop signal and capture cleanup, and test the force-stop path that waits on the connection thread. | The stop takes priority over pending statistics. UI and callback threads do not block on connection teardown. Shutdown completes without deadlocks or premature releases, and a shared encoder is released only when its last user detaches. |
| AT-07 | Unit, Local | Close OBS while Linked and Independent destinations are streaming or retrying. | Zero frontend calls occur after `EXIT` returns. Callbacks and in-flight work finish before unload, and shutdown completes with zero post-release accesses. |
| AT-08 | Unit | Trigger consecutive disconnects while advancing the virtual clock with cleanup duration set to 0. | Total wait time is 60 seconds with at most 6 connection attempts including the initial attempt. Streaming for 59 seconds preserves the retry count, and reaching 60 seconds resets it. |
| AT-09 | Unit, Local | Interleave retry expiration, Stop All, restart reservation, and late start signals in different orders. | Zero new attempts start after stop processing begins. The start button stays locked until the final cleanup completes, and no automatic resumption occurs afterward. |
