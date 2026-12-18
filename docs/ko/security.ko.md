# 보안 검토

[English](../en/security.md) · 한국어

[구조와 ANSSI 검토 항목](architecture.ko.md#rust-보안-검토) · [설정과 자격 증명](settings.ko.md) · [안정성](reliability.ko.md)

## 신뢰 경계

서버 응답, URL, 가져온 파일, 기존 설정, 자식 프로세스의 입력과 늦게 도착한 콜백은 검증 대상으로 본다. 관리자가 설치한 OBS와 운영체제, 플러그인 디렉터리의 실행 파일과 현재 사용자의 계정은 신뢰한다. 같은 사용자 권한으로 실행 파일을 바꾸거나 OBS 프로세스 메모리를 읽을 수 있는 공격자까지 격리하지 못한다.

| 항목 | 방어와 확인 방법 |
| --- | --- |
| 인증 정보 | [Secret](../../crates/obs-multistream-credentials/src/domain/record.rs)은 `Zeroizing` 버퍼로 보관하고 `Debug`를 가린다. 키와 암호는 보안 입력 창과 해당 송출 시도에서만 취급한다. GPUI와 파일로는 상태 및 불투명한 식별자만 보낸다. [자격 증명 시험](../../tests/credentials)과 [실행 수명 시험](../../tests/plugin/credential_lifecycle.rs)에서 검증한다. |
| 키 교체 | 운영체제에 새 버전을 쓰고 읽어 일치할 때만 활성화한다. 같은 참조의 다른 값을 발견하면 덮어쓰기와 자동 삭제를 금지한다. 취소, 조회 실패, 충돌, 삭제 대기와 재시작을 시험한다. OS 저장소와 파일 시스템 사이에는 단일 원자적 트랜잭션이 없어 저장 중 전원 손실이나 이중 오류가 나면 정리 대기 항목이 남을 수 있다. |
| 프로필 | 실제 `basic.ini`가 있는 디렉터리의 경로 해시와 난수 표식으로 격리한다. [원자적 저장과 작성자 잠금 시험](../../tests/profiles/profiles.rs)은 복제와 경로 재사용, 심볼릭 링크, 중복 키를 다룬다. 원래 경로에 표식까지 포함한 백업을 복원하면 같은 프로필로 인식한다. |
| IPC와 파일 | 실행 파일은 모듈의 형제 경로로 한정한다. 자식의 환경을 지우고 필요한 변수만 허용한다. 프레임당 128 KiB, 수신 명령과 미전송 답변은 각각 16건으로 제한한다. 세대와 순번이 바뀌면 이전 작업을 거부한다. [이식 파일](../../tests/settings/transfer.rs)은 특별 파일, 심볼릭 링크와 기존 파일 덮어쓰기를 거부한다. |
| 네트워크 | 평문 전송에는 명시적 동의가 필요하다. RTMPS는 원래 호스트명과 운영체제 신뢰 루트로 검증하며, 서버가 요구한 리디렉션을 따르지 않는다. SRT 암호화 시 키 협상을 확인하고 재전송을 포함한 DATA의 암호화 플래그도 확인한다. 미디어가 암호화되더라도 SRT Stream ID는 핸드셰이크에서 노출될 수 있다. Stream ID에 비밀을 넣지 않는다. |
| 자원 고갈 | RTMP의 명령·AMF0·청크 입력 크기와 깊이, SRT의 재전송 창과 NAK 처리량을 제한한다. 출력 큐가 차면 해당 대상만 정지한다. [전송 시험](verification.ko.md)에서 지연 수신기와 명시적 거부를 각각 확인한다. |
| FFI | [캡처 브리지](../../crates/obs-multistream-plugin/native/obs/capture.cpp)가 SDK의 패킷 참조를 하나씩 획득한다. 전송과 변환은 콜백 밖에서 처리한다. [패킷 수명 시험](../../tests/obs/capture.cpp)은 원본을 먼저 해제한 뒤 별도 스레드에서 FLV용 변환, 원본 읽기와 취소를 함께 수행한다. |

운영 로그에는 비밀, 서버 원문과 입력한 키를 넣지 않는다. 설정의 표시 이름과 서버 주소는 공개 정보로 취급한다. 주소 경로 자체가 토큰인 구성은 지원하지 않는다. Qt, 프로토콜 라이브러리와 운영체제가 만드는 내부 복사본까지 완전히 지운다고 보장할 수 없다. 특히 RTMP 세션은 게시 키를 자체 문자열로 보유한다. 충돌 덤프와 상세 로그는 민감 자료로 분류한다.

진단 출력에서는 검증 전의 초안 ID, 장치 식별값, 이름과 서버 주소를 제외한다. [송출지 시험](../../tests/destinations/model.rs)과 [추천 시험](../../tests/settings/workflow.rs)에서 합성 식별값을 넣어 검증한다. [Twitch 주소 시험](../../tests/destinations/transfer.rs)에서는 공개 앱 경로에 키가 붙은 설정의 가져오기도 차단한다.

## 전송 의존성 검토

[Cargo.lock](../../Cargo.lock)으로 전체 그래프를 고정하고 네이티브 빌드와 CI에서 `--locked`를 사용한다. 다음은 2026-12-18에 사용한 버전이다.

| 경로 | 버전과 선택 이유 | 검증 |
| --- | --- | --- |
| [RTMP](../../crates/obs-multistream-rtmp) | `rtmp-runtime 0.14.1`, `broadcast-core 0.1.2`, `mio 1.2.6`. 프로토콜 상태와 네트워크 I/O를 분리해 중지 시 소켓을 닫는다. | 비정상 상태 전이, 응답 길이와 서버 리디렉션 거부, 핸드셰이크·쓰기 중 취소, FFmpeg 8·9 수신 |
| [TLS](../../crates/obs-multistream-rtmp/src/tls) | `rustls 0.23.49`, `aws-lc-rs 1.20.0`, `rustls-native-certs 0.8.5`. 연결별 제공자와 기본 안전 프로토콜을 사용한다. 수신 호스트 이름을 DNS로 얻은 IP로 대체하지 않는다. | 임시 CA 정상 연결, 미신뢰 루트, 호스트명 불일치, 인증서 응답 지연, 평문 전환 여부 |
| [SRT](../../crates/obs-multistream-srt) | `srt-runtime 0.14.1`의 `std`와 `link`를 선택한다. UDP 소켓과 타이머는 플러그인이 소유한다. 매 연결마다 OS 난수를 새로 사용한다. | 실제 FFmpeg·libsrt와 평문 및 암호화 수신, 잘못된 암호, 암호화 거부, 지연 승인, 유실 패킷 재전송 |
| [주소와 저장소](../../crates/obs-multistream-credentials) | `url 2.5.9`, `zeroize 1.9.2`, `secret-service 6.0.0`, `security-framework 3.7.0`, `windows-native-keyring-store 1.1.0` | 형식·길이·서버 바인딩 검사, Linux의 임시 D-Bus와 실제 Secret Service, Apple·Windows 대상 Rust 검사 |
| [설정 창](../../crates/obs-multistream-settings) | `gpui 0.3.0`, `gpui_platform 0.3.0`. Unix 파일 열기 플래그에 `libc 0.2.191` 상수만 사용한다. | 로컬 IPC 외 명령 거부, 미리보기와 취소, 동일 경로 경합, 자식 종료 시험 |

```sh
cargo install cargo-audit --version 0.23.0 --locked
cargo audit
cargo tree --workspace --locked --features native -e normal,build
cargo tree -p obs-multistream-plugin --locked --features native -e normal,build
```

한국 시각 2026년 12월 19일에 RustSec 데이터베이스 [d1dd20e](https://github.com/RustSec/advisory-db/commit/d1dd20eee77ca1ca60ed63d7bc9c0d1db691e284)로 잠금 파일 680개 패키지를 검사했다. 알려진 취약점 일치 건수는 0건이고 유지보수 중단 경고가 5건이다.

- [paste 1.0.15](https://rustsec.org/advisories/RUSTSEC-2024-0436.html)는 잠금 파일에 남아 있지만 Linux 네이티브 기능 조합의 의존성 트리에는 나타나지 않았다.
- [ttf-parser 0.25.1](https://rustsec.org/advisories/RUSTSEC-2026-0192.html), [zvariant 5.15.1](https://rustsec.org/advisories/RUSTSEC-2026-0370.html), [zbus_names 4.3.5](https://rustsec.org/advisories/RUSTSEC-2026-0371.html), [zvariant_derive 5.15.1](https://rustsec.org/advisories/RUSTSEC-2026-0372.html)는 Linux GPUI 설정 창의 전이 의존성이다. Linux 키체인 경로는 별도의 `zbus 6`을 쓴다. GPUI와 접근성 라이브러리를 갱신할 때 이 경로를 다시 검토한다.

검사는 알려진 Rust 권고와 대조한다. C++ 라이브러리, OBS, 드라이버 및 미공개 취약점은 별도 검토 대상이다. [CI](../../.github/workflows/tests.yml)는 매 변경에서 다시 검사한다. 의존성 경고를 일괄 무시하지 않는다.

## GitHub 보안 검사

### CodeQL

[CodeQL Analysis](../../.github/workflows/codeql.yml)는 풀 리퀘스트, `main` 푸시와 수동 실행에 [고급 설정](https://docs.github.com/en/code-security/concepts/code-scanning/setup-types)을 적용한다. Rust, C/C++, Python과 GitHub Actions에 `security-extended`를 적용하고 결과는 언어별로 구분한다. 소스와 Actions 메타데이터를 읽고 코드 스캔 결과만 쓸 수 있다. 체크아웃한 디렉터리에 인증 정보를 남기지 않는다.

[CodeQL 빌드 방식](https://docs.github.com/en/code-security/reference/code-scanning/codeql/build-options-for-compiled-languages)은 언어별로 다르다. Rust는 1.100.1에서 `none`을 사용하며 분석기가 빌드 스크립트와 절차적 매크로를 실행할 수 있다. C/C++은 고정한 OBS SDK와 Qt를 사용해 Linux의 `oms_bridge` 대상을 CMake로 직접 빌드한다. 조건부 컴파일로 제외된 Windows·macOS 코드는 해당 운영체제에서 추가 검토한다. Python과 워크플로는 빌드 없이 검사한다.

비공개 조직 저장소는 GitHub Code Security 또는 이에 해당하는 Advanced Security 지원이 필요하다. 워크플로 기반 고급 설정을 사용한다. [기본 설정은 별도 워크플로를 중지하고 결과 업로드를 막을 수 있다](https://docs.github.com/en/code-security/reference/code-scanning/troubleshoot-analysis-errors/results-different-than-expected). 이 워크플로는 저장소의 이용 권한이나 보안 설정을 변경하지 않는다.

첫 검사에서 Rust 시험용 자격 증명에 쓰인 상수 31건과 Python 시험용 TLS 설정 1건이 발견됐다. [Rust 시험용 자격 증명](../../tests/fixtures/credentials.rs)은 실행할 때마다 생성하고 [로컬 시험용 클라이언트와 서버](../../tests/obs/rtmps.py)는 TLS 1.2 이상을 요구하도록 수정했다. [재검사](https://github.com/TomoriLab/obs-multistream/actions/runs/50191023395)에서는 네 항목 모두 경고가 0건이었다. GitHub에서 32건의 상태가 모두 `fixed`로 바뀌었다. 경고를 무시하거나 경로와 쿼리를 검사에서 제외한 사례는 없다.

### Dependency Review

[Dependency Review](../../.github/workflows/dependency-review.yml)는 읽기 권한으로 풀 리퀘스트의 기준 커밋과 제안 커밋을 비교한다. 의존성 그래프 API를 직접 사용한다. 제안 코드를 체크아웃하거나 댓글을 게시하지 않으며 OpenSSF Scorecard 조회도 끈다. 런타임·개발·분류 미상 의존성에서 심각도 낮음 이상의 알려진 취약점이 새로 들어오면 검사를 실패로 처리한다. 수정 버전이 알려져 있으면 요약에 표시한다.

첫 풀 리퀘스트 전에 [의존성 그래프를 켠다](https://docs.github.com/en/code-security/how-tos/secure-your-supply-chain/secure-your-dependencies/enable-dependency-graph). 비공개 조직 저장소에서 [의존성 검토](https://docs.github.com/en/code-security/concepts/supply-chain-security/dependency-review)를 사용하려면 Code Security 지원도 필요하다. 푸시 워크플로가 성공해도 풀 리퀘스트 검사의 동작은 따로 확인해야 한다. 라이선스 검사 기능은 켜되 프로젝트별 허용 목록은 따로 지정하지 않았다. 호환성은 [배포 고지](THIRD_PARTY.ko.md)를 기준으로 검토한다. 기존 의존성을 포함한 전체 잠금 파일은 별도의 [RustSec 검사](../../.github/workflows/tests.yml)에서 계속 확인한다.

한국 시각 2026년 12월 19일에 GitHub가 이 저장소의 매니페스트 17개를 인식했다. [의존성 비교 API](https://docs.github.com/en/rest/dependency-graph/dependency-review#get-a-diff-of-the-dependencies-between-commits)로 [시험용 자격 증명 변경](https://github.com/TomoriLab/obs-multistream/compare/67d789c64bb7f0df37f0952953e318297c649f75...96c7263af38eff5d2213b775f404eb0b2ef6a681)을 조회하자 `getrandom`을 개발 의존성으로 추가한 두 곳이 모두 표시됐다. 이후 하드웨어 시험과 네이티브 워크플로 변경에서는 의존성 차이가 없었다. API 접근과 변경 감지를 확인했다.

외부 통신을 차단한 임시 환경에서 Node.js 24로 [워크플로에 고정한 액션](https://github.com/actions/dependency-review-action/tree/bbc44d14a204704ccc493733616cd1e93a0321ec)을 실행했다. 풀 리퀘스트 이벤트와 API는 로컬에서 모의 구성했다. 앞서 조회한 실제 변경, 변경 없음, 시험용 의존성 제거는 통과했다. 심각도가 낮은 가상 취약점이 런타임·개발·분류 미상 의존성에 각각 추가된 세 경우와 HTTP 403 응답은 모두 검사에 실패했다. 실제 풀 리퀘스트는 만들지 않았다. GitHub의 풀 리퀘스트 이벤트 전달과 브랜치 보호 동작은 별도 확인이 필요하다.
