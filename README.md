# OBS Multistream

English · [한국어](docs/ko/README.ko.md)

OBS Multistream is a Rust plugin for OBS Studio that streams to multiple RTMP, RTMPS and SRT destinations. Control each destination from one dock. Destinations can follow the main OBS stream or run independently. Outputs with matching settings share H.264 hardware encoders and AAC encoders.

**Development build 0.1.0** · OBS Studio 33.0.3 · Rust 1.100.1 · Apache-2.0

Download a [Native builds artifact](https://github.com/TomoriLab/obs-multistream/actions/workflows/native.yml) for Windows x64 or ARM64, Linux x86_64 or AArch64, or macOS on Apple Silicon. The [installation guide](docs/en/build.md) covers Windows Setup, macOS PKG, DEB, RPM, Arch packages and portable archives. Streaming tests run on Linux with OBS and NVIDIA NVENC against local receivers. See the [verification report](docs/en/verification.md) for platform coverage and endurance tests.

## Start streaming

1. Open **Docks → Multistream → Settings** in OBS. You can also use **Tools → Multistream Settings**.
2. Add a destination and enter a public server URL such as `rtmps://example.net/live` or `srt://example.net:9000`. Register the key or passphrase in the separate OBS credential dialog.
3. Choose **Follow OBS** to stop the destination when the main stream stops. Enable **Auto-start** to start both together. **Independent** destinations can run while the main stream is offline and do not inherit its broadcast delay.
4. Choose a shared preset or set the resolution, bitrate and mixer track for this destination. Leave [GPU selection](docs/en/encoding.md#graphics-device-selection) on automatic or pick a detected model. Compare the [CHZZK, CI.ME, Twitch and YouTube recommendations](docs/en/platforms.md). Save your changes and review which destinations will start.
5. Stop a single destination from its row. **Stop all extra streams** cancels all plugin streams and retries. The main OBS stream and recording continue.

The dock is a Qt widget. Settings run in a separate native [GPUI](https://gpui.rs/) process. Closing the window leaves active streams running. The interface follows the OBS language. [PO catalogs](i18n/README.md) cover English, Korean and Japanese.

![YouTube profile and CHZZK simulcast options in the GPUI settings window](docs/screenshots/recommendations-dark-en.png)

[First run](docs/screenshots/first-run-en.png) · [Connection settings](docs/screenshots/connection-en.png) · [CI.ME 4K](docs/screenshots/cime-4k-en.png) · [Twitch](docs/screenshots/twitch-50-en.png) · [UI design](docs/en/design.md) · [Service names and logos](docs/en/design.md#platform-names-and-logos)

## Build and run

Install rustup, Python 3.12 or later, CMake 3.24 or later (3.28 or later to build the OBS SDK), a C++20 compiler and development files for libobs, obs-frontend-api and Qt 6 matching your OBS installation. Follow the [platform build instructions](docs/en/build.md) for GPUI dependencies and SDK setup.

```sh
cargo native-release
python3 -m scripts.packaging.stage --output target/staged
```

For installers and matching source, use `python3 -m scripts.packaging --output target/packages/current` in a clean Git checkout with the [packaging tools](docs/en/build.md#build-from-source). Use a new output directory. On Linux, copy the entire staged `obs-multistream/` directory to the OBS user plugin directory. Keep the settings executable beside the module. Building and staging leave the installed OBS files untouched.

To preview the Linux settings window with synthetic data and no credentials or streaming, run

```sh
OBS_MULTISTREAM_LOCALE=en target/release/obs-multistream-settings --demo
```

## Development and verification

```sh
cargo fmt-check
cargo lint
cargo test-all
cargo test-release
python3 tests/policy/workspace.py
python3 scripts/sync_i18n.py --check
```

[Domains and TDD](docs/en/architecture.md) · [Rust 1.100.1](docs/en/rust.md) · [Development plan](PLAN.md) · [Controls](docs/en/features.md) · [Stream reliability](docs/en/reliability.md) · [Settings and credentials](docs/en/settings.md) · [Security review](docs/en/security.md)

The project's original source is licensed under the [Apache License 2.0](LICENSE). Review the [third-party notices and distribution requirements](THIRD_PARTY.md) before distributing a binary linked to OBS.
