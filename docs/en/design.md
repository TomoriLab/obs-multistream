# Native UI Design

English · [한국어](../ko/design.ko.md)

[Feature Specification](features.md), [Architecture and Development Rules](architecture.md), [Keychain](settings.md)

## Captured Screens

The first-run window offers only adding a destination and importing settings. After you add a server, you can edit its display name immediately. Clicking a row in the sidebar changes the active editing target, and clicking its checkbox includes the destination in the pre-start check. Each row shows both the status and the transport method of a destination.

![First-run screen](../screenshots/first-run-en.png)

[Korean](../screenshots/settings-ko.png), [English](../screenshots/settings-en.png), [Japanese](../screenshots/settings-jp.png), [Unsaved changes confirmation](../screenshots/confirm-en.png)

![GPUI screen separating connection, permissions, and start mode](../screenshots/connection-en.png)

Wide windows display Recommendations and the multistream plan side by side. Narrow windows switch to a single column and scroll only the main body. You select System, Light, or Dark under the appearance mode in the sidebar. Press Ctrl+Shift+L, or Command+Shift+L on macOS, to toggle the current brightness. This selection applies only to the current Settings window.

![Dark mode YouTube Recommendations and CHZZK multistream budget](../screenshots/recommendations-dark-en.png)

[CI.ME 4K candidate](../screenshots/cime-4k-en.png), [Twitch 50 fps recommendation](../screenshots/twitch-50-en.png), [Twitch official server selection](../screenshots/twitch-server-en.png)

The screenshots show a live GPUI window on Linux populated with synthetic data. The code that renders backgrounds and active states lives in [theme.rs](../../crates/obs-multistream-settings/src/presentation/theme.rs). The repository separates [tests](../../tests/settings/theme.rs) that verify geometry and colors from [screenshot capture](../../tests/settings/appearance.py).

### OBS Dock

The dock renders the same native widget using synthetic states. Inside the dock, the UI follows the host palette and font. Start, Stop, and Cancel buttons show both an icon and a text label, and retry indicators and plaintext warnings also appear as text. The button to stop all additional streams stays outside the scrollable area.

| Light Theme | Dark Theme | High Contrast |
| --- | --- | --- |
| ![Light dock](../screenshots/light-dock-en.png) | ![Dark dock](../screenshots/dark-dock-en.png) | ![High-contrast dock](../screenshots/high-contrast-en.png) |

The [secure input dialog](../screenshots/dark-credentials-en.png) hides accessibility values and input method queries even while the password is temporarily revealed. Native regression checks run in [dock.cpp](../../tests/obs/dock.cpp).

## Platform Names and Logos

A review on December 18, 2026 verified the [CHZZK official logo download and usage guidelines](https://help.naver.com/service/30044/contents/23364?osType=COMMONOS). The guidelines prohibit arbitrary changes to the official logo's shape or color and prohibit commercial use. They also prohibit uses that imply affiliation or endorsement without prior agreement. The official guidelines list color changes, drop shadows, outlines, gradients, skewing, and combining the logo with other symbols as practices to avoid.

This project displays CHZZK as plain text to identify the service. The source code, packages, mockups, and screenshots exclude both the official logo and any drawings modeled after it. Destination [icons](../../crates/obs-multistream-settings/src/presentation/view/icons.rs) accept only the protocol as input. RTMP uses a broadcast wave icon, RTMPS uses a shield icon, and SRT uses a waveform icon. Forks and published images also avoid imitating the logo with stylized service names. A [regression check](../../tests/test_policy.py) inspects icon code for platform branching and scans for bundled third-party service assets. Pre-release checks also inspect live screenshots and documentation images.

## Platform Design Mockups

The left side shows the Qt dock running inside OBS. The right side shows the Rust GPUI Settings window running in a separate process. The three images below are static mockups created for early layout review. Use the captured screenshots above as the reference for the current implementation.

### Windows

![Minimal dock with Fluent 2 styling and per-destination Recommendations comparison](../design/native-windows.png)

### macOS Apple Silicon

![macOS dock and Settings window using a segmented control](../design/native-macos.png)

### Linux

![OBS dock following the Qt palette and opaque Settings window](../design/native-linux.png)

## Screen Responsibilities

| Task | Qt Dock | GPUI Settings |
| --- | --- | --- |
| Stream Monitoring | Active and total destination counts, destination name, protocol, Linked or Independent status, state, and short reason. | Estimated video encoder session and audio session counts, registered encoders, bitrates, error reasons, and pending changes for the next start. |
| Stream Control | Per-destination start, cancel, and stop actions, plugin-wide Stop All, and opening Settings. | Displays multi-destination selection and pre-start check results, and requests starting the selected destinations. The OBS controller makes the final decision. |
| Settings | Displays only destination status and key status. | Provides adding, duplicating, and deleting destinations, server configuration, encoding, per-platform Recommendations comparison, and Review of changes. |
| Credentials | Opens a separate native secure input dialog when needed. | Sends only registration, replacement, and deletion requests. It never reads or displays existing keys. |

Opening Settings never locks OBS. The dock pins Stop All to the bottom outside the scrollable list and separates it from Start actions. A single click cancels any in-progress starts and retries without a confirmation dialog and invalidates earlier start approvals in an open Settings window. Stop All must also remain accessible from the OBS Tools menu even when the dock is hidden.

## Design System

On Windows, the main window uses Mica, and transient confirmation and file operations request GPUI's `Blurred` background. The UI indicates selection with a tab underline and a left-edge indicator on the selected row. On macOS, the window keeps native window buttons and title bar and indicates navigation state through a translucent sidebar, segmented controls, and selected-row color. On Linux Wayland, the window requests background blur when the compositor supports it. On X11, the UI maintains the same visual hierarchy on an opaque surface.

Whenever the OBS main stream or any additional stream is active, the UI disables system background effects. Input areas and body content remain visually distinct for readability. Discarding unsaved changes and deleting keys open separate confirmation dialogs that focus Cancel first. Pressing Esc cancels the dialog, and pressing Tab moves focus between the two buttons. Differences in compositor support and accessibility settings require additional verification on each target operating system.

The UI follows [Fluent 2](https://fluent2.microsoft.design/) and the [Apple Human Interface Guidelines](https://developer.apple.com/design/human-interface-guidelines/). Common status names and safety behaviors stay identical across platforms, while window presentation and interaction patterns follow platform conventions.

| Aspect | Windows | macOS arm64 | Linux |
| --- | --- | --- | --- |
| Material | Uses [Fluent 2 Acrylic](https://fluent2.microsoft.design/material) as a single layer for transient menus and floating overlays. | Applies [HIG materials](https://developer.apple.com/design/human-interface-guidelines/materials) only to navigation and control regions. | Uses the OBS and Qt palette with an opaque background by default. |
| Settings Layout | Left destination list, tabs, and Apply followed by Cancel button order. | Destination sidebar, segmented control, and Cancel followed by Apply button order. | Fluent spacing scale and system button order. |
| Fonts | Segoe UI Variable with system fallback fonts. | System UI font with Korean fallback fonts. | Desktop default font. |
| Keyboard | Ctrl-based shortcuts. | Command-based shortcuts following [macOS keyboard conventions](https://developer.apple.com/design/human-interface-guidelines/designing-for-macos). | Desktop default keymap. |

The dock preserves the theme and font scaling configured in OBS. The base spacing unit is 4 from the [Fluent layout](https://fluent2.microsoft.design/layout) scale. Inner padding values of 8, 12, and 16, a row divider height of 1, and a minimum control height of 32 form the project baseline in logical units. Status labels and numeric values sit on opaque surfaces and pair green or warning colors with text. Numeric readouts keep stable widths so digit changes never shift neighboring controls.

Following the [Microsoft material guidance](https://learn.microsoft.com/en-us/windows/apps/design/style/acrylic), the UI falls back to solid colors when reduced transparency, high contrast, or battery saver mode is active. The same fallback applies when render lag occurs during a live broadcast or when the platform lacks support for the material. The UI avoids OBS preview capture, per-row blur, continuous animations, and separate render timers. None of the three platforms use a WebView.

## UI Acceptance Criteria

The table below lists the release test criteria for each platform. The [verification record](verification.md) tracks actual execution coverage.

| ID | Verification |
| --- | --- |
| DS-01 | At a width of 320 logical units and 200% text scaling, the user reaches Stop All without horizontal scrolling. Destination names wrap when needed, and statuses and buttons remain unclipped. |
| DS-02 | The user can inspect status, configure settings, cancel, and stop streams using only the keyboard. Pressing Esc cancels editing and returns focus to the invoking control. Stop All is never the default Enter action. Key repeat and double-clicking never trigger an opposing command. |
| DS-03 | Following [Fluent accessibility standards](https://fluent2.microsoft.design/accessibility), normal text meets at least a 4.5:1 contrast ratio, and essential control borders and focus indicators meet at least a 3:1 contrast ratio. Each of Light, Dark, High Contrast, and reduced transparency modes passes testing individually. |
| DS-04 | When the GPUI process hangs, terminates forcefully, or runs an older version, the dock's stop controls and active broadcasts continue uninterrupted. On restart, the UI reloads the current state and never replays unsaved commands. |
| DS-05 | On physical hardware, closing the Settings window leaves no lingering GPUI process or dedicated GPU resources. Focus handling and keyboard navigation never intercept OBS hotkeys. |
