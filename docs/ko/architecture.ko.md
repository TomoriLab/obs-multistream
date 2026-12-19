# 도메인 구조와 개발 규칙

[English](../en/architecture.md) · 한국어

[개발 계획](PLAN.ko.md) · [화면 설계](design.ko.md) · [테스트 워크플로](../../.github/workflows/tests.yml)

## 도메인 경계

[프로젝트 구조와 코드 조직화](https://wikidocs.net/275509)의 도메인 기반 배치를 사용한다. [도메인 주도 설계](https://wikidocs.net/275501)에 따라 같은 용어를 설계, Rust 타입과 시험에서 일관되게 사용한다. ‘방송 세션’은 OBS 기본 방송의 한 주기, ‘송출지’는 서버와 정책을 묶은 대상, ‘시도’는 대상의 개별 접속이다. ‘인코딩 프리셋’과 ‘OBS 프로필’은 서로 다른 개념이다.

각 도메인을 먼저 나누고 그 안에서 역할을 나눈다. Cargo 패키지와 디렉터리 이름은 `obs-multistream-<도메인>`이다. Rust 모듈을 참조할 때만 하이픈이 밑줄로 바뀐다. `domain/`은 상태와 불변 조건, `application/`은 사용 흐름과 여러 규칙의 조합을 맡는다. 외부 연동은 해당 도메인 안에서 역할을 바로 드러내는 이름을 쓴다. 비어 있는 계층은 만들지 않는다.

| 패키지 | 책임 | 주요 경로 |
| --- | --- | --- |
| [obs-multistream-streaming](../../crates/obs-multistream-streaming/src) | 시작·정지·재시도 상태 전이와 방송 세대 | `domain/controller.rs`, `application/group.rs` |
| [obs-multistream-destinations](../../crates/obs-multistream-destinations/src) | 대상과 프리셋, URL, 가져오기 검증, IPC 형식 | `domain/`, `ipc/wire.rs` |
| [obs-multistream-encoding](../../crates/obs-multistream-encoding/src) | HW 선택, 공유 기준, FLV와 MPEG-TS, 업로드와 세션 한도 | `domain/`, `application/capacity.rs` |
| [obs-multistream-recommendations](../../crates/obs-multistream-recommendations/src) | 치지직·YouTube·씨미·Twitch 권장값과 동시 송출 예산 | `domain/platforms/`, `domain/rendition.rs`, `domain/admission.rs` |
| [obs-multistream-credentials](../../crates/obs-multistream-credentials/src) | 비밀 형식, 등록·조회·삭제와 운영체제별 저장 | `domain/`, `application/`, `keychain/` |
| [obs-multistream-profiles](../../crates/obs-multistream-profiles/src) | 프로필 식별자, 변경 번호, 단일 작성자와 원자적 저장 | `domain/document.rs`, `storage/file.rs` |
| [obs-multistream-rtmp](../../crates/obs-multistream-rtmp/src) | RTMP 게시와 응답 제한, TLS 검증, 취소 | `domain/`, `rtmp/`, `network/`, `tls/` |
| [obs-multistream-srt](../../crates/obs-multistream-srt/src) | SRT caller 연결, 인증과 재전송, 송신 기한 | `domain/`, `srt/`, `network/` |
| [obs-multistream-plugin](../../crates/obs-multistream-plugin) | OBS 모듈과 실행 수명, 네이티브 도크, 워커 조합 | `src/obs/`, `src/runtime/`, `src/ipc/`, `src/keychain/`, `native/` |
| [obs-multistream-settings](../../crates/obs-multistream-settings/src) | 편집 초안, 시작 검토, 네이티브 창과 이식 파일 | `application/`, `presentation/`, `ipc/`, `storage/` |
| [obs-multistream-i18n](../../crates/obs-multistream-i18n) | PO 검증과 내장 카탈로그, 언어 선택 | `compiler/`, `src/domain/`, [루트 i18n](../../i18n/README.ko.md) |

[단일 책임과 의존성 역전](https://wikidocs.net/347333)을 적용한다. 도메인은 libobs, Qt, GPUI, 키체인 구현을 참조하지 않는다. 외부 동작이 필요하면 사용하는 도메인이 좁은 인터페이스를 정의한다. 예를 들어 제어기는 출력 시작과 취소를 요청하고 어댑터가 해당 시도의 결과와 정리 완료를 돌려준다. 도메인 시험에서는 어댑터를 모의 출력으로 바꾼다. 인코더 할당과 실시간 송출 상태의 최종 결정권은 플러그인에 있다.

### 플랫폼별 추천

플랫폼별 규칙은 [`domain/platforms/`](../../crates/obs-multistream-recommendations/src/domain/platforms)의 `chzzk.rs`, `cime.rs`, `twitch.rs`, `youtube.rs`에 둔다. 시험은 [`tests/recommendations/platforms/`](../../tests/recommendations/platforms)에서 같은 이름으로 관리한다. 공통 출력 형식은 `domain/rendition.rs`, 여러 플랫폼을 조합하는 정책은 `domain/admission.rs`가 맡는다. OBS 출력에 맞는 후보를 판정하고 초안에 적용하는 단계는 설정 도메인의 [추천 유스케이스](../../crates/obs-multistream-settings/src/application/recommend.rs)에서 처리한다.

## Qt 도크와 GPUI의 분리

[OBS 프런트엔드](https://docs.obsproject.com/reference-frontend-api)의 `obs_frontend_add_dock_by_id`는 QWidget을 받는다. OBS 소유의 Qt 도크를 유지하고 상세 설정은 [GPUI](https://gpui.rs/)로 별도 프로세스에서 연다. [GPUI의 이벤트 루프](https://gpui.rs/docs/concepts/contexts/)와 OBS 메인 루프를 같은 스레드에서 중첩하지 않는다. [화면 설계](design.ko.md)에 따라 다음 경계를 적용한다.

1. 사용자가 설정을 열 때만 설치 경로가 확인된 실행 파일을 직접 시작한다. 셸, PATH 검색, 로컬 HTTP 서버, 브라우저와 웹뷰는 사용하지 않는다. OBS 인스턴스당 하나만 열고 다시 요청하면 기존 창을 활성화한다. macOS에서도 마지막 창을 닫으면 프로세스를 끝낸다.
2. 자식 프로세스에 필요한 통신 핸들만 넘긴다. Windows에서는 표준 입출력용 파이프를 사용하고 macOS와 Linux에서는 방향별 유닉스 소켓 쌍을 사용한다. 한 프레임은 128 KiB로 제한한다. 대기 중인 명령과 답변은 각각 최대 16개다. 공개 포트와 전역 소켓 경로를 만들지 않는다. 프로토콜 버전 불일치 시 설정만 차단한다.
3. 메시지에 요청 ID, 프로필 세대, 설정 버전, 명령 범위와 대상 ID를 넣는다. 크기와 대기열에는 상한을 둔다. 알 수 없는 명령이나 오래된 요청은 거부한다. 시작 승인은 한 번만 소비하며 전체 정지, 프로필 전환, 자식 종료 시 무효화한다. 상태 통지는 최신 값만 유지한다.
4. 현재 프로필 저장과 키체인 접근은 플러그인만 수행한다. GPUI는 사용자가 선택한 이식용 파일만 별도로 읽고 쓴다. GPUI의 키 등록·교체 요청은 OBS 측 네이티브 보안 입력 창을 연다. 키·토큰·암호·키체인 참조 원문을 GPUI, IPC, 명령행, 환경 변수와 로그에 보내지 않는다. 설정 창에는 등록 여부와 정제된 작업 결과만 알린다.
5. 도크 정지는 자식 응답이나 파일·네트워크 대기를 거치지 않는다. 자식 오류는 저장 중인 초안과 대기 요청에만 영향을 준다. 부모 종료 시 통신을 닫고 자식도 종료한다. 다시 열면 최신 스냅샷을 요청한다.

## 문서 관리

기본 언어는 영어다. 저장소 루트 문서는 영어판을 루트에 두고 한국어판을 `docs/ko/`에 둔다. 안내서는 `docs/en/<이름>.md`와 `docs/ko/<이름>.ko.md`로 나눈다. [번역 안내서](../../i18n/README.ko.md) 두 판은 카탈로그와 함께 `i18n/`에 둔다. 화면과 시안은 `docs/screenshots/`와 `docs/design/`에서 함께 관리한다.

제목 아래의 언어 링크로 같은 문서의 다른 언어판을 연다. 나머지 내부 링크는 선택한 언어를 유지한다. [문서 검사](../../tests/test_documentation.py)에서 두 판의 경로와 링크, 제목 앵커를 확인한다. 설정 시험에서는 두 판의 JSON 예제를 플러그인의 설정 파서로 검증한다.

## 테스트 주도 개발

1. **Red** — 관측 가능한 동작 하나를 골라 저장소 루트의 `tests/<도메인>/`에 먼저 작성한다. 실제 진입점에서 실패시키고 기대한 원인인지 확인한다. 회귀 수정은 변경 전 코드에서 재현한다.
2. **Green** — 실패한 테스트를 통과시키는 최소 구현을 추가한다. 경계값·오류·취소 결과를 함께 확인한다.
3. **Refactor** — 이름, 소유권과 중복을 정리하고 같은 테스트와 전체 워크스페이스 검사를 다시 실행한다. PR에 실패 원인, 검증 명령과 실행하지 않은 실기 시험을 구분해 남긴다.

[테스트](../../tests)는 루트의 `tests/<도메인>/`에서 관리한다. 공개 API는 패키지의 `[[test]]`로 연결한다. 비공개 구현은 `#[cfg(test)]`와 `#[path]`로만 참조한다. [가상 시계와 송출 제어](../../tests/streaming), [추천 경계값](../../tests/recommendations), [실제 수신·장애 주입](../../tests/obs)을 별도로 실행한다.

## Cargo와 GitHub Actions

[PSBoot의 루트 설정](https://github.com/psboot-dev/psboot/blob/8f4b7a9c44e5f76b21e29207f7a235c44d47786d/.cargo/config.toml)을 참고해 [.cargo/config.toml](../../.cargo/config.toml)에 워크스페이스 검사 별칭과 `OBS_MULTISTREAM_FIXTURES` 상대 경로를 둔다. [Cargo 설정 탐색](https://doc.rust-lang.org/cargo/reference/config.html)에 따라 저장소 루트 또는 하위 크레이트에서 실행한다. PSBoot의 WinPE 링커와 진입점 옵션은 OBS 플러그인에 적용하지 않는다.

```sh
cargo fmt-check
cargo lint
cargo test-all
cargo test-release
```

[테스트 워크플로](../../.github/workflows/tests.yml)는 push, pull request, 수동 실행에 연결한다. [GitHub 호스팅 러너](https://docs.github.com/en/actions/reference/runners/github-hosted-runners)에서 `ubuntu-latest`, `ubuntu-26.04-arm`, `windows-latest`, `windows-11-arm`, `macos-latest`의 Rust 호스트와 1.100.1 버전을 확인한 뒤 같은 네 명령을 실행한다. Linux에서 [패키지명 검사](../../tests/policy/workspace.py)를 실행한다. 읽기 권한만 부여하고 체크아웃 인증을 남기지 않는다. 일반 PR에 방송용 비밀이나 실기 장비를 제공하지 않는다.

[네이티브 워크플로](../../.github/workflows/native.yml)는 세 운영체제에서 OBS SDK와 Qt를 준비한 뒤 OBS 모듈과 GPUI 설정 앱을 디버그와 릴리스 모드로 빌드하고 각 패키지를 별도 디렉터리에 구성한다. [네이티브 로더 검사](../../tests/obs/load.py)는 각 패키지의 모듈을 로드해 이름, libobs API 버전과 필수 함수를 확인한다. macOS에서는 각 번들의 Info.plist와 실행 파일 두 개의 arm64 아키텍처도 확인한다. [생성 도구](../../scripts/packaging/)는 [템플릿](../../packaging/)을 읽어 임시 디렉터리에 설치 명세를 생성한다. 업로드 전에 [패키징 시험](../../tests/packaging/)으로 실제 배포 파일을 검사한다. OBS 호스트 초기화와 방송 시작은 별도 통합 시험으로 수행한다. `cargo native`와 `cargo native-release`는 같은 기능 조합을 사용한다. [Rust 1.100.1 사용 기준](rust.ko.md)과 [빌드 방법](build.ko.md)을 함께 확인한다.

## Rust 보안 검토

[ANSSI Rust 보안 가이드 v1.0](https://messervices.cyber.gouv.fr/documents-guides/anssi-guide-programming_rules_to_develop_secure_applications_with_rust-v1.0.pdf)의 규칙 번호로 검토한다. 규칙과 권고를 구별하고 자동 검사가 대신할 수 없는 검토 항목을 기록한다.

| 관련 항목 | 적용 및 검증 |
| --- | --- |
| R1~R6 | Rust 1.100.1 툴체인, 기본 빌드 프로필, rustfmt와 Clippy를 사용한다. 자동 수정은 diff를 사람이 검토한다. |
| R7~R8 | 외부 패키지 추가 전 의존성 변경, 버전과 RustSec 권고를 검토한다. [잠금 파일](../../Cargo.lock)을 사용하고 [직접·전이 의존성](security.ko.md)을 검토한다. |
| R10~R16 | 도메인에서 unsafe를 금지한다. 산술은 범위를 넓히거나 명시적으로 경계를 처리한다. 실패는 타입으로 반환하고 경계값을 시험한다. 테스트 외부에서 panic, unwrap, expect와 미검사 인덱싱을 Clippy로 차단한다. |
| R17~R28 | 메모리 누수, 민감 버퍼 정리, Drop의 패닉과 참조 순환을 검토한다. 종료나 충돌 시 Drop만으로 보안이 유지된다고 가정하지 않는다. Send·Sync 수동 구현에는 스레드 안전성 근거가 필요하다. |
| R32~R51 | FFI는 플러그인의 `obs/`에 국한한다. C 호환 타입, 포인터 유효 기간, null과 잘못된 열거값, 콜백 규약, 참조 획득·해제와 패닉 경계를 검토한다. Rust 소유 객체를 C 값으로 내보내지 않는다. 실제 OBS 로드·취소·언로드 시험을 통과해야 한다. |
