# 네이티브 UI 설계

[English](../en/design.md) · 한국어

[기능 명세](features.ko.md) · [구조와 개발 규칙](architecture.ko.md) · [키체인](settings.ko.md)

## 실제 화면

첫 실행 창에는 송출지 추가와 설정 가져오기만 제공한다. 서버를 추가하면 표시 이름을 바로 편집할 수 있다. 사이드바에서 행을 누르면 편집 대상을 바꾸고 체크박스를 누르면 시작 전 검사에 포함한다. 한 송출지의 상태와 전송 방식을 같은 행에 표시한다.

![첫 실행 화면](../screenshots/first-run-ko.png)

[한국어](../screenshots/settings-ko.png) · [영어](../screenshots/settings-en.png) · [일본어](../screenshots/settings-jp.png) · [저장하지 않은 변경 확인](../screenshots/confirm-ko.png)

![연결과 권한 및 시작 방식을 구분하는 GPUI 화면](../screenshots/connection-ko.png)

넓은 창에서는 권장값과 동시 송출 계획을 나란히 표시한다. 창이 좁아지면 한 열로 전환하고 본문만 스크롤한다. 사이드바의 화면 모드에서 시스템 설정, 라이트, 다크 중 하나를 선택한다. Ctrl+Shift+L 또는 macOS의 Command+Shift+L로 현재 밝기를 전환한다. 이 선택은 현재 설정 창에만 적용한다.

![어두운 모드의 YouTube 추천과 치지직 동시 송출 예산](../screenshots/recommendations-dark-ko.png)

[씨미의 4K 후보](../screenshots/cime-4k-ko.png) · [Twitch의 50 fps 추천](../screenshots/twitch-50-ko.png) · [Twitch 공식 서버 선택](../screenshots/twitch-server-ko.png)

화면은 Linux의 실제 GPUI 창에서 합성 데이터를 사용해 촬영했다. 배경과 활성 상태를 그리는 코드는 [theme.rs](../../crates/obs-multistream-settings/src/presentation/theme.rs)에 있다. 형태와 색상을 확인하는 [테스트](../../tests/settings/theme.rs)와 [실행 화면 촬영](../../tests/settings/appearance.py)을 구분한다.

### OBS 도크

같은 네이티브 위젯을 합성 상태로 렌더링했다. 도크 안에서는 호스트 팔레트와 글꼴을 따른다. 시작·정지·취소에는 아이콘과 이름을 병기하고 재시도 및 평문 경고도 텍스트로 표시한다. 추가 송출 전체 정지는 스크롤 영역 밖에 유지한다.

| 밝은 테마 | 어두운 테마 | 고대비 |
| --- | --- | --- |
| ![밝은 도크](../screenshots/light-dock-ko.png) | ![어두운 도크](../screenshots/dark-dock-ko.png) | ![고대비 도크](../screenshots/high-contrast-ko.png) |

[보안 입력창](../screenshots/dark-credentials-ko.png)은 암호를 일시적으로 보이게 해도 접근성 값과 입력기 조회를 가린다. 네이티브 회귀 검사는 [dock.cpp](../../tests/obs/dock.cpp)에서 수행한다.

## 플랫폼 명칭과 로고

[치지직 공식 로고 다운로드 및 사용 안내](https://help.naver.com/service/30044/contents/23364?osType=COMMONOS)를 2026년 12월 18일 확인했다. 공식 로고는 형태와 색상을 임의로 바꿀 수 없고 상업적 사용이 금지된다. 사전 협의 없이 제휴나 지원 관계로 오인하게 하는 사용도 금지된다. 공식 안내에는 색상 변경, 그림자, 외곽선, 그라데이션, 기울기와 다른 심벌 결합을 피해야 하는 사례가 있다.

이 프로젝트는 치지직을 서비스 식별용 일반 텍스트로 표시한다. 공식 로고와 이를 본떠 그린 그림은 소스, 패키지, 시안과 실행 화면에 포함하지 않는다. 송출지 [아이콘](../../crates/obs-multistream-settings/src/presentation/view/icons.rs)은 프로토콜만 받는다. RTMP는 전파, RTMPS는 방패, SRT는 파형으로 구분한다. 포크나 게시용 이미지에서도 서비스명을 장식한 형태로 로고를 흉내 내지 않는다. [회귀 검사](../../tests/test_policy.py)가 아이콘의 플랫폼 분기와 알려진 서비스 자산 혼입을 점검한다. 릴리스 전에는 실제 화면과 문서 이미지도 검토한다.

## 플랫폼별 설계 시안

왼쪽은 OBS 안에서 실행하는 Qt 도크다. 오른쪽은 별도 프로세스에서 실행하는 Rust GPUI 설정 창이다. 아래 세 이미지는 초기 배치 검토용 정적 시안이다. 현재 구현은 위의 실행 화면을 기준으로 확인한다.

### Windows

![Fluent 2를 적용한 최소 도크와 송출지별 추천 비교](../design/native-windows.png)

### macOS Apple Silicon

![macOS 도크와 분할 선택기를 사용한 설정 창](../design/native-macos.png)

### Linux

![Qt 팔레트를 따르는 OBS 도크와 불투명 설정 창](../design/native-linux.png)

## 화면별 책임

| 작업 | Qt 도크 | GPUI 상세 설정 |
| --- | --- | --- |
| 방송 확인 | 송출 중인 대상 수와 합계, 대상명, 프로토콜, 연동 여부, 상태와 짧은 사유 | 예상 영상·음성 세션 수, 등록된 인코더, 전송률, 오류 사유와 다음 시작용 변경 |
| 송출 제어 | 개별 시작·취소·정지, 플러그인 전체 정지, 상세 설정 열기 | 여러 대상 선택과 사전 검사 결과를 보여 주고 선택 시작을 요청한다. 최종 판단은 OBS 제어기가 맡는다. |
| 설정 | 송출지와 키 상태만 표시한다. | 대상 추가·복제·삭제, 서버, 인코딩, 플랫폼별 추천 비교, 변경 검토를 제공한다. |
| 자격 증명 | 필요하면 별도 네이티브 보안 입력 창을 연다. | 등록·교체·삭제 요청만 보낸다. 기존 키를 읽거나 표시하지 않는다. |

상세 설정을 열어도 OBS를 잠그지 않는다. 도크의 전체 정지는 목록 스크롤 바깥 하단에 고정하고 시작과 떨어뜨린다. 한 번 누르면 확인창 없이 진행 중인 시작·재시도를 취소하며 열린 설정 창의 이전 시작 승인도 무효화한다. 도크를 숨긴 경우에도 OBS 도구 메뉴에서 전체 정지가 가능해야 한다.

## 디자인 시스템

Windows에서는 기본 창에 Mica를 사용하고 일시적인 확인·파일 작업에서 GPUI의 `Blurred` 배경을 요청한다. 탭 밑줄과 선택 행의 왼쪽 표시를 사용한다. macOS에서는 기본 창 버튼과 제목 표시줄을 유지하고 반투명 사이드바, 분할 선택기, 선택 행의 색으로 탐색 위치를 나타낸다. Linux Wayland에서는 합성기가 지원하는 경우 배경 흐림을 요청한다. X11에서는 불투명한 바탕에서 같은 위계를 유지한다.

기본 방송 또는 추가 송출이 활성 상태면 시스템 배경 효과를 끈다. 입력 영역과 본문은 읽기 쉽도록 구분한다. 저장하지 않은 변경 폐기와 키 삭제는 별도 확인창으로 분리하고 취소에 먼저 초점을 둔다. Esc로 취소하고 Tab으로 확인창의 두 버튼 사이를 이동한다. 시스템의 합성 효과 지원 및 접근성 설정에 따른 차이는 해당 운영체제에서 추가로 검증한다.

[Fluent 2](https://fluent2.microsoft.design/)와 [Apple Human Interface Guidelines](https://developer.apple.com/design/human-interface-guidelines/)를 따른다. 공통 상태명과 안전 동작은 동일하게 유지하고 창과 조작 방식은 플랫폼 관례를 우선한다.

| 항목 | Windows | macOS arm64 | Linux |
| --- | --- | --- | --- |
| 소재 | [Fluent 2 Acrylic](https://fluent2.microsoft.design/material)을 일시적인 메뉴와 겹쳐 뜨는 보조 영역에 한 겹만 사용 | [HIG 소재](https://developer.apple.com/design/human-interface-guidelines/materials)를 탐색·제어 영역에만 적용 | OBS·Qt 팔레트와 불투명 바탕을 기본으로 사용 |
| 상세 설정 | 왼쪽 송출지 목록, 탭, 적용 후 취소 순서 | 송출지 사이드바, 분할 선택기, 취소 후 적용 순서 | Fluent 간격 기준과 시스템 버튼 순서 |
| 글꼴 | Segoe UI Variable과 시스템 대체 글꼴 | 시스템 UI 글꼴과 한국어 대체 글꼴 | 데스크톱 기본 글꼴 |
| 키보드 | Ctrl 계열 | [macOS 키보드 관례](https://developer.apple.com/design/human-interface-guidelines/designing-for-macos)에 따라 Command 계열 | 데스크톱 기본 키맵 |

도크는 OBS가 지정한 테마와 글꼴 배율을 유지한다. 기본 간격 단위는 [Fluent 레이아웃](https://fluent2.microsoft.design/layout)의 4를 쓴다. 안쪽 간격 8·12·16, 행 구분선 1, 조작 높이 32 이상은 프로젝트의 논리 단위 기준안이다. 상태명과 수치에는 불투명 바탕을 쓰고 초록·경고색과 문구를 함께 제공한다. 숫자는 자릿수가 바뀌어도 이웃 조작부를 밀지 않는다.

[Microsoft 소재 지침](https://learn.microsoft.com/en-us/windows/apps/design/style/acrylic)에 따라 투명도 축소, 고대비, 절전 상태에서는 단색을 사용한다. 라이브 중 렌더 지연이 발생하거나 플랫폼이 해당 소재를 제공하지 못해도 같은 방식을 쓴다. OBS 미리보기 캡처, 행별 블러, 상시 애니메이션과 별도 렌더 타이머는 사용하지 않는다. 세 플랫폼 모두 웹뷰를 사용하지 않는다.

## 화면 인수 조건

아래는 플랫폼별 출시 시험 항목이다. 실제 수행 범위는 [검증 기록](verification.ko.md)에 둔다.

| ID | 검증 |
| --- | --- |
| DS-01 | 320 논리 단위 너비와 글자 200% 확대에서 가로 스크롤 없이 전체 정지에 접근한다. 대상명은 필요하면 줄바꿈하고 상태·버튼은 자르지 않는다. |
| DS-02 | 키보드만으로 상태 확인, 설정, 취소와 정지가 가능하다. Esc는 편집을 취소하고 호출한 조작부로 돌아간다. 전체 정지는 기본 Enter 동작이 아니다. 키 반복·더블클릭으로 반대 명령이 실행되지 않는다. |
| DS-03 | [Fluent 접근성 기준](https://fluent2.microsoft.design/accessibility)에 따라 일반 텍스트 대비 4.5:1 이상, 필수 조작 경계와 포커스 3:1 이상을 확인한다. 밝은·어두운·고대비·투명도 축소 모드를 각각 시험한다. |
| DS-04 | GPUI 응답 중단·강제 종료·이전 버전에서 도크의 정지와 기존 방송이 유지된다. 재실행 시 현재 상태를 다시 읽고 저장되지 않은 명령은 재생하지 않는다. |
| DS-05 | 실제 장비에서 설정 창을 닫은 뒤 GPUI 프로세스와 전용 GPU 자원이 남지 않는다. 포커스와 키보드 탐색은 OBS 단축키를 가로채지 않는다. |
