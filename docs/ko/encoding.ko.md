# 인코더 공유와 시작 전 계산

[English](../en/encoding.md) · 한국어

[Qt 도크와 GPUI 창](features.ko.md)에서 시작하거나 설정을 바꿀 때 같은 계산을 사용한다. 계산은 두 단계로 나눈다. 사전 검사에서는 필요한 인코더와 예상 전송량을 구한다. 실제 시작에서는 현재 방송과 장치 상태를 다시 확인하고 자원을 확보한다.

## 입력과 결과

대상별로 설정 버전, 제어 방식, 시작할 방송 세션, 인코더 출처, 현재 영상·음성 정보와 서비스 요구 조건을 받는다. 결과에는 시작 가능 여부, 제외 사유, 최종 영상·음성 값, 기존 인코더 사용 여부, 추가 세션 수와 예상 kbps가 들어간다. 키와 암호는 계산에 사용하지 않는다.

1. 현재 OBS 프로필과 설정 버전이 바뀌었으면 이전 검사 결과를 폐기한다. 연동 대상은 기본 방송 상태와 지연을 확인한다. 검사가 끝나기 전에 취소한 대상은 시작하지 않는다.
2. 프리셋이 있으면 프리셋의 설정 전체를 사용한다. 개별 편집 시에는 유효 설정을 복사해 프리셋에서 분리한다. [경로 결정](../../crates/obs-multistream-encoding/src/domain/route.rs)은 HW 등록 여부, 장치 선택, 트랙 범위와 QSV의 16비트 비트레이트 한도를 검사한다.
3. 플러그인이 관리하는 영상·음성 인코더는 각각 비교한다. 요청한 설정 이름이나 송출지 이름이 달라도 실제 값이 모두 같으면 공유한다. 설정을 비교할 수 없으면 분리하고 그 이유를 표시한다.
4. ‘OBS 기본 인코더 사용’은 연동 전용이다. 기본 출력이 활성화된 뒤 영상과 음성을 모두 확인한다. v1 직접 재사용 기준은 H.264 한 개와 AAC 한 개다. 다중 영상, 추가 음성 트랙, 패킷 형식 불일치는 직접 재사용을 막고 플러그인 프리셋을 안내한다. OBS 기본 출력을 변경하거나 임의로 새 인코더를 만들지 않는다.
5. 이미 실행 중인 풀과 새 요청을 합쳐 중복을 제거한다. 프로필에 지정한 회선과 영상 세션 예산을 적용한다. 사용자가 지정하지 않은 한도나 실제 장치 여유를 자동으로 추정하지 않는다. 실제 확보에 실패하면 해당 인코더가 필요한 새 대상만 실패한다. 이미 방송 중인 대상을 끄거나 다른 인코더로 자동 전환하지 않는다.

| 구분 | 공유 판정에 사용하는 값 |
| --- | --- |
| 영상 | 프로필 세대, H.264 백엔드와 장치, 해상도, 프레임률 나눗수, 영상 비트레이트, 키프레임 간격, B 프레임 수, NVENC 프리셋과 저지연 설정 |
| 음성 | 프로필 세대, 믹서 트랙과 AAC 비트레이트. OBS의 채널 구성과 샘플레이트는 공통이다. |
| 제외 | 서버 주소, 키, 송출지 ID, 연동·독립 구분, 재시도 횟수. 이 정보는 출력이나 제어기가 관리한다. |

트랙 N은 [믹서 인덱스 N−1](https://github.com/obsproject/obs-studio/blob/33.0.3/frontend/utility/AdvancedOutput.cpp#L152-L179)로 인코더를 생성하고 출력의 오디오 슬롯 0에 연결한다. 영상은 그대로 두고 트랙만 바꿀 수 있다. 이미 활성화된 영상에 새 음성이 합류하면 [초기 동기화 경로](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-output.c#L2608-L2636)가 달라질 수 있어 수신 측에서 동기를 확인한다.

NVENC의 표준값은 P4다. P5는 단일 패스와 Look-ahead 끔, P6는 1/4 해상도 2패스와 Look-ahead 켬을 사용한다. 두 옵션에서 적응형 양자화를 끈다. P6는 영상 분석에 추가 GPU 자원을 사용하므로 [씨미 4K](platforms.ko.md#씨미)에서 프레임 지연이 발생하면 P5와 B 프레임 0개를 먼저 검토한다. 같은 해상도와 비트레이트라도 NVENC 세부 설정이 다르면 인코더를 분리한다.

## 계산 예시

공통 조건은 영상 1080p 6,000 kbps, AAC 160 kbps, 트랙 1이다. 독립 SRT는 720p 3,000 kbps와 트랙 2를 쓴다. SRT용 [MPEG-TS 모듈](../../crates/obs-multistream-encoding/src/domain/mpeg_ts.rs)이 키프레임마다 SPS·PPS와 오디오의 ADTS 헤더를 추가한다. 프로토콜이 달라도 동일한 원본 H.264·AAC 인코더를 공유할 수 있다.

| ID | 조건 | 정리 후 플러그인 영상 / 음성 수 | 추가 송출 합계 |
| --- | --- | --- | --- |
| EN-01 | 연동 RTMP와 RTMPS가 공통 설정을 쓰고 독립 SRT도 송출 | 2 / 2 | 15,480 kbps |
| EN-02 | EN-01에서 RTMPS의 트랙만 2로 변경 | 2 / 2 | 15,480 kbps |
| EN-03 | EN-01에서 RTMPS의 영상만 4,500 kbps로 변경 | 3 / 2 | 13,980 kbps |
| EN-04 | RTMP가 호환되는 OBS 기본 인코더를 재사용하고 연동 SRT의 직접 재사용은 불일치로 차단된다. 독립 SRT는 유지한다. | 1 / 1 | 9,320 kbps |
| EN-05 | 기본 지연이 있는 상태로 EN-01 시작 요청 | 1 / 1 | 3,160 kbps |
| EN-06 | EN-01에서 RTMPS를 정지하고 RTMP는 유지 | 2 / 2 | 9,320 kbps |

EN-01은 `(6,000 + 160) × 2 + (3,000 + 160) = 15,480 kbps`다. 기본 방송도 같은 1080p 설정이면 전체 명목 합계는 21,640 kbps다. 전송 헤더, 패킷 재전송과 기타 앱 트래픽은 포함하지 않는다. 기본 방송 수치를 읽을 수 없으면 추가 송출 합계만 표시한다.

EN-02에서는 SRT가 이미 사용 중인 트랙 2의 AAC를 RTMPS도 사용한다. 세 곳의 영상과 음성 조건을 모두 같게 하면 영상 1개와 음성 1개만 필요하다. 각 서버에 보낼 데이터는 세 번 계산한다.

### 프로필별 한도

[추천 비교](platforms.ko.md)에서 지속 업로드, 기본 방송·기타 사용량, 플러그인에 할당한 영상 세션 수를 입력한다. ‘프로필 한도로 지정’ 후 저장하면 이후의 개별 시작, 일괄 시작, 연동 자동 시작과 재시도에 한도가 적용된다. 새 연결은 먼저 승인된 대상부터 계산한다. 조정한 한도는 기존 송출을 중지하지 않는다.

기준은 현재 적용 중인 설정이다. 저장한 다음 시작용 값은 기존 사용량을 낮추지 않는다. 재시도와 정리 중인 대상도 계산에 포함한다. 기본 인코더를 빌리면 전용 세션은 증가하지 않지만 매 연결의 영상·음성 전송량은 추가한다. 한도가 있고 기본 방송의 고정 비트레이트를 확인하지 못하면 해당 요청을 보류한다. [판정 시험](../../tests/encoding/planning.rs)과 [스냅샷 회귀](../../tests/settings/workflow.rs)에서 두 계산을 검증한다.

## 실행과 회수

[인코더 풀](../../crates/obs-multistream-plugin/src/obs/encoders.rs)은 항목별 약한 참조를 가진다. 시작한 출력과 정리 작업은 인코더 쌍의 강한 참조를 보유한다. 연결 하나를 정지해도 참조가 남아 있는 인코더는 유지한다. 크기가 다르면 OBS의 GPU 스케일링을 요청한다. 실제 텍스처 전달과 메모리 복사 여부는 장치와 렌더러에서 확인해야 한다.

### 검증 방법

[수신 시험](../../tests/obs/loopback.py)에서 `shared-all`은 RTMP·RTMPS·SRT에 H.264와 AAC 한 쌍을 사용한다. `audio`는 마지막 대상의 믹서 트랙만 바꾼다. 영상 수는 그대로이고 AAC가 하나 늘어야 한다. 모든 수신 파일의 해상도와 코덱을 확인하고 440 Hz와 880 Hz를 디코딩해 트랙을 구별한다. `limits`에서는 한도를 초과한 세 번째 시작을 두 번 거부한 뒤 한도가 정확히 맞을 때 시작한다.

## 하드웨어 영상 인코딩

v1은 영상 인코딩에 하드웨어를 사용한다. AAC 음성, 패킷 처리, UI에는 CPU가 필요하다. [OBS 하드웨어 가이드](https://obsproject.com/kb/hardware-encoding)와 33.0.3 소스에서 확인한 다음 경로를 시험한다. 각 조합은 실기 시험을 통과해야 지원 목록에 올린다.

| 플랫폼 | 검증할 H.264 경로 | 판정 기준 |
| --- | --- | --- |
| Windows x64 | [NVENC](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-nvenc/nvenc.c#L1404-L1422), [AMF](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-ffmpeg/texture-amf.cpp#L1802-L1825), [Quick Sync](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-qsv11/obs-qsv11.c#L1327-L1357) | 선택한 장치와 실제 인코딩 세션, 수신 H.264 영상을 대조한다. |
| Linux x86_64 | NVENC, Intel Quick Sync, Intel·AMD [VAAPI](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-ffmpeg/obs-ffmpeg-vaapi.c#L1207-L1237) | 렌더 장치 접근, 인코딩 기능과 실제 세션을 확인한다. 디코딩 전용 장치는 제외한다. |
| macOS Apple Silicon arm64 | [VideoToolbox](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/mac-videotoolbox/encoder.c#L518-L525) | 실제 세션의 HW 사용과 CBR 동작을 확인한다. |

Windows ARM64와 Linux AArch64에서도 같은 장치 검색 절차를 사용한다. 해당 아키텍처의 OBS가 H.264 하드웨어 인코더를 제공해야 한다. 패키지 설치만으로 특정 장치와 드라이버의 인코딩 지원까지 확인할 수 없으므로 대상 장비에서 조합별로 검증한다.

### 그래픽 장치 선택

[GPUI 인코딩 화면](../screenshots/gpu-menu-ko.png)의 **그래픽 장치** 드롭다운에서 모델을 선택한다. 기본값인 **자동**은 해당 인코더가 사용할 장치를 결정하도록 둔다. 자동 HW 상태에서 특정 모델을 선택하면 해당 모델의 백엔드도 함께 선택한다. 이미 백엔드를 지정했다면 호환되는 항목만 표시한다. **새로 고침**은 저장하지 않은 편집을 유지한다.

- NVENC는 [CUDA Driver API](https://docs.nvidia.com/cuda/cuda-driver-api/group__CUDA__DEVICE.html)로 모델명과 장치 식별 정보를 조회한다. 같은 모델은 PCI 위치로 구분한다. [OBS의 GPU 속성](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-nvenc/nvenc-properties.c#L205-L207)은 여러 장치가 있을 때 숫자 범위만 제공하므로 CUDA 순서와 모델을 연결한다. 설정에는 UUID의 SHA-256만 보관한다.
- VAAPI는 [OBS H.264 속성 목록](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-ffmpeg/obs-ffmpeg-vaapi.c#L1027-L1096)의 활성 항목에서 모델을 가져온다. 렌더 노드가 문자 장치인지 확인하고 시스템 장치 경로와 공급사·모델 정보로 식별한다. 같은 PCI 슬롯에 같은 모델을 교체한 경우 장치 고유값이 없으면 구별하지 못할 수 있다.
- 이 버전의 Quick Sync, AMF와 Apple VideoToolbox는 OBS가 장치를 선택한다. 기본 인코더 재사용에서는 기본 방송이 이미 선택한 장치를 따른다. 사용할 수 있는 H.264 인코더와 실제 장치 세션 확보 여부는 구분한다.

[장치 검색](../../crates/obs-multistream-plugin/src/obs/devices.rs)은 설정 창을 열거나 목록을 새로 고칠 때, 또는 장치를 지정한 대상이 연결을 시작할 때만 별도 스레드에서 실행한다. 해당 프로필의 동시 요청은 진행 중인 검색에 합류한다. [장치 매핑](../../crates/obs-multistream-plugin/src/application/devices.rs)은 실제 장치 번호와 렌더 경로를 OBS 안에만 둔다. 장치가 사라지거나 이전 설정에 번호나 경로만 남아 있으면 자동으로 다른 장치를 선택하지 않는다. 목록에서 장치를 다시 선택하거나 자동으로 바꿔 저장한다.

장치 번호를 직접 지정하면 [OBS NVENC가 비텍스처 CUDA 경로를 선택할 수 있다](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/obs-nvenc/nvenc.c#L924-L949). 이 경우에도 실제 NVENC 세션과 복사 비용을 따로 확인한다. 장치를 지정할 필요가 없으면 자동을 권장한다. 다른 PC로 옮기는 파일에는 로컬 장치 식별값을 넣지 않는다.

### 선택과 검증

1. 실행 중인 OBS에 등록된 공개 H.264 인코더를 확인한다. 자동 선택 순서는 NVENC, Quick Sync, AMF, VAAPI, VideoToolbox다. 등록 여부는 장치 초기화 성공을 뜻하지 않는다. 사용자가 지정한 GPU는 현재 검색 결과에서 다시 확인한다. 실패 시 사용자에게 알리고 해당 요청을 종료한다.
2. 입력 텍스처를 그대로 전달할 수 있으면 우선한다. [PASS_TEXTURE](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-encoder.h#L35-L41)는 프레임 전달 방식만 나타낸다. [재지정 후 ID](https://github.com/obsproject/obs-studio/blob/33.0.3/libobs/obs-encoder.c#L2045-L2048)만으로 HW 사용을 확정하지 않는다. CPU 메모리를 거쳐 HW로 인코딩한 경우는 복사 경로로 따로 기록한다.
3. 기본 방송 인코더를 빌릴 때도 같은 HW 조건을 적용한다. x264이거나 HW 여부를 확인할 수 없으면 기본 인코더 재사용을 막는다. 별도 HW 세션에 대한 사용자 선택을 받는다. 기본 방송의 설정은 유지한다.
4. Apple의 [하드웨어 강제 옵션](https://developer.apple.com/documentation/videotoolbox/kvtvideoencoderspecification_requirehardwareacceleratedvideoencoder)과 [실제 세션 속성](https://developer.apple.com/documentation/videotoolbox/kvtcompressionpropertykey_usinghardwareacceleratedvideoencoder)을 구분한다. OBS 33.0.3의 기본 VideoToolbox는 HW 속성 확인 실패만으로 중단하지 않는다. 공개 API로 강제·확인을 보장할 수 없으면 해당 경로를 출시하지 않는다. 별도 VideoToolbox 어댑터에서 세션 생성 시 HW를 강제하고 속성을 확인하는 실험을 우선한다.
5. 프리셋의 인코더, 장치와 설정을 확정한 뒤 시작한다. 초기화 실패 시 해당 신규 출력만 정리한다. 백엔드가 실제 HW를 보장하지 못하면 지원 미확인 상태로 두고 자동 추천하지 않는다. 무단 CPU 전환이나 사용자 모르게 다른 GPU를 선택하는 동작은 금지한다.

### 실기 시험

| ID | 절차 | 통과 기준 |
| --- | --- | --- |
| HW-01 | 각 OS에서 연동·독립 × RTMP·RTMPS·SRT × 공통·개별 설정 12조합을 시험한다. | 실제 장치 세션과 수신 측 H.264 디코딩을 함께 확인한다. 인코더 이름이나 낮은 CPU 사용률만으로 통과시키지 않는다. |
| HW-02 | EN-01~06을 실행하고 신규 세션 수와 메모리 전송을 기록한다. | 같은 유효 설정이 중복 생성되지 않는다. 트랙 변경으로 영상 세션 수가 늘지 않는다. |
| HW-03 | 모의 어댑터와 전용 시험 장비에서 신규 세션 확보 실패를 재현한다. | 신규 대상만 실패한다. 기존 송출과 녹화에 추가 정지나 SW 전환이 없다. |
| HW-04 | 인코더 실패를 주입한 뒤 복구 가능한 장치로 수동 재시작한다. | 영향을 받은 공유 그룹을 정확히 표시하고 자동 재시작 폭주나 참조 누수가 없다. |
