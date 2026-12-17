# 빌드와 설치

[English](../en/build.md) · 한국어

[README](README.ko.md) · [도메인 구조](architecture.ko.md) · [검증 기록](verification.ko.md) · [네이티브 CI](../../.github/workflows/native.yml)

## 준비

OBS Studio 33.0.3과 같은 아키텍처의 Rust 1.100.1, C++20 컴파일러, CMake와 Qt 6 Widgets·Network가 필요하다. CMake가 `libobs`와 `obs-frontend-api`를 찾을 수 있어야 한다. [OBS SDK 준비 스크립트](../../scripts/prepare_obs_sdk.py)는 [공식 릴리스](https://github.com/obsproject/obs-studio/releases/tag/33.0.3)의 SHA-256을 검증한다. SDK가 설치돼 있으면 이 단계를 건너뛸 수 있다.

| 호스트 | 네이티브 툴체인 | 생성 파일 |
| --- | --- | --- |
| Linux x86_64 | GCC 또는 Clang, CMake 3.24 이상, Qt 6.5 이상, X11·Wayland·Vulkan 개발 패키지 | `libobs_multistream_plugin.so`, `obs-multistream-settings` |
| Windows x64 | `x86_64-pc-windows-msvc`, Visual Studio 2026 C++ 도구, Windows SDK, VS 18을 지원하는 CMake | `obs_multistream_plugin.dll`, `obs-multistream-settings.exe` |
| Apple Silicon | `aarch64-apple-darwin`, Xcode와 Metal 컴파일러, CMake 3.28 이상 | `libobs_multistream_plugin.dylib`, `obs-multistream-settings` |

GPUI는 실행할 때만 표시할 창과 그래픽 장치가 필요하다. Linux의 한글·일본어 표시에 Noto Sans CJK를 권장한다. Linux 키 저장에는 세션 D-Bus와 잠금 해제된 Secret Service가 필요하다.

## Linux

Ubuntu 26.04의 별도 빌드 환경에서는 다음 패키지와 공식 SDK로 준비할 수 있다. 배포판에서 설치한 OBS를 사용한다면 같은 배포판의 개발 패키지를 우선한다. OBS와 FFmpeg의 ABI가 맞아야 한다.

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

`LD_LIBRARY_PATH`는 격리된 SDK를 검사할 때만 이 셸에서 사용한다. 사용자 OBS를 실행하는 셸의 라이브러리 검색 경로를 바꾸지 않는다. 설치 전에는 OBS를 종료한다. 일반 Linux 설치에서 [사용자 플러그인 디렉터리](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_Linux.cpp)는 다음과 같이 구성한다.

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

기존 설치가 없는 경우에만 다음 명령으로 복사할 수 있다. 개별 OBS 패키지의 설치 경로와 격리 정책은 다를 수 있다.

```sh
plugins="${XDG_DATA_HOME:-$HOME/.local/share}/obs-studio/plugins"
mkdir -p "$plugins"
mkdir "$plugins/obs-multistream" &&
  cp -a target/staged/obs-multistream/. "$plugins/obs-multistream/"
```

## Windows와 macOS

두 플랫폼에서는 [OBS 소스의 CMake 프리셋](https://github.com/obsproject/obs-studio/blob/33.0.3/CMakePresets.json)으로 libobs와 프런트엔드 API를 준비한다. Python 3.12 이상과 curl이 필요하다. Windows에서는 x64 개발자 PowerShell에서 실행한다.

```powershell
$env:CMAKE_PREFIX_PATH = python scripts/prepare_obs_sdk.py --output "$env:TEMP/obs-multistream-sdk"
if ($LASTEXITCODE -ne 0) { throw "OBS SDK preparation failed" }
cargo native-release
if ($LASTEXITCODE -ne 0) { throw "Native build failed" }
python scripts/package.py --output target/staged
```

macOS에서는 arm64 터미널에서 다음과 같이 빌드한다. Intel Mac과 Rosetta 빌드는 대상에서 제외한다.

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

Windows의 `obs-multistream/`과 macOS의 `obs-multistream.plugin`은 각각 한 단위로 취급한다. 패키징은 설치, 코드 서명, 공증 또는 외부 게시를 수행하지 않는다. [Windows 로더](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_Windows.cpp)와 [macOS 로더](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_MacOS.mm)의 실제 탐색 경로와 라이브러리 로드를 배포용 호스트에서 검증한다.

## 개발 중 확인

도메인 시험은 [워크스페이스 검사](rust.ko.md#경계와-검사)를 따른다. 기본 기능만 켜고 만든 라이브러리는 네이티브 OBS에 설치할 수 없다. `cargo native` 또는 `cargo native-release`를 사용한다. GPUI 창만 확인할 때는 `--demo`를 붙인다. 데모는 가상 설정과 상태만 사용한다.

```sh
cargo native
target/debug/obs-multistream-settings --demo
```

패키징의 입력은 `target/<profile>`이다. 다른 경로를 사용한 빌드에서는 `--target-dir`을 지정한다. SDK 준비와 패키징은 기존 출력 디렉터리를 덮어쓰지 않는다. 새 경로를 지정하거나 확인을 끝낸 임시 디렉터리만 정리한다.
