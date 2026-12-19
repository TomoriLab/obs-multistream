# Configuration Files and Credentials

English · [한국어](../ko/settings.ko.md)

[Settings Input Criteria](features.md#input-requirements) · [Encoder Calculations](encoding.md) · [Controller](output-control.md)

## Storage Format

Each profile stores its configuration and key references in `profiles/<profile-id>.json` under the OBS plugin configuration directory. The plugin replaces the file atomically after writing completes. The plugin computes the profile identifier from the canonical path of the profile directory reported by OBS and a 128-bit random number issued in that directory.

The following JSON shows the `Config` object exchanged between GPUI and the plugin. It contains no credentials. The internal document on disk stores keychain references and pending cleanup items in addition to this object. The plugin does not persist the run generation, the selected row, retry timers, or active streaming status.

```json
{
  "schema_version": 1,
  "revision": 7,
  "limits": {"max_kbps": 17840, "max_video_sessions": 2},
  "presets": [
    {
      "id": "p1080", "name": "Shared 1080p",
      "encoding": {
        "encoder": "auto", "device": null, "width": 1920, "height": 1080,
        "video_kbps": 6000, "audio_kbps": 160, "track": 1,
        "keyframe_sec": 2, "b_frames": 2, "fps_divisor": 1
      }
    }
  ],
  "targets": [
    {
      "id": "studio", "name": "Studio",
      "platform": "custom", "control": "linked", "auto_start": false,
      "protocol": "rtmps", "endpoint": "rtmps://studio.example.net:443/live",
      "preset_id": "p1080",
      "encoding": {
        "encoder": "auto", "device": null, "width": 1920, "height": 1080,
        "video_kbps": 6000, "audio_kbps": 160, "track": 1,
        "keyframe_sec": 2, "b_frames": 2, "fps_divisor": 1
      },
      "retry_limit": 5, "allow_plaintext": false, "srt_encrypted": true,
      "srt_latency_ms": 120, "srt_connect_timeout_ms": 3000
    },
    {
      "id": "relay", "name": "Relay Center",
      "platform": "custom", "control": "independent", "auto_start": false,
      "protocol": "srt", "endpoint": "srt://relay.example.net:9000",
      "preset_id": null,
      "encoding": {
        "encoder": "auto", "device": null, "width": 1280, "height": 720,
        "video_kbps": 3000, "audio_kbps": 160, "track": 2,
        "keyframe_sec": 2, "b_frames": 0, "fps_divisor": 1
      },
      "retry_limit": 5, "allow_plaintext": false, "srt_encrypted": true,
      "srt_latency_ms": 120, "srt_connect_timeout_ms": 3000
    }
  ]
}
```

| Item | Rule |
| --- | --- |
| Version | `schema_version` identifies the file format, and `revision` is an edit counter that increments on each save. The plugin rejects unsupported versions or fields, duplicate keys, and out-of-range values. |
| Lists | A profile supports up to 32 destinations and up to 32 presets, and IDs and names must be unique within each list. |
| Startup | Independent destinations do not allow auto-start. `retry_limit` ranges from 0 to 5 attempts and defaults to 5 when omitted. |
| Encoding | When `preset_id` is set, the destination uses that preset's settings. Editing a destination individually copies the active settings and detaches it from the preset. `main` is available only for Linked destinations. `fps_divisor` divides the OBS frame rate. |
| Resource limits | `limits` is optional. `max_kbps` sets the additional streaming budget after subtracting the OBS main stream, traffic from other apps, and a 20% headroom margin. `max_video_sessions` limits dedicated plugin video encoder sessions to between 0 and 32. A value of 0 is an active limit. Omit the object to disable limits. |
| Concurrent edits | The plugin blocks writes while another process holds the same profile open. It rejects stale requests when the profile generation or revision changes. It syncs a temporary file and replaces the target file in the same directory. |
| Recovery | The plugin does not overwrite a corrupted configuration with an empty file. Close OBS, back up the file, and restore a valid copy. |

The platform must be one of `custom`, `chzzk`, `cime`, `twitch`, or `youtube`. Applying Recommendations saves the concrete setting values. Updating the reference table does not automatically modify existing destination settings. `auto` selects only hardware encoder candidates. Users select a GPU from the [automatically discovered device list](encoding.md#graphics-device-selection). The configuration stores only a hash that identifies the selected device. If the device is missing, the plugin holds startup and prompts the user to select a device again.

The NVENC tuning field `nvenc_tuning` defaults to `standard`. Values `p5` and `p6` apply only when the encoder is set to `nvenc`. The plugin omits the default value on save. After applying Recommendations, the plugin stores and exports this field in the same way as presets.

## Transport Options

For [Twitch](platforms.md#twitch), enter only up to the public app path `/app`. CI.ME and Twitch do not support SRT. The plugin parses addresses with the same rules at input time and immediately before startup. The protocol and URL scheme must match. The validator checks the host and port and rejects URL userinfo, queries, fragments, control characters, backslashes, and percent-encoded delimiters. Enter only the public app name in RTMP-family paths. Because [OBS logs server addresses](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-outputs/rtmp-stream.c#L1172-L1207), the plugin does not support server configurations where the path itself is secret. The input dialog informs users that the plugin cannot determine whether an arbitrary string in an address is a key.

| Protocol | Fields and Limits | Failure Behavior |
| --- | --- | --- |
| RTMPS | The plugin separates the server address from the stream key. | The plugin rejects untrusted certificates and hostname mismatches. It never falls back to plaintext. |
| RTMP | Users must consent to plaintext transport per destination and address. | The plugin requires re-confirmation after duplication, address changes, or import. |
| SRT | SRT supports caller mode only and requires an empty address path. The plugin passes the Stream ID and passphrase separately to the Rust sender. Encryption is enabled by default. Version v1 accepts 10 to 79 printable ASCII characters in accordance with the [libsrt passphrase length](https://github.com/Haivision/srt/blob/master/srtcore/srt.h). | When encryption is enabled, the plugin refuses to stream on a missing passphrase, passphrase mismatch, or encryption rejection. Disabling encryption follows the same confirmation flow as plaintext transport. |

SRT passes the port and options as typed parameters to the [caller transport module](../../crates/obs-multistream-srt/). Do not append arbitrary options, passphrases, or a Stream ID to the URL. The module separates media and handshake fields according to the [SRT options](https://github.com/Haivision/srt/blob/master/docs/API/API-socket-options.md). **The Stream ID can remain visible in transit even when the payload is encrypted.** Put only public routing identifiers in the Stream ID and keep keys and passphrases separate.

SRT latency ranges from 1 to 65,535 ms, and the connection timeout ranges from 1 to 15,000 ms. The defaults are 120 ms and 3,000 ms. A 2-second limit applies to send wait and acknowledgment stalls. SRT network latency is separate from OBS stream delay. See [transport implementation limits](reliability.md#output-path-selection) as well.

The profile retains SRT timing options when switching protocols. Saving and importing validate those fields even on RTMP and RTMPS destinations. This keeps an invalid dormant value from breaking export or a later protocol change.

## Export and Import

Select a JSON file from the file picker in Settings. Export converts the applied configuration of the current profile into a portable format. Review the file before sharing because it includes destination names, server addresses, encoding values, and presets. Export excludes credentials, OS key references, graphics device identifiers, per-device streaming limits, and plaintext approvals.

- The export filename must be a new `.json` file. The plugin publishes the completed temporary file with a hard link so it never overwrites an existing file during concurrent saves. Export can fail on file systems that do not support hard links.
- Import reads only regular files up to 128 KiB. It rejects special files, symbolic links, and Windows reparse points. After validating the file and confirming it in the preview, the plugin appends the imported items to the existing draft with new IDs. This step does not save the configuration or start streaming.
- Destinations imported from another profile have auto-start and plaintext consent disabled. Verify the server addresses and complete any required consent and key registration again. The plugin discards prior file picker results if a profile switch or Stop All occurs.

## OS Keychain

GPUI receives only registration status and operation results. When a registration or replacement request arrives, the plugin asks the user to confirm the actual server and destination, then collects the secret in an OBS-side native input dialog. The same rule applies to session-only input. Secrets never cross the [process boundary](architecture.md#separation-of-the-qt-dock-and-gpui).

RTMP-family stream keys or streaming tokens, SRT Stream IDs, and passphrases are stored in the OS keychain by default. The plugin does not provide service login or automatic OAuth token refresh. Keychain storage applies only to destinations added by the plugin. The plugin does not read or migrate credentials from existing OBS accounts or the OBS main stream.

| Platform | Storage Method | Verification Conditions |
| --- | --- | --- |
| Windows x64 and ARM64 | The plugin uses `CRED_TYPE_GENERIC` and `CRED_PERSIST_LOCAL_MACHINE` in [Credential Manager](https://learn.microsoft.com/en-us/windows/win32/api/wincred/ns-wincred-credentialw). | Entries are scoped to the current user and device. The plugin reports a save failure without truncating when an entry exceeds the size limit. |
| macOS Apple Silicon | The plugin stores entries as generic password items in [Keychain Services](https://developer.apple.com/documentation/security/keychain-services) with synchronization disabled. | Test access prompts, denial, and relaunch on an actual signed OBS host. |
| Linux | The plugin uses [Secret Service](https://specifications.freedesktop.org/secret-service/latest/) over the session D-Bus. | Distinguish a missing provider, a locked collection, and denied permission. Verify interface availability on KDE as well. |

Lookup attributes and display names contain only opaque IDs. They never include usernames, servers, token fragments, or raw keys. The binding between an approved server and its key lives inside the protected payload. The keychain protects secrets at rest. Do not assume isolation from other plugins running in the same OBS process or from memory dumps during streaming.

A worker thread looks up credentials immediately before startup. If auto-start requires user interaction, the plugin holds only that row as "Keychain unlock required". Even after the keychain unlocks, the plugin does not start a held destination until the user starts it. If a stop or profile switch occurs during lookup, the plugin discards the late result.

Already authenticated outputs continue running even if the keychain locks. The plugin reuses approved secrets from memory only during bounded retries for the same broadcast and the same server. Manual stop, retry exhaustion, key revocation, profile switch, or shutdown revokes reuse permission. Pure state transitions and GPUI never receive secrets. The runtime inside the OBS process holds the session buffer and passes values only to the transport worker for that attempt.

## Key Lifecycle

1. To use **session-only** credentials, uncheck "Save in OS keychain" in the credential input dialog. If a saved key exists, first click "Delete key" in Settings and confirm deletion in OBS. When the OBS main stream ends or OBS stream delay is enabled, the plugin clears session keys for Linked destinations while keeping keys for Independent destinations. Stop All, profile switches, and shutdown clear all session keys. The plugin does not guarantee erasure of copies retained by OBS or system libraries.
2. **Default storage** uses Windows Credential Manager, macOS Keychain, and Linux Secret Service. The `active` entry in the stored document holds only a random reference ID, a verification value bound to the destination and profile, and a version. The plugin matches the profile identifier, destination ID, normalized connection address, protocol, and encryption policy against the stored entry. It never reads a secret and sends it to another server based solely on a file reference.
3. **Key rotation** proceeds after streaming stops. The plugin writes the new key to the keychain, reads it back to verify, and then replaces the configuration. If the write fails, the plugin keeps the existing key. Only the latest save request for the current profile can complete. If the process exits during a save, the next time the profile opens it uses only the version last committed to the configuration. The plugin deletes the previous key and unused entries one at a time. If deletion fails, the plugin notifies the user and retries the next time the profile opens. Even when the keychain is unavailable, the plugin never stores secrets in plaintext.
4. To enforce **profile boundaries**, the plugin places `.obs-multistream-id` in the profile directory alongside `basic.ini`. This file contains only a path hash and a random number. [OBS profile duplication and renaming](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/widgets/OBSBasic_Profiles.cpp#L93-L139) copies the entire directory. Opening a profile at a new path for the first time issues a new random number and does not automatically migrate settings or keys. Creating a new profile at the same path without the prior identifier file starts fresh. Restoring both the original path and the identifier file recognizes the same profile.
5. **Export and import** run only on user request. The plugin notifies the user that addresses and display names are included. Export strips keys, Stream IDs, references, versions, and approval records, and import disables auto-start. Imported files are appended with new IDs after validation and preview. Import never overwrites existing destinations or connects immediately.
6. **Diagnostics** allow only the destination ID, attempt number, protocol, processing stage, error code, and numeric values with explicit units. They exclude raw server responses, addresses, configuration dumps, user input, and secrets. Inspect OBS's own logs separately.

## Security Tests

| ID | Failure Injection | Pass Criteria |
| --- | --- | --- |
| CS-01 | Import a file containing duplicate identifiers, invalid units or ranges, a newer schema version, and addresses with userinfo or queries. | Zero connections and zero modifications to the original configuration occur. The UI reports only the invalid field names. |
| CS-02 | Inject failures sequentially during key storage, file replacement, and deletion of the previous key. | After restart, the plugin uses only the version referenced by the configuration. It never works around a storage failure with plaintext. |
| CS-03 | Duplicate a destination, change its host or app path, and copy the existing key reference. | The plugin never sends the same key to the new address. It blocks startup when new input or plaintext consent is required. |
| CS-04 | Deliver a delayed save request after duplicating, renaming, or importing a profile. | The prior save does not alter the new configuration. Automatic connections to new destinations and reuse of prior keys are both zero. |
| CS-05 | Induce authentication, connection, and encryption failures using dummy keys, SRT passphrases, and Stream IDs. | The dummy values do not appear in full OBS logs, plugin diagnostics, configurations, or exports, and plaintext fallbacks are zero. |
| CS-06 | Reproduce keychain lock, service outage, access cancellation, and Stop All during lookup in sequence. | The plugin holds only new destinations. Existing streams continue, and delayed responses do not open connections. |
| CS-07 | Terminate the process immediately before and immediately after configuration replacement during dummy token rotation. | On restart, the plugin reads only the referenced version and cleans up orphaned entries. It never passes tokens or approval records to another profile. |
| CS-08 | Submit a session-only key for a destination that already has a saved key. | The plugin rejects replacement and retains the existing key until the user confirms "Delete key". |
| CS-09 | Duplicate and open a profile, delete the original, and rename the copy back to the original name. | The copy does not automatically bind to the original profile's keys or configuration. |
| CS-10 | Enter session keys for both Linked and Independent destinations, then detect the end of the OBS main stream via notifications and periodic status polling. | The plugin clears only Linked destination keys and cancels expired input requests. |
