# OBS Multistream 번역

[English](README.md) · 한국어

이 디렉터리는 Qt 도크, Rust 플러그인과 GPUI 상세 설정 창이 함께 쓰는 유일한 번역 원본이다. 소스의 상대 경로에서 확장자를 `.po`로 바꾸고 앞에 `i18n/<언어>/`를 붙인다. 예를 들어 [송출 명령](../crates/obs-multistream-plugin/src/runtime/commands.rs)의 번역은 [한국어](ko/crates/obs-multistream-plugin/src/runtime/commands.po), [영어](en/crates/obs-multistream-plugin/src/runtime/commands.po), [일본어](jp/crates/obs-multistream-plugin/src/runtime/commands.po)로 나뉜다. [Qt 도크](../crates/obs-multistream-plugin/native/presentation/dock.cpp)도 같은 규칙을 따른다.

| 디렉터리 | PO 헤더 | 인식하는 언어 예시 |
| --- | --- | --- |
| `ko/` | `Language: ko` | `ko`, `ko-KR`, `ko_KR.UTF-8` |
| `en/` | `Language: en` | `en`, `en-US`, 지원하지 않는 언어 |
| `jp/` | `Language: ja` | `ja`, `ja-JP`, `ja_JP.UTF-8`, `jp` |

플러그인은 시작할 때 OBS의 언어를 읽는다. 설정 창에는 부모가 선택한 언어 코드만 `OBS_MULTISTREAM_LOCALE`로 전달한다. 독립 실행 시에는 이 변수, `LC_ALL`, `LC_MESSAGES`, `LANG` 순으로 확인한다. 시스템 언어가 바뀌면 OBS를 다시 시작한다. 지원하지 않는 언어에는 영어를 적용한다.

## 문구 추가와 이동

1. 정적인 ID를 정한다. 영역은 `dock.`, `plugin.`, `settings.`로 구분하고 번역을 바꿔도 의미가 같으면 ID를 유지한다. 동적으로 ID를 조합하지 않는다.
2. Rust에서는 `tr("plugin.saved")`, Qt 브리지에서는 `translated("dock.start")`처럼 쓴다. Rust 가변 문구는 `trf`와 `{attempt}` 같은 이름 있는 인수를 쓴다. Qt 문자열은 `%1`, `%2`를 사용한다. 문장 단위로 번역하며 비밀값이나 원시 서버 오류를 인수로 넘기지 않는다.
3. 저장소 루트에서 `python3 scripts/sync_i18n.py --sync`를 실행한다. 새 ID는 세 언어에 빈 번역을 만들고 실패 상태를 반환한다. 소스 이동 시 기존 번역과 항목 주석을 옮긴다. 같은 ID를 여러 파일에서 쓰면 정렬상 첫 번째 파일이 보관한다.
4. 각 언어의 `msgstr`을 채운다. 사용하지 않는 ID는 자동 삭제하지 않는다. 삭제인지 이름 변경인지 확인하고 세 언어에 같은 조치를 취한다. 중복 ID도 먼저 정리한다.
5. 검사를 실행하고 소스와 세 언어의 변경을 함께 검토한다.

```sh
python3 scripts/sync_i18n.py --check
find i18n -name '*.po' -exec msgfmt --check -o /dev/null {} \;
cargo test --locked -p obs-multistream-i18n
```

## 파일 형식과 검증

UTF-8 gettext PO 파일의 단일 `msgid`와 `msgstr`, 주석, 이어지는 따옴표 문자열을 지원한다. 항목 사이에는 빈 줄을 둔다. JSON과 공통인 이스케이프만 사용한다. 복수형, 문맥별 키, 검토 전 상태인 `fuzzy`, NUL, 빈 번역은 허용하지 않는다. 언어마다 자리표시자의 순서를 바꿀 수 있지만 이름과 개수는 보존한다.

[빌드 스크립트](../crates/obs-multistream-i18n/build.rs)가 카탈로그를 검증하고 실행 파일과 플러그인에 정적 문자열을 포함한다. 설치 후 PO 파일을 읽거나 송출 중 번역 서버에 접속하지 않는다. 번역을 수정하면 두 바이너리를 모두 다시 빌드한다. [CI](../.github/workflows/tests.yml)는 경로·키 일치, 자리표시자, gettext 문법과 단위 시험을 검사한다.
