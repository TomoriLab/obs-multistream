# 배포와 외부 구성 요소 고지

[English](../../THIRD_PARTY.md) · 한국어

OBS Multistream의 자체 소스에는 Apache License 2.0을 적용한다. 원문은 LICENSE에 있다. 외부 구성 요소에는 각 구성 요소의 라이선스가 적용된다.

* OBS Studio와 libobs는 GPL-2.0-or-later를 사용한다. [OBS 프로젝트 정책](https://obsproject.com/forum/threads/forum-resource-and-ip-policy.178569/)은 OBS에 링크하는 플러그인에 GPL 준수를 요구한다. 결합된 플러그인을 배포할 때는 GPLv3과 호환되는 방식으로 Apache 고지를 유지하고 해당 소스 코드, 빌드 스크립트와 필요한 라이선스 원문을 제공한다. [Apache의 호환성 안내](https://www.apache.org/licenses/GPL-compatibility.html)를 참고한다.
* 도크는 호스트의 Qt 6 Widgets, Gui, Network와 Core 라이브러리를 동적으로 링크한다. 빌드에 적용되는 [Qt 사용 조건](https://www.qt.io/licensing/open-source-lgpl-obligations)을 확인한다. 패키지 준비 과정에서는 호스트의 Qt와 OBS 라이브러리를 함께 배포하지 않는다.
* 별도 네이티브 설정 실행 파일은 Apache-2.0을 적용한 [Zed GPUI](https://github.com/zed-industries/gpui)를 사용한다. 재배포 전에 Cargo.lock에서 선택한 대상 운영체제별 런타임 의존성을 모두 검토한다.

[배포 파일 생성기](https://github.com/TomoriLab/obs-multistream/blob/main/scripts/packaging/distribute.py)는 원본 Apache 라이선스, [GPLv3 원문](https://github.com/TomoriLab/obs-multistream/blob/main/LICENSES/GPL-3.0.txt), `THIRD_PARTY_LICENSES.txt`와 `SOURCE.txt`를 포함한다. `SOURCE.txt`에는 정확한 소스 커밋이 기록된다. 각 워크플로 아티팩트에는 설치 파일과 함께 소스 코드와 빌드 스크립트를 묶은 압축본이 들어 있다. 프로젝트 원본 소스의 라이선스는 Apache-2.0을 유지한다.

[고지 생성기](https://github.com/TomoriLab/obs-multistream/blob/main/scripts/packaging/notices.py)는 대상 아키텍처의 플러그인과 GPUI 앱이 실행할 때 사용하는 의존성을 잠금 파일 기준으로 선별한다. 크레이트 압축본에 없는 라이선스는 [보충 원문과 출처](https://github.com/TomoriLab/obs-multistream/blob/main/LICENSES/rust/sources.toml)에 기록한다. `seahash`, `pathfinder_geometry`와 일부 `objc2` 패키지에 표준 라이선스 원문을 사용한 경우를 명시했다. 재배포 전에는 이 예외와 실제 호스트 라이브러리의 조건을 확인한다. 개발용 배치 디렉터리에는 프로젝트의 기본 고지만 포함된다.

## 서비스 이름

치지직, 씨미, Twitch와 YouTube는 서비스를 구분하기 위해 표시한다. 이 프로젝트는 해당 서비스와 독립적으로 운영하며 공식 승인, 제휴나 후원을 주장하지 않는다. 치지직 로고와 이를 변형하거나 모사한 이미지는 배포하지 않는다. 네트워크 아이콘은 서비스와 관계없이 RTMP, RTMPS와 SRT를 구분한다. 프로젝트의 Apache-2.0 라이선스는 타인의 상표를 사용할 권리를 부여하지 않는다. 별도로 치지직 브랜드 자료를 사용하기 전에 [네이버 로고 사용 안내](https://help.naver.com/service/30044/contents/23364?osType=COMMONOS)를 확인한다.
