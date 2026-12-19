# Install or build OBS Multistream

English · [한국어](../ko/build.ko.md)

[README](../../README.md) · [Packaging templates](../../packaging/) · [Verification](verification.md) · [Native CI](../../.github/workflows/native.yml)

## Download a package

Open a successful [Native builds run](https://github.com/TomoriLab/obs-multistream/actions/workflows/native.yml) for your commit. Choose a push or a manual run. Pull requests check the packages without uploading them. Sign in to GitHub and download the artifact whose name ends in the Rust target below. Extract the outer Actions ZIP before choosing an installer or portable archive. Use the architecture of the installed **OBS process**. Close OBS and the settings window before installing or upgrading.

| System | Artifact suffix | Installer | Manual installation |
| --- | --- | --- | --- |
| Windows x64 | `x86_64-pc-windows-msvc` | `windows-x64-setup.exe` | `windows-x64.zip` |
| Windows ARM64 | `aarch64-pc-windows-msvc` | `windows-arm64-setup.exe` | `windows-arm64.zip` |
| macOS 13+ on Apple Silicon | `aarch64-apple-darwin` | `macos-arm64.pkg` | `macos-arm64.zip` |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | DEB, RPM, Arch package | `linux-x86_64.tar.gz` |
| Linux AArch64 | `aarch64-unknown-linux-gnu` | DEB, RPM, Arch package | `linux-aarch64.tar.gz` |

Each artifact contains `SHA256SUMS` and the matching source archive. In the extracted directory run `sha256sum -c SHA256SUMS` on Linux or `shasum -a 256 -c SHA256SUMS` on macOS. On Windows, open PowerShell in a fresh directory containing the files from a single artifact.

```powershell
$entries = @(Get-Content -LiteralPath .\SHA256SUMS -ErrorAction Stop)
$files = @(Get-ChildItem -LiteralPath . -File -Filter 'obs-multistream-*' -ErrorAction Stop)
if ($entries.Count -ne 3 -or $files.Count -ne 3) { throw 'Unexpected Windows package contents' }
foreach ($file in $files) {
    $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256 -ErrorAction Stop).Hash
    if ($entries -notcontains "$hash  $($file.Name)") { throw "Checksum mismatch for $file" }
}
```

Before installing, check the repository, commit and run ID. Compare the outer ZIP's SHA-256 with the artifact digest reported by GitHub. The inner checksums detect damaged or missing files. Development artifacts expire after 14 days. The Linux packages and Windows installers are unsigned. The macOS bundle has an ad hoc signature. The PKG has no Developer ID signature or notarization. If local security policy blocks installation, build from the reviewed source or use an approved signed package. Keep system protections enabled.

## Windows

Use native x64 OBS on x64 Windows or native ARM64 OBS on Windows ARM64. [Inno Setup checks the operating system architecture](https://jrsoftware.org/ishelp/topic_archidentifiers.htm). Run the matching setup executable with administrator rights. It installs the module, settings application and notices in `%ProgramData%\obs-studio\plugins\obs-multistream\`. To upgrade a manual installation, move its folder out of the plugin directory first. Use Windows **Installed apps** to remove a managed installation.

Use Setup for the shared installation so it can restrict write access to the plugin directory. For [portable OBS](https://obsproject.com/kb/legacy-plugin-developer-info), extract the inner ZIP and copy the entire `obs-multistream\` folder into `plugins\` at the root of your private portable OBS installation. OBS 33 expects the DLL directly in the plugin folder. Keep the helper EXE beside it. Avoid duplicate installations.

## macOS

Open the PKG to install the plugin for the current user. For manual installation, extract the inner ZIP and copy the entire `obs-multistream.plugin` bundle to `~/Library/Application Support/obs-studio/plugins/`. Remove that bundle to uninstall it. Only native Apple Silicon OBS is supported.

```text
obs-multistream.plugin/
└── Contents/
    ├── Info.plist
    ├── MacOS/
    │   ├── obs-multistream
    │   └── obs-multistream-settings
    ├── Resources/
    │   ├── LICENSE
    │   ├── GPL-3.0.txt
    │   ├── SOURCE.txt
    │   ├── THIRD_PARTY.md
    │   ├── THIRD_PARTY_LICENSES.txt
    │   └── docs/ko/THIRD_PARTY.ko.md
    └── _CodeSignature/CodeResources
```

The [OBS 33 macOS loader](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_MacOS.mm#L31-L41) resolves the extensionless executable by bundle name. The deployment build links a native arm64 Mach-O bundle from the Rust static library and Qt bridge. It follows [Apple's bundle layout](https://developer.apple.com/library/archive/documentation/CoreFoundation/Conceptual/CFBundles/BundleTypes/BundleTypes.html) and the [OBS per-user installer template](https://github.com/obsproject/obs-plugintemplate/blob/3e7d7ac3b5342cd7d9b88890b9c70b472d1520fc/cmake/macos/resources/distribution.in). Ad hoc signing covers the helper first and the bundle second. The installer has no installation scripts.

## Linux

Use **one** package matching the CPU, library ABI and OBS installation prefix. Use native OBS 33 under `/usr`. The build SDK and recommended OBS version are 33.0.3. DEB and Arch packages require 33.0.3 or later in the 33.x series. The RPM also accepts 33.0.1 and 33.0.2 for distributions such as openSUSE Tumbleweed. All three exclude OBS 34. A distribution may ship a different OBS version, Qt or glibc. If the package manager cannot resolve the dependencies, use a matching local build. Do not force installation.

Check `command -v obs` before choosing a package. The [official Ubuntu 26.04 x86_64 DEB for OBS 33.0.3](https://github.com/obsproject/obs-studio/releases/tag/33.0.3) installs `/usr/local/bin/obs` and searches under `/usr/local`. For this build, skip the system packages and use the TAR.GZ instructions below.

The following examples use version 0.1.0 and run from the extracted Actions artifact.

| Distribution | Install | Remove |
| --- | --- | --- |
| Debian or Ubuntu | `sudo apt install ./obs-multistream_0.1.0_$(dpkg --print-architecture).deb` | `sudo apt remove obs-multistream` |
| RPM with DNF | `sudo dnf install ./obs-multistream-0.1.0-1.$(uname -m).rpm` | `sudo dnf remove obs-multistream` |
| openSUSE Tumbleweed | `sudo zypper install ./obs-multistream-0.1.0-1.$(uname -m).rpm` | `sudo zypper remove obs-multistream` |
| Arch Linux or Arch Linux ARM | `sudo pacman -U ./obs-multistream-0.1.0-1-$(uname -m).pkg.tar.zst` | `sudo pacman -R obs-multistream` |

DEB uses `/usr/lib/<multiarch>/obs-modules/plugins/`, RPM uses `/usr/lib64/obs-modules/plugins/` and Arch uses `/usr/lib/obs-modules/plugins/`. Each installs the helper beside the module and resources under `/usr/share/obs/obs-modules/plugins/obs-multistream/`. ARM packages require a matching native OBS package. Its availability varies by distribution. The plugin uses encoders supplied by OBS and the OS. Check that the desired encoder is available in OBS before starting a stream.

For a first per-user installation, extract the TAR.GZ archive in the [OBS 33 Linux loader's data directory](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_Linux.cpp#L126-L145).

```sh
plugins="${XDG_DATA_HOME:-$HOME/.local/share}/obs-studio/plugins"
mkdir -p "$plugins"
mkdir "$plugins/obs-multistream" &&
  tar -xzf "obs-multistream-0.1.0-linux-$(uname -m).tar.gz" -C "$plugins"
```

Remove that plugin directory to uninstall a manual copy. Flatpak and other sandboxes may have different plugin locations and library ABIs. The native packages do not install Flatpak extensions. Keep the existing OBS profile and keychain intact when removing software. Use **Delete key** in the plugin first if you also want to remove saved credentials.

## Build from source

Use Rust 1.100.1, CMake 3.28 or newer, Python 3.12+, curl, a C++20 compiler, libobs, obs-frontend-api and Qt 6 matching the target OBS. The [SDK script](../../scripts/prepare_obs_sdk.py) checks SHA-256 against pinned [OBS 33.0.3 release assets](https://github.com/obsproject/obs-studio/releases/tag/33.0.3). It extracts the Ubuntu x86_64 SDK or builds the two libraries from source for Linux ARM64, Windows and macOS. Skip SDK preparation if your system already has matching development files.

- **Linux** — The [native workflow](../../.github/workflows/native.yml) lists the Ubuntu compiler, Qt, X11, Wayland, Vulkan and FFmpeg packages. Full packaging requires `dpkg-dev rpm rpm2cpio cpio makepkg pacman-package-manager fakeroot zstd libarchive-tools`. Run as an ordinary user. GPUI needs a display and graphics driver at runtime. Use Noto Sans CJK for Korean and Japanese, and a Secret Service provider on the session D-Bus for credentials.
- **Windows** — Use a native Visual Studio 2026 toolchain, Windows SDK and Inno Setup 6.7.1. On ARM64, first set `$env:CMAKE_GENERATOR_PLATFORM = 'ARM64'` in Developer PowerShell. On either architecture, set `$env:CMAKE_PREFIX_PATH = python scripts/prepare_obs_sdk.py --output "$env:TEMP/obs-sdk"`. Run commands starting with `python3` below using `python` on Windows.
- **macOS** — Use arm64 Xcode and the Metal compiler. Confirm `xcrun -f metal` and `xcrun -f metallib`. Set `export MACOSX_DEPLOYMENT_TARGET=13.0`.

Run from the repository root. On Linux and macOS, prepare the SDK with these commands.

```sh
CMAKE_PREFIX_PATH="$(python3 scripts/prepare_obs_sdk.py --output target/obs-sdk)"
export CMAKE_PREFIX_PATH
```

For development, stage the current profile in a fresh directory. This works with the supplied source archive. Staging does not install the plugin or produce the final signed macOS bundle.

```sh
cargo native-release
python3 -m scripts.packaging.stage --output target/staged
```

For a complete installer set, use a clean Git checkout at the requested revision. The packaging command runs `cargo native-release` and includes the Git source archive. Each output directory must be new.

```sh
cargo fetch --locked
python3 -m scripts.packaging --output target/packages/current
python3 tests/packaging/verify.py target/packages/current target/unpacked
```

[Metadata](../../packaging/manifest.toml) supplies package names and architecture mappings. The renderer reads platform templates from [debian](../../packaging/debian/), [rpm](../../packaging/rpm/), [arch](../../packaging/arch/), [windows](../../packaging/windows/) and [macos](../../packaging/macos/). [Generators](../../scripts/packaging/) work in private temporary directories, reject unresolved substitutions and leave the templates unchanged. See [package tests](../../tests/packaging/) and [distribution notices](../../THIRD_PARTY.md).
