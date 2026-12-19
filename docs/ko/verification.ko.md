# OBS Multistream 0.1.0 검증 기록

[English](../en/verification.md) · 한국어

[재현 환경](build.ko.md) · [안정성 기준](reliability.ko.md) · [인코더 선택](encoding.ko.md) · [보안 검토](security.ko.md)

한국 시각으로 2026년 12월 18일부터 19일까지 시험했다. 네트워크 시험은 외부 IP 경로를 차단하고 임시 OBS 프로필, 테스트 전용 인증서와 가짜 키를 사용했다. 실제 플랫폼의 계정 승인, 시청 품질과 외부 회선 상태는 측정하지 않았다.

## 대상과 범위

| 대상 | 확인한 범위 | 남은 확인 |
| --- | --- | --- |
| Linux x86_64 | Ubuntu 26.04, OBS 33.0.3 SDK와 Qt 6.10.2로 릴리스 빌드. Debian forky/sid의 OBS 33.0.3, Qt 6.11.2와 FFmpeg 9.1로 로드·수신·디코딩 | 실서비스 계정, 실제 게임과 복합 장면, 장시간 외부 회선, 여러 GPU와 VAAPI 실기 |
| Linux AArch64 | GitHub 호스팅 러너에서 네이티브 [Rust 시험](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233644/job/155772700261)과 [패키징 시험 65개](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233615/job/155772700328) 통과. Ubuntu 26.04 ARM64 가상 머신에서 의존성 목록을 수정한 뒤 OBS SDK와 Qt 브리지 빌드 확인 | ARM 장비에서 OBS 실행, 패키지 관리자로 설치, 하드웨어 인코딩 |
| Windows x64·ARM64 MSVC | 두 아키텍처에서 네이티브 디버그·릴리스 빌드, GPUI 설정 시험, DLL 로드, OBS 33 ABI와 [설치 프로그램 검사](../../tests/packaging/windows.ps1) | 실제 OBS 실행, Credential Manager 접근, D3D11 렌더링, NVENC·QSV·AMF, Authenticode 서명 |
| macOS Apple Silicon | 네이티브 빌드, 설정 시험, arm64 Mach-O 번들과 설정 앱, Info.plist, 임시 서명, 사용자별 PKG 설치, 공식 OBS 33.0.3 프레임워크로 번들 로드 | 실제 OBS 실행, Keychain 접근, Metal 렌더링, VideoToolbox, Developer ID 서명과 공증 |

Linux 장비는 Core i9-14900K, 논리 CPU 32개, GeForce RTX 5080과 드라이버 620.85.02다. 가상 디스플레이에서 장면은 Mesa 소프트웨어 렌더러로 처리하고 H.264는 실제 NVENC로 인코딩했다. 데스크톱에서 GPU로 장면까지 합성할 때와 CPU 사용률이 달라질 수 있다.

| 장시간 시험에 사용한 Linux 파일 | SHA-256 |
| --- | --- |
| `obs-multistream.so` | `9d705b1d40169edd2694cc79a8d388d864136b5ded176f5b978856cd23b1a04b` |
| `obs-multistream-settings` | `7234cc77c7120588f6d630f8d0089529ae5e3fffbf81bbe83164b40e3cc7d9f6` |

### 오프라인 재빌드

Ubuntu 26.04에서 네트워크를 차단하고 [d220012 소스](https://github.com/TomoriLab/obs-multistream/tree/d22001206534c4e2e089f3188441abd75e691d8b)와 잠금 파일의 의존성으로 처음부터 빌드했다. Linux 모듈은 원본과 바이트 단위로 일치했다. GPUI 설정 앱은 ELF의 실행 코드 영역인 `.text`가 같았지만 파일 해시는 달랐다. 설정 앱이 `zed-xim`을 통해 사용하는 [aHash가 컴파일 중에 난수를 생성한다](https://github.com/tkaitchuck/aHash/blob/36f6c8a5ddea73ddbb1b9a5db770211c171b0739/src/random_state.rs#L86-L103).

별도 빌드 두 번에만 [`CONST_RANDOM_SEED`](https://github.com/tkaitchuck/constrandom/blob/b6876593f065c19478dd0a5da214c8d249b2755f/README.md#L19-L23)에 같은 임시 값을 넣었을 때 두 패키지가 일치했다. 프로젝트는 시드를 고정하지 않는다. 위 해시는 시험에 사용한 원본 파일의 값이다. 기본 설정으로 다시 빌드하면 설정 앱의 해시가 달라질 수 있다.

### GitHub Actions 네이티브 빌드

[네이티브 워크플로](../../.github/workflows/native.yml)는 GitHub 호스팅 러너 5종에서 실행한다. 디버그와 릴리스 빌드에 [ABI 시험](../../tests/obs/load.py)을 적용하고 업로드 전에 [패키지](../../tests/packaging/)를 검증한다. 설치할 커밋의 실행 결과를 확인한다. ABI 시험은 모듈을 열어 플러그인 이름과 API 버전을 읽고 필수 기호를 확인한다. Windows와 macOS에서는 `obs_module_load`를 호출하지 않는다.

[5ee1dcf](https://github.com/TomoriLab/obs-multistream/commit/5ee1dcfc082448a39b3ae67b3bc41131c5cd3e7e)에서 [Windows x64](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233615/job/155772700372)와 [Windows ARM64](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233615/job/155772700242)는 설치, 파일과 권한 검사, 재설치, 정션 거부, 제거와 기존 파일 보호 시험을 통과했다. [macOS 러너](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233615/job/155772700358)는 홈 디렉터리에 PKG를 설치하고 NSBundle로 설치된 번들을 열었다. [Linux x86_64 러너](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233615/job/155772700064)는 DEB·RPM·Arch 패키지의 파일을 수동 설치용 압축본과 대조했다.

Windows 플러그인이 OBS와 Qt의 DLL 6개에서 참조하는 기호는 아키텍처별로 669개였다. [공식 OBS 33.0.3 Windows ZIP](https://github.com/obsproject/obs-studio/releases/tag/33.0.3)의 x64·ARM64 DLL에 해당 기호가 모두 있었다. 설정 앱은 이 DLL들을 직접 참조하지 않았다. SDK 로드 시험과 별도로 바이너리를 정적 분석한 결과다.

### Linux 배포판별 설치 검사

- Linux ARM64 작업은 고정한 버전의 소스로 SDK를 빌드한다. 첫 [CMake 오류](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233615/job/155772700328)의 원인은 EGL 개발 파일 누락이었다. 수정한 목록으로 Ubuntu 26.04의 x86_64 환경과 ARM64 가상 머신에서 SDK를 소스부터 빌드했다. 두 환경 모두 브리지, 도크, 캡처, 종료와 장치 시험을 통과했다.
- `5ee1dcf`의 ARM64 패키지도 따로 확인했다. Rust 1.100.1로 정적 라이브러리와 GPUI 실행 파일을 교차 컴파일한 뒤 ARM64 가상 머신에서 네이티브 Qt 브리지와 OBS SDK를 링크했다. DEB·RPM·Arch 패키지와 TAR.GZ를 만들고 각 시스템 패키지에서 모듈을 불러왔다. [패키지 검증 도구](../../tests/packaging/verify.py)로 설치 파일과 소스를 대조했다. 이 로컬 시험은 GitHub 러너의 Cargo 빌드와 링크 절차가 다르다.
- ARM64 패키지 검사 중 RPM 6.0.1이 성공 코드를 반환하면서도 데이터베이스 오류를 표준 오류로 출력했다. [RPM 생성기](../../scripts/packaging/rpm.py)는 이제 임시 디렉터리에 `_dbpath`를 지정한다. 조회할 때도 별도 임시 데이터베이스를 사용한다. Ubuntu ARM64의 RPM 6.0.1과 Debian x86_64의 RPM 6.1.0에서 패키지, 모듈 로드와 데이터베이스 격리 시험이 통과했다.

아래 배포판별 시험은 x86_64에서 진행했다.

- Debian에서 APT 모의 설치로 의존성을 확인했다. 패키지 데이터베이스를 복사한 격리 환경에서 내려받은 DEB를 dpkg로 설치하고 재설치·검증·제거했다. 별도 마운트 네임스페이스의 시스템 경로에 DEB를 풀었을 때 OBS 33.0.3이 모듈을 찾아 도크를 초기화하고 정상 종료했다.
- 격리한 Ubuntu 26.04에서 `/usr/local`에 설치된 공식 OBS 33.0.3이 사용자 데이터 경로에 푼 TAR.GZ의 플러그인을 불러왔다. 도크를 초기화하고 정상 종료했다.
- 내려받은 Linux 수동 설치용 압축본으로 설정 앱을 따로 시험했다. 한국어·영어·일본어 모두 CUDA 장치 선택을 저장하고 설정 앱을 강제 종료한 뒤 다시 열었을 때 선택이 유지됐다. 매번 설정 앱과 OBS가 정상 종료했다.
- 격리한 Arch Linux와 OBS 33.0.3에서 pacman 설치, 파일 검사, 모듈 로드와 제거를 확인했다.
- 초기 RPM은 OBS 33.0.3을 요구했다. RPM의 최소 버전을 조정한 뒤 openSUSE Tumbleweed와 OBS 33.0.1에서 의존성 검사, 설치, `rpm -V`, 모듈 탐색, 도크 초기화, 정상 종료와 제거를 확인했다. 해당 배포판의 OBS가 시험용 프로필에 필요한 인코더를 찾지 못해 송출은 시험하지 않았다. Fedora 45에서 제공하는 OBS 32는 지원하는 ABI 범위를 벗어난다.

### Linux x86_64 패키지 송출 시험

[5ee1dcf 아티팩트](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233615/artifacts/17309220737)는 [로컬 송출 시험](../../tests/obs/loopback.py)의 `shared-all`, `shared-main`, `encrypted`, `bad-cert`, `cancel`, `platforms`를 통과했다. 패키지에 포함된 모듈의 SHA-256은 `d35e8e88244d6ef6b31a9185416f738c739766af8130710d8092830365282ece`다. 아래 장시간 시험에서는 보고서 첫머리에 기재한 이전 빌드를 사용했다.

[장애 격리 시험](../../tests/obs/isolation.py)에서는 한 번에 한 송출지씩 60초간 대역폭을 제한한 뒤 20초간 통신을 차단했다. 해당 송출지만 독립적으로 멈췄고 다시 시작할 수 있었다. 수신한 영상 20개가 모두 디코딩됐다. 정상 송출지와 기본 방송을 짝지어 비교한 7개 구간에서 정상 송출지에만 빠지거나 중복된 영상 표식은 없었다. 이 패키지 시험을 재현하려면 아래 격리 시험의 옵션을 `--seconds 60 --blackout 20 --markers`로 바꾼다.

## 자동화 시험

- Rust 1.100.1에서 `cargo fmt-check`, `cargo lint`와 네이티브 전체 대상 Clippy가 통과했다. `cargo test-all`과 `cargo test-release`는 각각 272개, 네이티브 디버그와 릴리스는 각각 308개를 통과했다. 같은 시험을 빌드별로 반복한 수치다.
- 환경 의존 시험은 기본 3개와 네이티브 추가 2개로 나눴다. [RTMP·TLS](../../tests/rtmp/loopback.py), [SRT](../../tests/srt/loopback.py), [Secret Service](../../tests/credentials/linux-secret-service.sh), [설정 창과 부모 프로세스](../../tests/settings/launch.rs), [GPUI 입력과 저장](../../tests/settings/native_ipc.rs)을 각각 격리해서 실행했다.
- Qt 도크, 이름 조회, CUDA와 VAAPI 장치 열거, [인코딩 콜백 수명](../../tests/obs/test-capture.sh)을 확인했다. 콜백은 AddressSanitizer와 UndefinedBehaviorSanitizer를 켜고 실행했다. Linux 자격 증명 시험은 임시 D-Bus와 GNOME Keyring을 사용한다.
- `python3 -B -m unittest discover`로 [패키징 시험](../../tests/packaging/) 66개, SDK·Git 제외 규칙·워크플로·문서 시험 27개, OBS 측정 도구 시험 122개와 [파일 대화상자와 IPC 시험](../../tests/settings/test_native_transfer.py) 6개를 통과했다. [플랫폼별 인코더 추적](../../tests/obs/test_platform_media.py)은 서로 다른 송출지의 설정이 로그 순서 때문에 뒤바뀌지 않는지도 확인한다.
- 번역은 언어당 478개 문구와 총 72개 PO 파일을 확인했다. 실제 OBS에서 한국어·영어·일본어로 GPU 선택과 저장, 설정 창 강제 종료와 재실행, 선택 복원과 정상 종료를 확인했다.
- [Rust 도메인 시험](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233644)은 다섯 대상 모두에서 통과했다. [CodeQL](https://github.com/TomoriLab/obs-multistream/actions/runs/50484233660)의 네 분석 항목 모두 경고가 0건이었다. 로컬 `actionlint` 1.7.12에서는 [GitHub의 Ubuntu 26.04 ARM64 러너](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)를 알 수 없는 레이블로 판단한 경고 한 종류만 제외했다. [Dependency Review](security.ko.md#dependency-review)는 풀 리퀘스트에서만 실행되므로 이번 푸시에서는 실행되지 않았다.

[FLV 시계](../../tests/encoding/flv.rs)와 [RTMP 수신기](../../tests/rtmp/protocol.rs) 시험에는 24비트 확장 시각 필드가 필요한 지점, 8시간 지점과 32비트 값이 순환하는 지점의 시각을 넣었다. 수신기가 여러 조각으로 나뉜 영상 메시지를 재조립한 뒤 FLV 태그의 시각을 확인했다. 실제 경과 시간은 장시간 시험에서 따로 측정한다.

### 네이티브 파일 대화상자

시험용 GPUI 창의 이벤트 처리를 1.8초 늦추자 [Linux 작업](https://github.com/TomoriLab/obs-multistream/actions/runs/50395616176/job/155484704104)에서 나타난 저장 대화상자 누락이 재현됐다. [시험 도구](../../tests/settings/native_transfer.py)는 검토 화면과 포털 요청 한 건을 확인한 뒤 프로필을 전환한다. 이전 요청에는 별도 저장 경로로 응답하고 앱이 종료된 뒤에도 해당 파일이 생기지 않았는지 검사한다. Ubuntu 26.04에서 일반 실행 5회, 지연 실행 3회와 릴리스 빌드 실행 1회가 모두 통과했다. 매번 Xvfb 화면과 D-Bus 세션을 격리했다.

## 플랫폼별 수신

[플랫폼별 합성 입력](../../tests/obs/platform_media.py)을 OBS에 적용해 임시 RTMPS 서버가 받은 H.264 High와 AAC-LC를 FFmpeg로 디코딩했다. 아래는 목표 영상 비트레이트와 실제 수신 패킷의 음성 비트레이트다. 각 후보는 6초 이상 관측했다. OBS에서 적용한 CBR·프리셋·B 프레임·Look-ahead와 실제 키프레임 시각을 대조했다. 4K 시험은 합성 소스를 사용하는 4K 출력 경로 검증이다.

| 후보 | 수신 영상 | 영상 kbps | AAC kbps | 키프레임 간격 | NVENC |
| --- | --- | ---: | ---: | --- | --- |
| 치지직 | 1080p60 | 8,000 | 192 | 1초 | P4, 초저지연, B0 |
| YouTube | 1080p60 | 17,000 | 128 | 2초 | P4, B2 |
| 씨미 Premium | 1080p60 | 8,500 | 320 | 1초 | P4, B2 |
| 씨미 4K 안정성 우선 | 2160p60 | 25,000 | 320 | 1초 | P5, 단일 패스, B0 |
| 씨미 4K 균형·화질 우선·최대 | 2160p60 | 28,000 · 32,000 · 35,000 | 320 | 1초 | P6, 1/4 해상도 2패스, B2 |
| Twitch | 1080p60 · 720p50 · 720p25 | 6,000 · 4,500 · 3,000 | 96 | 2초 | P5, B2 |

모든 수신 시험에서 오디오는 OBS의 48 kHz 스테레오를 유지했다. YouTube의 44.1 kHz 권장값과 차이가 있다. 씨미 기본 방송의 Amazon IVS 멀티트랙 비디오와 Twitch Enhanced Broadcasting은 OBS 기본 방송에서 설정해야 한다. [플랫폼별 사용 조건](platforms.ko.md)을 함께 확인한다.

Twitch와 YouTube의 1080p60을 차례로 시작한 시험에서는 두 RTMPS 수신기가 각각 다른 영상과 음성 설정을 유지했다. 한 곳을 먼저 시작한 뒤 두 번째 대상이 접속해도 첫 수신기의 게시 횟수는 1회였다.

`platforms` 시험에서는 1080p60 네 곳을 동시에 송출했다. 치지직을 먼저 시작하고 YouTube·Twitch·씨미 Premium을 추가했다. 로컬 TLS 수신기 네 곳이 각각 한 번만 연결해 개별 스트림을 디코딩했다. 영상과 음성을 합친 목표 전송량은 전송 오버헤드를 빼고 40,236 kbps였다. 인코딩 설정이 모두 달라 NVENC와 AAC 인코더를 각각 4개 사용했다. 실제 계정의 동시 송출 권한은 플랫폼에서 확인해야 한다.

씨미 4K 균형 설정 시험 중 한 번은 전체 정지 후 TLS 시험 중계기가 소켓을 읽다가 `BrokenPipeError`를 반환했다. [시험 중계기](../../tests/obs/rtmps.py)에서 게시가 확인된 뒤 사용자가 명시적으로 정지한 경우에만 송신 소켓의 해당 종료 신호를 허용했다. 정지 전 단절, 수신기 오류와 디코딩 실패는 계속 실패로 판정한다. 같은 모듈로 28,000 kbps 시험을 세 차례 다시 통과했다.

## 공유와 장애 격리

- 설정 한도인 RTMPS 32곳에 같은 720p30 설정을 적용했다. 수신기 32곳 모두 한 번씩 연결했고 H.264와 AAC를 디코딩했다. NVENC와 AAC 인코더는 1개씩만 열렸고 모든 행의 드롭 수는 0이었다. 표본 시점의 OBS 전체 RSS는 763,768 KiB였다. 로컬 환경에서 단시간 확인한 최대 연결 수다.
- RTMP·RTMPS·SRT 세 수신기가 같은 설정이면 추가 영상 인코더 1개와 AAC 1개를 사용했다. 믹서 트랙만 분리하면 AAC가 2개로 늘고 영상은 1개였다. 수신한 440 Hz와 880 Hz 시험음으로 각 트랙을 확인했다.
- 추가 영상 세션 1개, 합계 9,384 kbps에서 다른 영상 설정은 보류했다. 같은 설정으로 바꿔도 9,383 kbps 예산에서는 세 번째 연결을 막고 9,384 kbps에서 허용했다. 기본 방송 인코더와 추가 인코더는 별도로 계산한다.
- [세 수신기 장애 시험](../../tests/obs/pressure.py)에서 한 곳은 연결을 끊고 다른 한 곳은 읽기를 멈췄다. 정상 수신기는 한 번만 연결했고 632개 영상 패킷의 최대 DTS 간격은 34 ms였다. 끊긴 대상은 2.10초 뒤 다시 게시했고 느린 대상은 단독으로 정지했다.
- TLS 응답을 지연한 상태에서 전체 정지를 누른 뒤 응답을 풀어도 게시 요청과 미디어가 없었다. 서버 인증서의 호스트명이 달라도 평문으로 전환하지 않았다. 공유 중인 첫 대상이 종료되고 두 번째 TLS 연결이 늦게 성립하는 경우에도 두 번째 영상과 음성을 디코딩했다.
- OBS 기본 방송의 H.264와 AAC를 연동 대상 2곳에서 재사용하고 SRT용 추가 영상 인코더 1개를 열었다. 기본 방송이 끝나면 연동 대상은 멈추고 독립 SRT는 유지됐다. 기본 방송 지연을 켜면 연동 대상의 접속 시도가 없었다.
- [SRT 정지 시험](../../tests/obs/srt-stop.py)은 일반 연결, 암호화, 손실, 잘못된 암호, 무응답, 종료, 취소와 지연 응답 등 9개 시나리오를 통과했다. [RTMPS와 SRT 취소 반복](../../tests/obs/cancel-cycles.py)은 100회, 연결 200건에서 취소 뒤 게시 0건이었다. OBS 도구 메뉴에서 정지를 실행한 뒤 확인 응답은 p95 15.3 ms, 대기 복귀는 p95 164.1 ms, 최장 175.3 ms였다. 4회차 대비 파일 디스크립터 증가는 없었다.
- [시작·정지 반복 시험](../../tests/obs/cycles.py)은 RTMP와 SRT를 100회 시작하고 정지했다. 가장 긴 정리 시간은 0.417초였다. 키 삭제 창에서 기본으로 선택된 취소 버튼을 누르면 키가 유지되고 삭제를 선택해야 지워졌다. 출력과 인코더의 생성·해제 횟수가 일치했고 파일 디스크립터는 63개를 유지했다. 10회차부터 100회차까지 OBS RSS는 13.1 MiB 늘었다. RSS에는 호스트와 드라이버, 메모리 할당기도 포함되므로 핸들 수만으로 메모리 증가 원인을 판단할 수 없다.
- [중간 합류 시험](../../tests/obs/joins.py)은 방송 중 RTMP 한 곳을 추가하고 연결을 끊은 뒤 다시 수신되면 OBS 도크에서 해당 행만 정지한다. 기본 인코더 재사용, 암호화 SRT와 녹화를 켠 205초 시험에서 네 차례 반복해 8번 게시했다. 도크에서 정지를 누른 뒤 대기로 돌아오기까지 최대 0.391초 걸렸다. 보호 대상 세 곳은 계속 송출됐고 추가 영상 인코더 1개는 종료 때 해제됐다.

### 하드웨어 인코더 초기화 거부

[NVENC 거부 시험](../../tests/obs/hardware.py)에서는 OBS 기본 방송과 독립 송출 한 곳을 720p30으로 시작했다. 새 송출지에는 시험 장비인 RTX 5080에서 지원하는 최소 크기보다 작은 128×72 H.264 영상을 요청했다. 드라이버가 인코더 초기화 단계에서 `NV_ENC_ERR_INVALID_PARAM`을 반환했다. 프로필에 설정한 세션 수와 대역폭 한도 검사는 별도로 진행했다.

세 차례 모두 새 송출지는 TCP 연결을 열지 않았고 재시도나 소프트웨어 인코더 전환도 없었다. 기존 NVENC 세션 ID 두 개는 유지됐다. 독립 송출 수신기의 최대 영상 DTS 간격은 세 번 모두 34 ms였다. 새 송출지의 해상도를 1280×720으로 고친 뒤 직접 시작하자 기존 플러그인 인코더를 공유했다. 세 수신기는 각각 한 번만 연결됐다. 추가 시험에서는 해상도 변경을 저장한 뒤 2.5초간 기다렸다. 직접 시작하기 전까지 TCP 연결과 송출 시도는 없었다. GPU에서 허용하는 세션을 모두 소진하는 상황은 이 시험에 포함하지 않았다.

### 재접속 중 자격 증명 검사

[재접속 시험](../../tests/obs/keychain.py)에서는 두 RTMP 송출지가 영상 인코더 하나를 공유했다. 첫 번째 송출지의 키는 임시 GNOME Keyring에 저장하고 두 번째 키는 현재 세션에서만 사용했다. 첫 번째 연결을 끊고 플러그인이 재시도를 기다리는 동안 다음 조건을 각각 시험했다.

- **키링 잠금** — 첫 번째 송출지는 현재 방송에 승인된 키로 한 번 재접속했다. 두 번째 송출지는 계속 데이터를 받았다. 전체 정지 후 첫 번째 송출지를 수동으로 시작하자 잠긴 키링에서 키를 읽지 못해 새 연결을 열지 않았다.
- **OBS 프로필 전환** — 다른 시험용 프로필로 바꾸자 기존 출력과 NVENC 세션이 종료됐다. 새 설정 프로세스에서 프로필 세대 번호가 바뀌었고 이전 송출지가 남지 않았음을 확인했다. 두 수신기 모두 재송출은 없었다.
- **OBS 종료** — 재시도 대기 중에 OBS를 종료하자 추가 연결 없이 두 출력이 종료됐다. 세 시험에서 받은 영상 7개를 모두 디코딩했다. 검사한 OBS 로그, IPC 보고 내용, JSON·INI 설정 파일에서 시험용 키가 발견되지 않았다.

격리된 Linux D-Bus 세션에서 확인한 결과다. 데스크톱 사용자 계정 전환과 Windows·macOS 자격 증명 저장소는 이 시험에 포함하지 않았다.

### 수신 장애 격리

[장애 시험](../../tests/obs/isolation.py)은 한 번에 한 곳씩 300초간 목표 전송량의 10%만 허용한 뒤 60초간 수신을 차단했다. 장애 대상만 정지하기까지 RTMP 10.320초, RTMPS 10.722초, SRT 2.105초가 걸렸다. 모두 수동 시작으로 복구했다. 기본 방송과 정상 송출지는 한 번도 재접속하지 않았고 각각 33,666프레임을 수신했다. 보존한 영상 조각 20개를 모두 디코딩했다.

SRT의 ACK·NAK 224개를 차단한 구간에서 헤더와 재전송을 포함한 송신량은 목표 전송량의 1.215배였고 원본 페이로드는 0.975배였다. 시작 시점과 각 프로토콜의 속도 제한·수신 차단 중에 영상 표본 7쌍을 수집했다. 비교한 1,589프레임에서 정상 송출지의 추가 누락과 중복은 없었다. 표본별 영상·음성 절대 시차 p95 중 가장 큰 값은 기본 방송 14 ms, 정상 송출지 9 ms였다. 공통 구간의 최대 프레임 간격은 34 ms였다.

### 영상과 음성 동기

[프레임 번호와 오디오 표식](../../tests/obs/markers.py)을 담은 합성 영상을 송출했다. 네 수신기에서 같은 구간의 1,024프레임을 비교한 결과 기본 방송 대비 추가 누락과 중복은 없었다. 영상 표식과 시험음 사이의 절대 시차 p95는 기본 방송 4 ms, RTMP 9 ms, RTMPS 9 ms, 암호화 SRT 4 ms였다. 이 수치는 수신 영상 안의 동기 오차다. 시청자까지의 전송 지연은 따로 측정해야 한다.

이전 빌드는 FLV의 표시 시각 차이와 디코딩 시각을 서로 다른 기준점에서 밀리초로 바꿨다. 30 fps 영상의 RTMP·RTMPS 수신기에서 32 ms와 35 ms 간격이 각각 341번 나타났다. 별도 시험에서는 최대 간격이 101 ms였다. [수정한 시각 계산](../../crates/obs-multistream-encoding/src/domain/flv.rs)은 두 시각 모두 첫 패킷 기준으로 밀리초로 변환한다. 두 값의 차를 구한 뒤에 전송 시각만 32비트로 변환한다. 재시험에서 두 수신기 모두 33 ms가 721번, 34 ms가 360번, 종료 시 67 ms가 한 번이었다. 공통 비교 구간에서 네 출력의 최대 간격은 34 ms였다. 전체 구간 기준인 100 ms는 그대로 유지했다.

시각 계산을 고치기 전 두 차례 시험에서는 영상·음성 시차가 50 ms 기준을 넘겼다. 기본 방송과 SRT의 p95가 한 번은 모두 54 ms, 다른 한 번은 모두 56 ms였다. FLV 수정은 RTMP·RTMPS에만 적용되므로 이 두 결과의 원인은 확인되지 않았다. 이후 다른 OBS 인스턴스에서 송출·정지를 반복하는 동안 세 차례 더 시험했다. 매번 공통 구간의 1,024프레임에서 추가 누락과 중복은 없었다. 표는 영상·음성 절대 시차 p95를 ms 단위로 나타낸다.

| 회차 | OBS 기본 | RTMP | RTMPS | 암호화 SRT |
| --- | ---: | ---: | ---: | ---: |
| 1 | 8 | 13 | 13 | 7 |
| 2 | 9 | 4 | 4 | 9 |
| 3 | 13 | 18 | 18 | 13 |

## 8시간 연속 송출과 녹화

현재 시험 도구는 `nvidia-smi encodersessions` 보고서 한 건을 GPU별로 따로 조회한 세션 수와 비교한다. 두 조회 사이에 다른 프로세스가 인코더를 시작하거나 정지하면 수치가 다를 수 있다. 이 경우 인코더 해제 여부를 판단할 수 없으므로 다른 GPU 세션 수가 바뀌지 않는 상태에서 다시 시험한다.

같은 Linux 릴리스 모듈과 물리 GPU로 [장시간 시험](../../tests/obs/endurance.py)을 두 차례 진행했다. 일부 시간대에 두 시험이 겹쳤지만 OBS 프로세스와 루프백 네트워크는 각각 격리했다. 첫 번째 시험에서는 OBS 기본 인코더를 재사용했다. 두 번째 시험에서는 연동된 두 송출지가 플러그인 전용 인코더를 공유했고 녹화와 객체 해제 검사를 강화했다. 두 시험 모두 720p30 기본 방송, 기본 방송에 연동한 RTMP·RTMPS, 독립적으로 송출한 360p30 암호화 SRT와 MKV 분할 녹화를 각각 8시간 유지했다.

15분마다 네 번째 송출지를 추가했다. 시험용 중계기가 이 송출지의 TCP 연결을 끊었다. 자동 재접속 후 새 연결에서 프로토콜 헤더 등을 포함해 1,600,000바이트 이상을 받으면 도크에서 해당 행의 정지 버튼을 눌렀다. 두 시험 모두 이 과정을 32회 반복해 최초 연결과 재접속을 합쳐 64회 송출했다. 나머지 수신기는 계속 데이터를 받았다. 기본 방송을 정지하자 연동된 두 송출지는 종료됐고 독립 SRT는 전체 정지를 누를 때까지 유지됐다. OBS와 모든 수신기는 정상 종료됐다.

| 측정 항목 | OBS 기본 인코더 재사용 | 플러그인 전용 인코더 공유 |
| --- | ---: | ---: |
| 시작·종료 시 OBS 프로세스별 NVENC 세션 수(기본 방송 포함) | 2 | 3 |
| 연결 초기화 요청부터 재접속 후 1.6 MB 수신까지 걸린 최장 시간 | 7.014초 | 7.260초 |
| 도크에서 개별 정지 후 대기 상태로 돌아오기까지 걸린 최장 시간 | 359 ms | 359 ms |
| 예열 후 OBS RSS 중앙값 변화 | +2.27 MiB | +3.54 MiB |
| 파일 디스크립터 수와 스레드 수의 중앙값 변화 | 0 / 0 | 0 / 0 |
| MKV 녹화 파일 전환 횟수 | 2,618 | 2,618 |
| 수신기의 미디어 시각이 경과 시간보다 뒤처진 최대치 | 327 ms | 203 ms |

10분간 예열한 뒤 첫 30분과 마지막 30분을 비교했다. 두 시험 모두 RSS 증가량이 [허용 기준인 32 MiB](reliability.ko.md#출시-시험) 이내였다. 미디어 시각은 각 수신기의 첫 보고를 기준으로 실제 경과 시간과 비교했다. 시청자에게 도달하기까지의 지연은 따로 측정해야 한다. RTMP와 RTMPS의 드롭 수는 0이었다. SRT에서는 드롭 수를 제공하지 않았다. 각 시험에서 수집한 표본 481개를 순서대로 비교했을 때 수신기 네 곳 모두 매번 프레임 수가 늘고 미디어 시각이 진행됐다.

두 시험 모두 수신기에서는 연속 송출의 시작과 끝 구간, 첫 번째와 마지막 중간 합류 구간을 표본으로 보관했다. 첫 시험에서는 녹화 표본을 포함해 파일마다 최대 3초를 디코딩하고 플러그인이 생성한 영상 인코더 1개의 해제를 확인했다. 두 번째 시험에서는 수신 표본과 [로컬 녹화 파일 2,619개](../../tests/obs/test_recordings.py)를 모두 끝까지 디코딩했다. 이때 플러그인이 생성한 출력 객체 67개, 영상 인코더 2개와 음성 인코더 2개가 모두 해제됐다. 두 시험 모두 8시간 분량의 수신 데이터 전체를 저장하지는 않았다.

## 인코더 공유에 따른 자원 사용량

RTMP 송출지 하나를 추가한 상태에서 같은 설정으로 한 곳을 더 연결하자 OBS RSS 중앙값은 **0.78 MiB** 늘었고 **NVENC 세션 수는 그대로였다**. 두 번째 송출지의 키프레임 간격만 1초에서 2초로 바꾸면 별도 인코더가 필요했다. 인코더를 공유할 때는 분리할 때보다 NVENC 세션 1개, OBS RSS 161.55 MiB, GPU 프레임 버퍼 메모리 290 MB를 적게 사용했다.

두 장시간 시험이 모두 끝난 뒤 [벤치마크](../../tests/obs/benchmark.py)를 진행했다. 매번 새 OBS 프로세스에서 합성 720p30 영상과 H.264 3,000 kbps, AAC 128 kbps 설정으로 로컬 RTMP 수신기에 송출했다. 녹화는 끄고 설정 창은 닫았다. 다섯 가지 구성을 세 차례씩 총 15회 시험했다. 매회 10분간 예열한 뒤 15분간 측정했고 두 번째 회차에는 구성 순서를 뒤집었다.

| 기본 방송을 포함한 구성 | CPU 중앙값 | CPU 평균 | CPU p95 | RSS (MiB) | NVENC 세션 | GPU 프레임 버퍼 (MB) | 인코더 사용률 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 플러그인 없이 기본 방송만 송출 | 148.885% | 148.657% | 150.904% | 752.83 | 1 | 320 | 2% |
| 플러그인 로드 후 유휴 상태 | 147.914% | 148.446% | 150.903% | 755.31 | 1 | 320 | 1% |
| 추가 송출 1곳 | 150.890% | 150.667% | 152.896% | 919.03 | 2 | 609 | 2% |
| 추가 송출 2곳, 인코더 공유 | 150.899% | 151.190% | 153.865% | 919.81 | 2 | 609 | 3% |
| 추가 송출 2곳, 인코더 분리 | 151.899% | 152.362% | 154.882% | 1,081.36 | 3 | 899 | 3% |

각 칸은 세 차례의 측정 결과에서 해당 지표의 중앙값을 구한 값이다. CPU 사용률은 논리 CPU 한 개를 100%로 두고 소프트웨어 장면 합성을 포함한 OBS 프로세스 전체에서 측정했다. 평균은 전체 측정 시간 동안 사용한 CPU 시간으로 계산했다. CPU 측정 구간은 13,485개, 해당 프로세스의 GPU 표본은 465개였다. 프레임 버퍼는 드라이버가 표시한 MB 단위를 그대로 사용했다.

[CPU와 RSS 목표](reliability.ko.md#자원-절감-판정)를 충족했다. 유휴 상태의 RSS는 2.48 MiB 늘었다. CPU 중앙값은 유휴 상태에서 0.971%p 낮아졌고 같은 설정으로 두 번째 송출지를 추가했을 때 0.009%p 높아졌다. 두 차이 모두 회차별 변동에 비해 작아 유휴 상태에서 CPU 사용량이 줄었다고 단정하기 어렵다. 수신 표본 30개는 모두 디코딩했다. 이 벤치마크에서는 원본 프레임 복사 횟수와 전체 프레임 손실률을 직접 측정하지 않았다.

## 재현 명령

[빌드 방법](build.ko.md)에 따라 릴리스 모듈을 준비한다. Linux 통합 시험에는 OBS, NVIDIA 드라이버, FFmpeg, OpenSSL, Bubblewrap, Xvfb, xauth, xdotool, D-Bus, Python과 사용자 네임스페이스가 필요하다. 실제 방송 프로필에서 실행하지 않는다. 파일 대화상자 검사에는 ImageMagick, Pillow, Python D-Bus 바인딩과 PyGObject도 필요하다.

```sh
cargo fmt-check
cargo lint
cargo test-all
cargo test-release
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --locked --features native --no-deps
cargo clippy --workspace --all-targets --locked --features native -- -D warnings
cargo test --workspace --locked --features native
cargo test --workspace --locked --release --features native
python3 tests/policy/workspace.py
python3 scripts/sync_i18n.py --check
python3 -B -m unittest discover -s tests -p 'test_*.py'
python3 -B -m unittest discover -s tests/packaging -p 'test_*.py'
python3 -B -m unittest discover -s tests/obs -p 'test_*.py'
/usr/bin/python3 -B -m unittest discover -s tests/settings -p 'test_*.py'
```

```sh
plugin=target/staged/obs-multistream/obs-multistream.so
settings=target/staged/obs-multistream/obs-multistream-settings
python3 tests/obs/load.py --check-abi "$plugin"
tests/obs/run.sh load "$plugin"
/usr/bin/python3 tests/settings/native_transfer.py "$settings"
tests/obs/run.sh native-settings "$plugin" "$settings" --check-gpu --locale ko-KR en-US ja-JP
for scenario in gpu limits audio encrypted cancel bad-cert handoff shared-all shared-main delay markers twitch-youtube platforms fanout \
    twitch twitch-50 twitch-25 chzzk youtube cime-premium cime-uhd-stable \
    cime-uhd-balanced cime-uhd cime-uhd-max; do
    tests/obs/run.sh loopback "$plugin" --scenario "$scenario" || exit 1
done
tests/obs/run.sh pressure "$plugin"
tests/obs/run.sh hardware "$plugin"
tests/obs/run.sh srt-stop "$plugin"
tests/obs/run.sh cancel-cycles "$plugin" --count 100
tests/obs/run.sh cycles "$plugin" --count 100
for scenario in lock profile exit; do
    tests/obs/run.sh keychain "$plugin" --scenario "$scenario" || exit 1
done
tests/obs/run.sh isolation "$plugin" --seconds 300 --blackout 60 --markers
tests/obs/run.sh endurance "$plugin" --seconds 28800 --record --srt-encrypted --reuse-main --join-interval 900
tests/obs/run.sh endurance "$plugin" --seconds 28800 --record --srt-encrypted --join-interval 900
tests/obs/run.sh benchmark "$plugin" --warmup 600 --seconds 900 --rounds 3
```
