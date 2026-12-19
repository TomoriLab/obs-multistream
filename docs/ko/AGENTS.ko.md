# OBS Multistream 공동 개발

[English](../../AGENTS.md) · 한국어

이 저장소에서는 [공동 설계와 구현](PLAN.ko.md#공동-설계와-구현)에 따라 Gemini 4 Neon과 GPT-6.3-Astra가 함께 작업한다.

1. 기획과 구현을 시작할 때 Neon이 맡을 산출물을 정하고 `agy models`에서 확인한 Gemini 4 Neon으로 작업을 병렬로 시작한다. 설계 단계에는 설계안과 시험 명세를 맡긴다. 구현 단계에는 담당 Rust 코드와 회귀 테스트를 직접 작성하게 한다.
   Gemini와 Codex의 사용량을 각각 확인한다. 해당 서비스의 기본 할당량과 그 작업에 쓸 수 있는 보유 크레딧을 모두 소진했다고 확인한 경우에만 `pi`로 전환한다. 시간 초과나 일시적인 요청 제한만으로 소진을 판단하지 않는다. `pi`에서 Gemini 작업은 `continuum-router/gemini-4-neon`으로 이어가고 Codex 작업은 `continuum-router/gpt-6.3-astra`를 우선한다. [모델 전환 절차](PLAN.ko.md#모델-전환)에 따라 실제 모델명과 작업 범위를 기록한다.
2. 두 모델이 같은 파일을 동시에 수정하지 않도록 담당 범위와 인터페이스를 먼저 정한다. 모델에 전달하는 자료에서 실제 송출 키, 암호, 사용자 프로필과 원본 방송 로그를 제외한다.
3. 작성자가 아닌 모델이 변경과 실패 경로를 검토한다. 보안이나 송출 수명에 영향을 주는 변경은 재현 조건과 검증 결과를 함께 남긴다.
4. 결과를 보고할 때 Neon이 작성한 부분과 검토한 부분을 구분한다. 지정 모델을 사용할 수 없으면 그 사실과 대체 작업 범위를 밝힌다.

## 구조와 검증

[도메인 구조와 개발 규칙](architecture.ko.md)을 따른다. 새 크레이트는 `crates/obs-multistream-<domain>`에 두고 Cargo 패키지명과 디렉터리명을 일치시킨다. 순수 도메인에는 OBS, Qt, GPUI 의존성과 unsafe 코드를 넣지 않는다.

기능과 결함 수정은 실패하는 테스트부터 작성한다. 실패 원인을 확인한 뒤 최소 구현과 리팩터링을 거쳐 같은 시험을 다시 실행한다. 완료 전 [공용 Cargo 설정](../../.cargo/config.toml)의 `cargo fmt-check`, `cargo lint`, `cargo test-all`, `cargo test-release`로 검증한다.

OBS 내장 제어는 최소 Qt 도크로 유지하고 상세 설정에는 별도 GPUI 프로세스를 사용한다. 웹뷰와 브라우저 기반 GUI는 사용하지 않는다. [네이티브 UI 설계](design.ko.md)와 [키체인 경계](settings.ko.md#os-키체인)를 지킨다.

테스트 코드, 회귀 재현용 스크립트와 픽스처는 모두 저장소 루트의 `tests/` 아래에 둔다. `tests/<도메인>/`에 테스트를 작성하고 크레이트 매니페스트의 `[[test]]`로 연결한다. 비공개 구현 테스트는 `#[cfg(test)]`와 `#[path]`로 루트 테스트 파일만 참조한다. 운영 코드 안에는 테스트 본문을 작성하지 않는다. `python3 tests/policy/workspace.py`로 위치와 패키지 메타데이터를 확인한다.

배포 메타데이터와 템플릿은 `packaging/{debian,rpm,arch,macos,windows}/`와 `packaging/manifest.toml`에 둔다. 생성 코드는 `scripts/packaging/`, 검증 코드는 `tests/packaging/`에 둔다. 다섯 대상 모두 GitHub 호스팅 러너에서 빌드하고 검증한다. macOS는 Apple Silicon만 지원하고 Windows와 Linux는 x86_64와 AArch64를 지원한다.

Rust 1.100.1과 Edition 2024를 기준으로 한다. 새 크레이트는 루트의 버전, Rust 버전, 에디션과 Apache-2.0 라이선스를 상속한다.

도메인 안에서 비즈니스 규칙은 `domain/`, 유스케이스는 `application/`에 둔다. 연동은 `obs/`, `keychain/`, `storage/`, `ipc/`처럼 역할별로 이름을 정한다. GUI는 `presentation/`에 둔다.

사용자에게 표시하는 문구는 [번역 규칙](../../i18n/README.ko.md)에 맞춰 루트 `i18n/{ko,en,jp}/`에 원본 소스 경로를 그대로 반영한 PO 파일로 관리한다. 소스를 이동하면 `python3 scripts/sync_i18n.py --sync` 후 `--check`로 검증한다.

기본 마크다운 문서는 영어로 작성한다. 루트 문서의 영어판은 루트에 두고 한국어판은 `docs/ko/<이름>.ko.md`에 둔다. 안내서는 `docs/en/<이름>.md`와 `docs/ko/<이름>.ko.md`로 나눈다. 번역 안내서는 카탈로그와 함께 `i18n/`에 둔다. 두 판을 서로 연결하고 문서 안에서는 선택한 언어로 이동하도록 한다.

[네이버 치지직 공식 로고 사용 안내](https://help.naver.com/service/30044/contents/23364?osType=COMMONOS)와 [프로젝트 표시 원칙](design.ko.md#플랫폼-명칭과-로고)을 따른다. 현재 배포본은 치지직을 일반 텍스트로 표시하고 프로토콜별 공통 아이콘을 사용한다. 코드 변경 시 문서에 실린 실행 화면도 확인한다.
