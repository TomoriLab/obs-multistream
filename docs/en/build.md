# Build and installation

English · [한국어](../ko/build.ko.md)

[README](../../README.md) · [Architecture](architecture.md) · [Verification](verification.md) · [Native CI](../../.github/workflows/native.yml)

## Prerequisites

Use Rust 1.100.1, a C++20 compiler, CMake and Qt 6 Widgets and Network for the same architecture as OBS Studio 33.0.3. CMake must find `libobs` and `obs-frontend-api`. The [SDK preparation script](../../scripts/prepare_obs_sdk.py) verifies SHA-256 digests for files from the [official release](https://github.com/obsproject/obs-studio/releases/tag/33.0.3). Skip that step if a matching SDK is already installed.

| Host | Native toolchain | Build products |
| --- | --- | --- |
| Linux x86_64 | GCC or Clang, CMake 3.24+, Qt 6.5+, development packages for X11, Wayland and Vulkan | `libobs_multistream_plugin.so`, `obs-multistream-settings` |
| Windows x64 | `x86_64-pc-windows-msvc`, Visual Studio 2026 C++ tools, Windows SDK, CMake with VS 18 support | `obs_multistream_plugin.dll`, `obs-multistream-settings.exe` |
| Apple Silicon | `aarch64-apple-darwin`, Xcode and Metal compiler, CMake 3.28+ | `libobs_multistream_plugin.dylib`, `obs-multistream-settings` |

GPUI needs a display and a graphics device at runtime. Noto Sans CJK provides Korean and Japanese glyphs on Linux. Saving credentials on Linux requires a session D-Bus and an unlocked Secret Service collection.

## Linux

These steps prepare an isolated Ubuntu 26.04 build using the OBS SDK. If you use your distribution's OBS package, prefer development packages from the same distribution. The OBS and FFmpeg ABIs must match.

```sh
sudo apt-get update
sudo apt-get install --no-install-recommends \
  build-essential cmake pkg-config curl ca-certificates python3 perl \
  qt6-base-dev libsimde-dev libfontconfig-dev libwayland-dev libxcb1-dev \
  libx11-dev libx11-xcb-dev libxcb-xkb-dev libxkbcommon-dev libxkbcommon-x11-dev \
  libvulkan-dev libpulse0 libjansson4 libssl-dev libclang-dev ffmpeg
CMAKE_PREFIX_PATH="$(python3 scripts/prepare_obs_sdk.py --output target/obs-sdk)"
export CMAKE_PREFIX_PATH
export LD_LIBRARY_PATH="$CMAKE_PREFIX_PATH/lib/x86_64-linux-gnu${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
cargo native-release
python3 scripts/package.py --output target/staged
```

Use the temporary `LD_LIBRARY_PATH` only in the shell where you test the isolated SDK. Keep the shell used to launch your normal OBS installation unchanged. Close OBS before installation. A standard Linux [user plugin directory](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_Linux.cpp) has this layout.

```text
${XDG_DATA_HOME:-$HOME/.local/share}/obs-studio/plugins/
└── obs-multistream/
    ├── obs-multistream.so
    ├── obs-multistream-settings
    └── data/
        ├── LICENSE
        ├── THIRD_PARTY.md
        └── docs/
            └── ko/
                └── THIRD_PARTY.ko.md
```

For a first installation, copy the complete staged directory with the following commands. Packaged or sandboxed versions of OBS may use different search paths.

```sh
plugins="${XDG_DATA_HOME:-$HOME/.local/share}/obs-studio/plugins"
mkdir -p "$plugins"
mkdir "$plugins/obs-multistream" &&
  cp -a target/staged/obs-multistream/. "$plugins/obs-multistream/"
```

## Windows and macOS

Both platforms use the [OBS CMake presets](https://github.com/obsproject/obs-studio/blob/33.0.3/CMakePresets.json) to build libobs and the frontend API. Install Python 3.12 or newer and curl. On Windows, run these commands in an x64 Developer PowerShell.

```powershell
$env:CMAKE_PREFIX_PATH = python scripts/prepare_obs_sdk.py --output "$env:TEMP/obs-multistream-sdk"
if ($LASTEXITCODE -ne 0) { throw "OBS SDK preparation failed" }
cargo native-release
if ($LASTEXITCODE -ne 0) { throw "Native build failed" }
python scripts/package.py --output target/staged
```

On macOS, use a native arm64 terminal. This project targets Apple Silicon and excludes Intel Macs and Rosetta builds.

```sh
test "$(uname -m)" = arm64
xcrun --sdk macosx -f metal
xcrun --sdk macosx -f metallib
export MACOSX_DEPLOYMENT_TARGET=13.0
CMAKE_PREFIX_PATH="$(python3 scripts/prepare_obs_sdk.py --output "$TMPDIR/obs-multistream-sdk")"
export CMAKE_PREFIX_PATH
cargo native-release
python3 scripts/package.py --output target/staged
plutil -lint target/staged/obs-multistream.plugin/Contents/Info.plist
lipo -archs target/staged/obs-multistream.plugin/Contents/MacOS/obs-multistream
```

Keep the Windows `obs-multistream/` directory or macOS `obs-multistream.plugin` bundle intact. Staging leaves installation, signing, notarization and publishing to the release process. Verify discovery and library loading on target machines against the [Windows loader](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_Windows.cpp) and [macOS loader](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_MacOS.mm).

## Development checks

Follow the [Rust workspace checks](rust.md#boundaries-and-checks) to run the domain tests. Building an installable module requires `cargo native` or `cargo native-release`. Launch the settings window with `--demo` to use only synthetic configuration and status data.

```sh
cargo native
target/debug/obs-multistream-settings --demo
```

Packaging reads `target/<profile>` by default. Supply `--target-dir` if Cargo uses a different target directory. SDK preparation and packaging require a fresh output directory. Choose a new path or remove only your own verified temporary files.
