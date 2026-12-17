# Destination Settings and Operation

English · [한국어](../ko/features.ko.md)

[UI design](design.md) · [Output lifecycle](output-control.md) · [Platform recommendations](platforms.md) · [Profiles and credentials](settings.md)

## Preparing a Broadcast

1. Open **Settings** from **Docks → Multistream** in OBS. Select **Add destination** in the list and choose a name and platform.
2. Choose the protocol and enter the public URL on the **Server** tab. New destinations use RTMPS and **Independent** mode. Select **Follow OBS** and turn on **Auto-start** to start with the main stream.
3. Link a shared preset or specify per-destination values in **Encoding**. Select the graphics device by its [detected model name](encoding.md#graphics-device-selection). Detaching from a preset copies the currently active settings. You cannot delete a preset that is in use. Directly reusing the OBS main stream encoder prevents changing encoding values for that destination.
4. **Recommendations** is optional. Check the recommended values for CHZZK, CI.ME, Twitch, and YouTube, and apply them only to the draft of the selected destination. Existing streams and global OBS settings remain unchanged.
5. Save the settings and select **Set key in OBS**. Enter the actual stream key and passphrase only in the OBS secure dialog. You can save server and encoding settings first without a key.
6. Select the destination in the list and verify it with **Review**. Saving, duplicating, importing, or closing the window alone does not open a new connection.

Streaming to CI.ME as the OBS main stream requires Amazon IVS Multitrack Video in OBS. Dedicated-server 1080p Premium and 4K configurations follow [CI.ME Settings](platforms.md#cime). [Twitch](platforms.md#twitch) lets you choose a global RTMPS server on the Connection screen. Check each platform for account-level multistreaming permissions and studio options.

### Input Requirements

| Field | Allowed Range and Behavior |
| --- | --- |
| Name | Maximum length is 96 UTF-8 bytes. Assign a name that distinguishes each destination within the same profile. |
| RTMPS and RTMP | Enter only the server and public application path. The default ports are 443 and 1935, respectively. Plaintext RTMP requires per-destination consent. |
| SRT | Enter a host and port for caller mode only. Register the Stream ID and passphrase separately. Encryption is enabled by default. These settings follow [Transport Options](settings.md#transport-options). |
| Video | Configure H.264 hardware encoding, CBR, positive even resolution dimensions, bitrate, keyframe interval, B-frame count, and either the OBS source frame rate or half frame rate. Additional device-specific limits apply. |
| Audio | Select AAC and one of OBS mixer tracks 1 through 6. Destinations that differ only in audio can share a video encoder. |
| Retries | The default is 5 attempts. Setting this value to 0 disables automatic retries. Check authentication failures and stalls manually. |
| Portable files | [JSON export and import](settings.md#export-and-import) do not transfer credentials or auto-start approvals. |

### Recommendations and Resource Checks

The plugin displays [recommended candidates](platforms.md) based on the source resolution, frame rate, audio format, and multistream budget. Entering a budget alone does not restrict streaming. When you select **Set profile limits** and save, the plugin rechecks the upload bandwidth and video encoder session count before approving a new connection. Enter values that reflect actual measured uplink capacity and usage by external applications.

## Pre-Start Checks and Partial Success

| Command | What the Controller Verifies |
| --- | --- |
| Individual start from the dock | The controller verifies the active profile, approval validity, relationship to the OBS main stream, key registration status, device, and budget. If a required key is missing, it can request the input dialog. |
| Selected start from GPUI | The controller selects only destinations that can start under the saved settings and current state. If the state changes after the confirmation dialog opens, it discards the previous approval. |
| Linked auto-start | After the OBS main stream starts, the controller checks only destinations with both Linked mode and auto-start enabled. If a key is missing or unavailable, it holds only that destination. |
| When the OBS main stream has stream delay | Linked destinations block both manual start and auto-start. Independent destinations stream separately without delay, so sensitive content may go live earlier. |
| When starting one destination is rejected | The controller continues processing the remaining destinations. Check the reason on the failed row, fix the condition, and start it again. |

## Controls During a Broadcast

The Qt dock displays the name, transport protocol, status, individual start and stop buttons, and a stop-all control. Closing the dock does not interrupt the broadcast. **Tools → Stop all Multistream outputs** sends the same command. It cancels active additional streams, scheduled retries, and start authorizations for pending key requests while keeping the OBS main stream and recording running.

| Status | Meaning |
| --- | --- |
| Idle | Independent destinations can start manually. Linked destinations check the OBS main stream conditions. |
| Starting | The destination is in pre-start checks, credential lookup, encoder acquisition, connection setup, or initial video frame transmission. You can cancel this stage with a stop request. |
| Live | Initial video transmission has succeeded. Verify separately whether the stream is viewable on the remote platform. |
| Retry Pending | Only disconnected destinations enter this state. You can inspect the scheduled time and attempt count and stop the retry. |
| Stopping | The destination is cleaning up connections and callbacks. A cleanup delay warning appears if this takes longer than 5 seconds. |
| Failed | Check the status message. The message distinguishes credential errors, connection failures, device issues, bandwidth limits, and transmission stalls. |

The [idle row](../screenshots/dock-idle-en.png) shows the session-only credential prompt only when that destination can be started. It disappears from the [live row](../screenshots/dock-recovered-en.png) after a start or reconnect.

### Changes and Recovery

Encoding changes saved during a broadcast take effect on the next start. Ongoing transmissions and automatic retries continue using the previous settings. Stop the destination stream before deleting the destination, changing the server, or replacing the key. Encoding changes are blocked while streaming to CHZZK.

The OBS controller and network workers stay active even if the Settings window closes or exits. Reopening the window loads the saved settings and current state. Unsaved drafts can be lost if the process terminates unexpectedly. Switching the profile or scene collection cleans up previous additional streams.

### UI Acceptance Tests

These tests verify the [dock](../../tests/obs/dock.cpp), [native window and settings persistence](../../tests/obs/native-settings.py), [IPC and keyboard navigation](../../tests/settings/native_ipc.rs), [file selection](../../tests/settings/native_transfer.py), and [recommendation display](../../tests/settings/recommend.rs). Actual per-OS UI verification follows [UI Acceptance Criteria](design.md#ui-acceptance-criteria).
