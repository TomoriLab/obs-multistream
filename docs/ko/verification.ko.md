# OBS Multistream 0.1.0 검증 기록

[English](../en/verification.md) · 한국어

[재현 환경](build.ko.md) · [안정성 기준](reliability.ko.md) · [인코더 선택](encoding.ko.md) · [보안 검토](security.ko.md)

검증일은 2026년 12월 18일 한국 시각이다. 네트워크 시험은 외부 IP 경로를 차단하고 임시 OBS 프로필, 테스트 전용 인증서와 가짜 키를 사용했다. 실제 플랫폼의 계정 승인, 시청 품질과 외부 회선 상태는 측정하지 않았다.

## 대상과 범위

| 대상 | 확인한 범위 | 남은 확인 |
| --- | --- | --- |
| Linux x86_64 | Ubuntu 26.04, OBS 33.0.3 SDK와 Qt 6.10.2로 릴리스 빌드. Debian forky/sid의 OBS 33.0.3, Qt 6.11.2와 FFmpeg 9.1로 로드·수신·디코딩 | 실서비스 계정, 실제 게임과 복합 장면, 장시간 외부 회선, 여러 GPU와 VAAPI 실기 |
| Windows x64 MSVC | 네이티브 디버그 빌드, GPUI 설정 시험, 패키지의 DLL 로드와 내보낸 기호, OBS 33 ABI 확인 | 실제 OBS 실행, Credential Manager 접근, D3D11 렌더링, NVENC·QSV·AMF, 서명 |
| macOS Apple Silicon | Metal 도구로 네이티브 디버그 빌드, 설정 시험, 실행 파일 두 개의 arm64 아키텍처와 Info.plist 확인, 모듈 로드와 OBS 33 ABI 검사 | 실제 OBS 실행, Keychain 접근, Metal 렌더링, VideoToolbox, 서명과 공증 |

Linux 장비는 Core i9-14900K, 논리 CPU 32개, GeForce RTX 5080과 드라이버 620.85.02다. 가상 디스플레이에서 장면은 Mesa 소프트웨어 렌더러로 처리하고 H.264는 실제 NVENC로 인코딩했다. 데스크톱에서 GPU로 장면까지 합성할 때와 CPU 사용률이 달라질 수 있다.

| 검증한 Linux 릴리스 파일 | SHA-256 |
| --- | --- |
| `obs-multistream.so` | `9d705b1d40169edd2694cc79a8d388d864136b5ded176f5b978856cd23b1a04b` |
| `obs-multistream-settings` | `7234cc77c7120588f6d630f8d0089529ae5e3fffbf81bbe83164b40e3cc7d9f6` |

### GitHub Actions 네이티브 빌드

[네이티브 빌드](https://github.com/TomoriLab/obs-multistream/actions/runs/50191023443)에서 [d220012](https://github.com/TomoriLab/obs-multistream/commit/d22001206534c4e2e089f3188441abd75e691d8b)의 OBS 플러그인과 GPUI 설정 앱을 세 운영체제에서 각각 컴파일했다. 각 러너에서 디버그 패키지를 구성한 뒤 [ABI 검사](../../tests/obs/load.py)로 모듈을 열어 플러그인 이름과 API 버전을 읽고 필수 기호를 확인했다. OBS를 직접 실행한 통합 시험은 Linux에서 진행했다. Windows와 macOS 러너에서는 `obs_module_load`를 호출하지 않았다.

## 자동화 시험

- Rust 1.100.1에서 `cargo fmt-check`, `cargo lint`와 네이티브 전체 대상 Clippy가 통과했다. `cargo test-all`과 `cargo test-release`는 각각 272개, 네이티브 디버그와 릴리스는 각각 308개를 통과했다. 같은 시험을 빌드별로 반복한 수치다.
- 환경 의존 시험은 기본 3개와 네이티브 추가 2개로 나눴다. [RTMP·TLS](../../tests/rtmp/loopback.py), [SRT](../../tests/srt/loopback.py), [Secret Service](../../tests/credentials/linux-secret-service.sh), [설정 창과 부모 프로세스](../../tests/settings/launch.rs), [GPUI 입력과 저장](../../tests/settings/native_ipc.rs)을 각각 격리해서 실행했다.
- Qt 도크, 이름 조회, CUDA와 VAAPI 장치 열거, [인코딩 콜백 수명](../../tests/obs/test-capture.sh)을 확인했다. 콜백은 AddressSanitizer와 UndefinedBehaviorSanitizer를 켜고 실행했다. Linux 자격 증명 시험은 임시 D-Bus와 GNOME Keyring을 사용한다.
- `python3 -B -m unittest discover`로 패키징·SDK·Git 제외 규칙·워크플로·문서 23개와 OBS 측정 도구 109개를 통과했다. [플랫폼별 인코더 추적](../../tests/obs/test_platform_media.py)은 서로 다른 송출지의 설정이 로그 순서 때문에 뒤바뀌지 않는지도 확인한다.
- 번역은 언어당 478개 문구와 총 72개 PO 파일을 확인했다. 실제 OBS에서 한국어·영어·일본어로 GPU 선택과 저장, 설정 창 강제 종료와 재실행, 선택 복원과 정상 종료를 확인했다.
- [Rust 도메인 시험](https://github.com/TomoriLab/obs-multistream/actions/runs/50191023319)은 Linux, Windows와 Apple Silicon에서 통과했다. macOS는 첫 시도에 러너를 배정받지 못해 해당 작업만 다시 실행했다. [CodeQL](https://github.com/TomoriLab/obs-multistream/actions/runs/50191023395)의 네 분석 항목 모두 경고가 0건이었다. 네 워크플로는 `actionlint`로 검사했다. [Dependency Review](security.ko.md#dependency-review)는 풀 리퀘스트에서만 실행되므로 이번 푸시에서는 실행되지 않았다.

[FLV 시계](../../tests/encoding/flv.rs)와 [RTMP 수신기](../../tests/rtmp/protocol.rs) 시험에는 24비트 확장 시각 필드가 필요한 지점, 8시간 지점과 32비트 값이 순환하는 지점의 시각을 넣었다. 수신기가 여러 조각으로 나뉜 영상 메시지를 재조립한 뒤 FLV 태그의 시각을 확인했다. 실제 경과 시간은 장시간 시험에서 따로 측정한다.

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

## 재현 명령

[빌드 방법](build.ko.md)에 따라 릴리스 모듈을 준비한다. Linux 통합 시험에는 OBS, NVIDIA 드라이버, FFmpeg, OpenSSL, Bubblewrap, Xvfb, xauth, xdotool, D-Bus, Python과 사용자 네임스페이스가 필요하다. 라이브 프로필에서 실행하지 않는다.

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
python3 -B -m unittest discover -s tests/obs -p 'test_*.py'
```

```sh
plugin=target/staged/obs-multistream/obs-multistream.so
settings=target/staged/obs-multistream/obs-multistream-settings
python3 tests/obs/load.py --check-abi "$plugin"
tests/obs/run.sh load "$plugin"
tests/obs/run.sh native-settings "$plugin" "$settings" --check-gpu --locale ko-KR en-US ja-JP
for scenario in gpu limits audio encrypted cancel bad-cert handoff shared-all shared-main delay markers twitch-youtube platforms fanout \
    twitch twitch-50 twitch-25 chzzk youtube cime-premium cime-uhd-stable \
    cime-uhd-balanced cime-uhd cime-uhd-max; do
    tests/obs/run.sh loopback "$plugin" --scenario "$scenario" || exit 1
done
tests/obs/run.sh pressure "$plugin"
tests/obs/run.sh srt-stop "$plugin"
tests/obs/run.sh cancel-cycles "$plugin" --count 100
tests/obs/run.sh cycles "$plugin" --count 100
for scenario in lock profile exit; do
    tests/obs/run.sh keychain "$plugin" --scenario "$scenario" || exit 1
done
tests/obs/run.sh isolation "$plugin" --seconds 300 --blackout 60 --markers
tests/obs/run.sh endurance "$plugin" --seconds 205 --report-every 15 --record --srt-encrypted --reuse-main --join-interval 45
```
