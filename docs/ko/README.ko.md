# OBS Multistream

[English](../../README.md) · 한국어

OBS Multistream은 OBS Studio에서 여러 RTMP·RTMPS·SRT 서버로 동시에 송출하는 Rust 플러그인이다. 한 도크에서 송출지별로 기본 방송을 따라가거나 독립적으로 송출하도록 설정한다. 같은 조건의 송출지는 H.264 하드웨어 인코더와 AAC 인코더를 공유한다.

**개발 버전 0.1.0** · OBS Studio 33.0.3 · Rust 1.100.1 · Apache-2.0

[Native builds](https://github.com/TomoriLab/obs-multistream/actions/workflows/native.yml)에서 Windows x64·ARM64, Linux x86_64·AArch64, macOS Apple Silicon에 맞는 아티팩트를 내려받는다. Windows 설치 프로그램, macOS PKG, DEB, RPM, Arch 패키지와 수동 설치용 압축본은 [설치 안내](build.ko.md)를 참고한다. 실제 송출 시험은 Linux에서 OBS와 NVIDIA NVENC를 사용해 로컬 수신기로 진행했다. 운영체제별 확인 범위와 장시간 시험 결과는 [검증 기록](verification.ko.md)을 참조한다.

## 사용하기

1. OBS의 **도크 → 다중 송출**에서 **상세 설정**을 연다. 도크가 숨겨져 있으면 **도구 → 다중 송출 설정**을 선택한다.
2. 송출지 이름과 서버 주소를 입력한다. RTMPS는 `rtmps://example.net/live`, SRT는 `srt://example.net:9000`처럼 주소만 넣는다. 키와 암호는 OBS의 별도 보안 입력 창에서 등록한다.
3. **기본 방송 연동**을 선택하면 기본 방송이 멈출 때 함께 정지한다. 함께 시작하려면 자동 시작도 켠다. **독립** 대상은 기본 방송이 꺼져 있어도 시작할 수 있다. 기본 방송 지연은 독립 송출에 적용되지 않는다.
4. 공통 프리셋이나 개별 해상도·비트레이트·트랙을 선택한다. [그래픽 장치](encoding.ko.md#그래픽-장치-선택)는 자동으로 두거나 목록에서 모델명으로 고른다. 치지직·씨미·Twitch·YouTube의 [플랫폼 추천값](platforms.ko.md)을 비교할 수 있다. 설정을 저장한 다음 시작할 대상을 확인한다.
5. 한 곳만 멈추려면 해당 행에서 정지한다. **플러그인 전체 정지**는 추가 송출과 재시도를 취소한다. OBS 기본 방송과 녹화는 유지한다.

OBS 도크는 Qt 위젯이다. 상세 설정은 별도 [GPUI](https://gpui.rs/) 프로세스로 열리며 창을 닫아도 송출은 유지된다. UI 언어는 OBS 설정을 따른다. 한국어·영어·일본어 원본은 [루트 PO 카탈로그](../../i18n/README.ko.md)에 있다.

![실제 GPUI 추천 화면에서 확인하는 YouTube와 치지직 설정](../screenshots/recommendations-dark-ko.png)

[첫 실행](../screenshots/first-run-ko.png) · [접속과 연동](../screenshots/connection-ko.png) · [씨미 4K](../screenshots/cime-4k-ko.png) · [Twitch](../screenshots/twitch-50-ko.png) · [화면 모드와 디자인 규칙](design.ko.md) · [플랫폼 명칭과 로고](design.ko.md#플랫폼-명칭과-로고)

## 빌드와 실행

Rustup, Python 3.12 이상, CMake 3.24 이상, C++20 컴파일러와 대상 OBS에 맞는 libobs·obs-frontend-api·Qt 6 개발 파일이 필요하다. OBS SDK를 소스로 빌드할 때는 CMake 3.28 이상을 사용한다. [플랫폼별 준비 절차](build.ko.md)에 GPUI 요구사항과 SDK 준비 방법이 있다.

```sh
cargo native-release
python3 -m scripts.packaging.stage --output target/staged
```

설치 패키지와 대응 소스를 만들려면 [필요한 도구](build.ko.md#소스-빌드)를 준비하고 깨끗한 Git 작업 트리에서 `python3 -m scripts.packaging --output target/packages/current`를 실행한다. `target/staged`는 새 경로여야 한다. Linux에서는 이 디렉터리 안의 `obs-multistream/` 전체를 OBS의 사용자 플러그인 폴더에 넣는다. 모듈과 설정 실행 파일을 같은 폴더에 둔다. 빌드와 패키징 명령은 기존 OBS 설치를 변경하지 않는다.

Linux에서 송출이나 인증 없이 화면만 확인하려면 다음 명령을 실행한다.

```sh
OBS_MULTISTREAM_LOCALE=ko target/release/obs-multistream-settings --demo
```

## 개발과 검증

```sh
cargo fmt-check
cargo lint
cargo test-all
cargo test-release
python3 tests/policy/workspace.py
python3 scripts/sync_i18n.py --check
```

[도메인 구조와 TDD](architecture.ko.md) · [Rust 1.100.1 사용 기준](rust.ko.md) · [개발 계획](PLAN.ko.md) · [화면과 조작](features.ko.md) · [송출 안정성](reliability.ko.md) · [키체인과 설정](settings.ko.md) · [보안 검토](security.ko.md)

프로젝트 자체 코드는 [Apache License 2.0](../../LICENSE)을 따른다. OBS에 연결한 바이너리를 배포하기 전 [외부 라이선스와 배포 조건](THIRD_PARTY.ko.md)을 확인한다.
