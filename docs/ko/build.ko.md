# OBS Multistream 설치와 빌드

[English](../en/build.md) · 한국어

[README](README.ko.md) · [패키지 템플릿](../../packaging/) · [검증 기록](verification.ko.md) · [네이티브 CI](../../.github/workflows/native.yml)

## 패키지 다운로드

GitHub에 로그인하고 [Native builds 실행 목록](https://github.com/TomoriLab/obs-multistream/actions/workflows/native.yml)에서 원하는 커밋의 푸시 또는 수동 실행 중 성공한 항목을 연다. 풀 리퀘스트에서는 패키지를 검사하고 업로드는 생략한다. **설치한 OBS 프로세스의 아키텍처**에 맞는 아티팩트를 아래 표에서 찾는다. Actions에서 내려받은 바깥쪽 ZIP을 풀고 설치 파일과 수동 설치용 압축본 중 하나를 선택한다. 설치하거나 업데이트하기 전에 OBS와 설정 창을 닫는다.

| 운영체제 | 아티팩트 이름 끝부분 | 설치 파일 | 수동 설치용 파일 |
| --- | --- | --- | --- |
| Windows x64 | `x86_64-pc-windows-msvc` | `windows-x64-setup.exe` | `windows-x64.zip` |
| Windows ARM64 | `aarch64-pc-windows-msvc` | `windows-arm64-setup.exe` | `windows-arm64.zip` |
| macOS 13 이상 Apple Silicon | `aarch64-apple-darwin` | `macos-arm64.pkg` | `macos-arm64.zip` |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | DEB, RPM, Arch 패키지 | `linux-x86_64.tar.gz` |
| Linux AArch64 | `aarch64-unknown-linux-gnu` | DEB, RPM, Arch 패키지 | `linux-aarch64.tar.gz` |

각 아티팩트에는 `SHA256SUMS`와 같은 커밋의 소스 압축본이 들어 있다. 압축을 푼 폴더에서 Linux는 `sha256sum -c SHA256SUMS`, macOS는 `shasum -a 256 -c SHA256SUMS`로 검사한다. Windows는 한 아티팩트만 푼 새 폴더에서 PowerShell로 다음 명령을 실행한다.

```powershell
$entries = @(Get-Content -LiteralPath .\SHA256SUMS -ErrorAction Stop)
$files = @(Get-ChildItem -LiteralPath . -File -Filter 'obs-multistream-*' -ErrorAction Stop)
if ($entries.Count -ne 3 -or $files.Count -ne 3) { throw 'Unexpected Windows package contents' }
foreach ($file in $files) {
    $hash = (Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256 -ErrorAction Stop).Hash
    if ($entries -notcontains "$hash  $($file.Name)") { throw "Checksum mismatch for $file" }
}
```

설치 전 저장소, 커밋과 실행 ID를 확인한다. 바깥쪽 ZIP의 SHA-256은 GitHub에 표시된 아티팩트 해시와 비교한다. 내부 체크섬으로는 파일 손상과 누락을 확인한다. 개발용 아티팩트는 14일간 보관한다. Linux 패키지와 Windows 설치 프로그램은 서명하지 않았다. macOS 번들은 임시 서명했고 PKG에는 Developer ID 서명과 공증이 없다. 운영체제가 설치를 차단하면 보안 설정을 유지한 상태에서 검토한 소스로 직접 빌드하거나 승인된 서명본을 사용한다.

## Windows

x64 Windows는 x64 OBS를, Windows ARM64는 ARM64 OBS를 사용한다. [Inno Setup은 운영체제 아키텍처를 확인한다](https://jrsoftware.org/ishelp/topic_archidentifiers.htm). 아키텍처에 맞는 설치 프로그램을 관리자 권한으로 실행한다. 모듈, 설정 앱과 고지 파일은 `%ProgramData%\obs-studio\plugins\obs-multistream\`에 설치된다. 수동으로 설치한 버전이 있다면 기존 폴더를 플러그인 경로 밖으로 옮긴 뒤 설치한다. 설치 프로그램으로 설치한 경우 Windows **설치된 앱**에서 제거한다.

공용 폴더에 설치할 때는 설치 프로그램을 사용해 플러그인 디렉터리의 쓰기 권한을 제한한다. [포터블 OBS](https://obsproject.com/kb/legacy-plugin-developer-info)는 안쪽 ZIP을 풀고 `obs-multistream\` 폴더 전체를 본인 전용 포터블 OBS 루트의 `plugins\`에 복사한다. OBS 33은 플러그인 폴더 바로 아래에서 DLL을 찾는다. 설정 EXE도 DLL과 같은 위치에 둔다. 여러 위치에 중복 설치하지 않는다.

## macOS

PKG를 열어 현재 사용자 계정에 설치한다. 수동 설치 시 안쪽 ZIP을 풀고 `obs-multistream.plugin` 번들 전체를 `~/Library/Application Support/obs-studio/plugins/`에 복사한다. 제거할 때는 해당 번들을 삭제한다. Apple Silicon용 네이티브 OBS만 지원한다.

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

[OBS 33 macOS 로더](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_MacOS.mm#L31-L41)는 번들과 같은 이름의 확장자 없는 실행 파일을 찾는다. 배포 빌드는 Rust 정적 라이브러리와 Qt 브리지를 arm64 Mach-O 번들로 링크한다. [Apple 번들 구조](https://developer.apple.com/library/archive/documentation/CoreFoundation/Conceptual/CFBundles/BundleTypes/BundleTypes.html)와 [OBS 사용자별 설치 템플릿](https://github.com/obsproject/obs-plugintemplate/blob/3e7d7ac3b5342cd7d9b88890b9c70b472d1520fc/cmake/macos/resources/distribution.in)을 따른다. 설정 앱과 번들 순서로 임시 서명한다. 설치 스크립트는 포함하지 않는다.

## Linux

CPU, 라이브러리 ABI, OBS 설치 경로에 맞는 패키지 **하나만** 사용한다. 시스템 패키지는 `/usr` 아래 설치된 네이티브 OBS 33용이다. 빌드 SDK와 권장 OBS 버전은 33.0.3이다. DEB와 Arch 패키지는 33.0.3 이상 33.x가 필요하다. RPM은 openSUSE Tumbleweed 등에서 제공하는 33.0.1과 33.0.2도 허용한다. 세 형식 모두 OBS 34는 제외한다. 배포판에 따라 OBS, Qt, glibc 버전이 다르다. 의존성을 충족하지 못하면 강제로 설치하지 말고 해당 환경에서 직접 빌드한다.

패키지를 고르기 전에 `command -v obs`로 실행 파일 위치를 확인한다. [OBS 33.0.3의 공식 Ubuntu 26.04 x86_64 DEB](https://github.com/obsproject/obs-studio/releases/tag/33.0.3)는 `/usr/local/bin/obs`를 설치하고 `/usr/local` 아래에서 플러그인을 찾는다. 이 경우 아래 표를 건너뛰고 TAR.GZ 설치 절차를 따른다.

아래 명령은 0.1.0 기준이며 Actions 압축을 푼 폴더에서 실행한다.

| 배포판 | 설치 | 제거 |
| --- | --- | --- |
| Debian·Ubuntu | `sudo apt install ./obs-multistream_0.1.0_$(dpkg --print-architecture).deb` | `sudo apt remove obs-multistream` |
| DNF를 쓰는 RPM 배포판 | `sudo dnf install ./obs-multistream-0.1.0-1.$(uname -m).rpm` | `sudo dnf remove obs-multistream` |
| openSUSE Tumbleweed | `sudo zypper install ./obs-multistream-0.1.0-1.$(uname -m).rpm` | `sudo zypper remove obs-multistream` |
| Arch Linux·Arch Linux ARM | `sudo pacman -U ./obs-multistream-0.1.0-1-$(uname -m).pkg.tar.zst` | `sudo pacman -R obs-multistream` |

DEB는 `/usr/lib/<multiarch>/obs-modules/plugins/`, RPM은 `/usr/lib64/obs-modules/plugins/`, Arch는 `/usr/lib/obs-modules/plugins/`를 사용한다. 설정 앱은 모듈과 같은 디렉터리에 두고 리소스는 `/usr/share/obs/obs-modules/plugins/obs-multistream/`에 설치한다. ARM 패키지는 같은 아키텍처의 OBS 패키지가 필요하며 배포판에 따라 제공 여부가 다르다. 플러그인은 OBS와 운영체제가 제공하는 인코더를 사용한다. 송출 전에 원하는 인코더가 OBS에 있는지 확인한다.

사용자별로 처음 설치할 때는 [OBS 33 Linux 로더의 데이터 경로](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/plugin-manager/PluginModuleLoader_Linux.cpp#L126-L145)에 TAR.GZ 압축을 푼다.

```sh
plugins="${XDG_DATA_HOME:-$HOME/.local/share}/obs-studio/plugins"
mkdir -p "$plugins"
mkdir "$plugins/obs-multistream" &&
  tar -xzf "obs-multistream-0.1.0-linux-$(uname -m).tar.gz" -C "$plugins"
```

수동 설치본은 해당 플러그인 디렉터리를 삭제해 제거한다. Flatpak 등 샌드박스 환경은 플러그인 경로와 라이브러리 ABI가 다를 수 있다. 네이티브 패키지는 Flatpak 확장을 설치하지 않는다. 소프트웨어를 제거할 때 OBS 프로필과 키체인은 그대로 둔다. 저장한 인증 정보도 지우려면 플러그인을 제거하기 전에 **키 삭제**를 사용한다.

## 소스 빌드

Rust 1.100.1, CMake 3.28 이상, Python 3.12 이상, curl, C++20 컴파일러와 대상 OBS에 맞는 libobs·obs-frontend-api·Qt 6가 필요하다. [SDK 준비 도구](../../scripts/prepare_obs_sdk.py)는 [OBS 33.0.3 릴리스](https://github.com/obsproject/obs-studio/releases/tag/33.0.3)의 SHA-256을 고정값과 대조한다. Ubuntu x86_64에서는 SDK를 추출하고 Linux ARM64, Windows와 macOS에서는 소스로 두 라이브러리를 빌드한다. 시스템의 개발 파일이 OBS와 일치하면 SDK 준비는 생략할 수 있다.

- **Linux** — Ubuntu 컴파일러, Qt, X11, Wayland, Vulkan, FFmpeg 패키지 목록은 [네이티브 워크플로](../../.github/workflows/native.yml)를 참고한다. 전체 패키징에는 `dpkg-dev rpm rpm2cpio cpio makepkg pacman-package-manager fakeroot zstd libarchive-tools`도 필요하다. 일반 사용자로 실행한다. GPUI 실행에는 디스플레이와 그래픽 드라이버, 한글·일본어 표시에는 Noto Sans CJK, 키 저장에는 세션 D-Bus의 Secret Service 제공자가 필요하다.
- **Windows** — 네이티브 Visual Studio 2026 도구, Windows SDK와 Inno Setup 6.7.1을 사용한다. ARM64에서는 개발자 PowerShell에서 먼저 `$env:CMAKE_GENERATOR_PLATFORM = 'ARM64'`를 설정한다. 두 아키텍처 모두 `$env:CMAKE_PREFIX_PATH = python scripts/prepare_obs_sdk.py --output "$env:TEMP/obs-sdk"`를 실행한다. 아래 Python 명령은 `python`으로 시작한다.
- **macOS** — arm64 Xcode와 Metal 컴파일러를 사용한다. `xcrun -f metal`과 `xcrun -f metallib`로 확인하고 `export MACOSX_DEPLOYMENT_TARGET=13.0`을 실행한다.

저장소 루트에서 실행한다. Linux와 macOS의 SDK 준비 명령은 다음과 같다.

```sh
CMAKE_PREFIX_PATH="$(python3 scripts/prepare_obs_sdk.py --output target/obs-sdk)"
export CMAKE_PREFIX_PATH
```

개발 중에는 새 디렉터리에 파일을 배치해 확인한다. 포함된 소스 압축본에서도 실행할 수 있다. 시스템에 설치하거나 최종 macOS 서명 번들을 만들지는 않는다.

```sh
cargo native-release
python3 -m scripts.packaging.stage --output target/staged
```

전체 설치 패키지는 원하는 커밋을 체크아웃한 깨끗한 Git 작업 트리에서 만든다. 패키징 명령이 `cargo native-release`를 실행하고 Git 소스 압축본을 포함한다. 각 출력 경로는 새 디렉터리여야 한다.

```sh
cargo fetch --locked
python3 -m scripts.packaging --output target/packages/current
python3 tests/packaging/verify.py target/packages/current target/unpacked
```

[공통 명세](../../packaging/manifest.toml)에서 패키지 이름과 아키텍처별 설정을 읽는다. [debian](../../packaging/debian/), [rpm](../../packaging/rpm/), [arch](../../packaging/arch/), [windows](../../packaging/windows/), [macos](../../packaging/macos/) 아래에는 플랫폼별 템플릿을 둔다. [생성 스크립트](../../scripts/packaging/)는 임시 디렉터리에서만 명세를 생성한다. 치환할 수 없는 항목이 있으면 중단하며 원본 템플릿을 수정하지 않는다. [패키징 시험](../../tests/packaging/)과 [배포 고지](THIRD_PARTY.ko.md)도 참고한다.
