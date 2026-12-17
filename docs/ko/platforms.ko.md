# 플랫폼별 송출 설정 추천

[English](../en/platforms.md) · 한국어

[GPUI 설정 창](features.ko.md)에서 플랫폼을 직접 고르면 공식 권장값과 현재 설정을 나란히 보여 준다. 추천 대상은 H.264 하드웨어 인코딩과 AAC 스테레오를 쓰는 SDR 방송이다. 확인일은 2026년 12월 18일이다. 플랫폼이 제시한 값, OBS의 서비스 설정, 플러그인의 절충안을 구별한다.

## 치지직

[네이버 치지직 전용 OBS 설정 가이드](https://ssl.pstatic.net/static/nng/glive/doc/%EC%B9%98%EC%A7%80%EC%A7%81_%EC%A0%84%EC%9A%A9_OBS_%EC%84%A4%EC%A0%95_%EA%B0%80%EC%9D%B4%EB%93%9C.pdf) 2025년 2월판의 1~4쪽과 [OBS 33.0.3 치지직 설정](https://github.com/obsproject/obs-studio/blob/33.0.3/plugins/rtmp-services/data/services.json#L2292-L2314)을 대조했다. 비트레이트와 인코더별 옵션은 PDF의 설정 화면을 기준으로 한다.

| 항목 | 제안하는 값 |
| --- | --- |
| 영상 | 1920×1080, 60 fps. 장치 부하가 크면 30 fps를 대안으로 제안한다. |
| H.264 | CBR 8,000 kbps, 키프레임 간격 1초, B 프레임 0개, High 프로필 |
| 음성 | AAC 192 kbps, 48 kHz, 스테레오 |
| NVENC | P4, 초저지연, 단일 패스, Look-ahead 끔, Psycho Visual Tuning 켬. 장치는 감지한 모델명으로 선택한다. |
| Quick Sync | TU4, 초저지연, 주관적 비디오 향상 켬. 해당 인코더가 제공하는 옵션만 적용한다. |
| Apple Silicon | Apple 하드웨어 인코더와 CBR을 확인한다. 소프트웨어 인코더는 제외한다. |
| AMF·VAAPI | PDF에 전용 옵션 예시가 없다. 공통 값과 실제 제공되는 속성만 비교하고 플랫폼 검증 여부를 별도로 표시한다. |

발급받은 서버 주소와 키를 사용한다. 주소를 임의로 바꾸거나 스킴을 자동 교체하지 않는다. 가이드에 따라 방송 설정을 변경하면 치지직 대상은 정지 후 새 송출 주소를 확인해야 한다. 변경 전 주소로 자동 재연결하거나 기본 OBS 방송을 대신 정지하지 않는다.

## YouTube Live

[YouTube 공식 라이브 인코더 가이드](https://support.google.com/youtube/answer/2853702?hl=ko)의 H.264 열에서 가져온 영상 값이다. 최소값은 추천값과 구분한다. AV1·HEVC 열을 H.264에 사용하지 않는다.

| 해상도 | fps | 최소 kbps | 권장 kbps |
| --- | --- | --- | --- |
| 2160p | 60 | 14,000 | 50,000 |
| 2160p | 30 | 11,000 | 42,000 |
| 1440p | 60 | 8,000 | 34,000 |
| 1440p | 30 | 7,000 | 21,000 |
| 1080p | 60 | 6,000 | 17,000 |
| 1080p | 30 | 5,000 | 14,000 |
| 720p | 60 | 3,000 | 8,000 |
| 720p | 30 | 3,000 | 8,000 |
| 480p | 30 | 400 | 4,000 |
| 360p | 30 | 400 | 4,000 |

RTMPS를 우선 제안한다. CBR, 키프레임 2초 권장·최대 4초, B 프레임 2개, 참조 프레임 1개, CABAC, Rec.709 8비트, 프로그레시브를 비교한다. 스테레오 기준 AAC 128 kbps, 44.1 kHz를 제안한다. 4K는 일반 지연 모드 제약도 알린다. HDR 입력은 이 SDR 추천에서 제외한다.

## 씨미

씨미는 [송출 모드별 설정](https://guide.ci.me/streamer-guide/stream-settings/recommended-streaming-settings)을 구분한다. 스튜디오에서 사용할 모드와 송출 권한을 먼저 확인한다. 추가 송출에는 스튜디오가 발급한 RTMP 또는 RTMPS 서버 주소를 사용하고 키는 OBS의 보안 입력 창에서 등록한다.

| 모드 | 영상 | 음성 | 적용 방법 |
| --- | --- | --- | --- |
| [기본 방송](https://guide.ci.me/streamer-guide/stream-settings/1080p-stream-settings) | 최대 1080p60, 자동 비트레이트 | AAC 최대 160 kbps | 기본 방송에서 Amazon IVS와 멀티트랙 비디오를 사용한다. 상세 설정에 절차만 표시한다. |
| [1080p Premium](https://guide.ci.me/streamer-guide/stream-settings/premium-1080p-stream-settings) | 1080p60, CBR 8,500 kbps | AAC 320 kbps | 전용 주소를 확인한다. 기존 하드웨어와 B 프레임 설정을 유지한다. |
| [4K](https://guide.ci.me/streamer-guide/stream-settings/setting-up-4k-streams) | 3840×2160, 60 fps, CBR 25,000~35,000 kbps | AAC 320 kbps | OBS 출력 크기가 일치하고 NVENC가 등록된 환경에서 제공한다. |

직접 적용하는 두 모드는 키프레임 1초와 48 kHz 스테레오를 권장한다. 4K 가이드의 오디오 예시는 트랙 1이다. 플러그인은 사용자가 선택한 트랙과 GPU를 유지한다. 실제 출력이 59.94 fps이면 그 값을 표시한다. OBS의 샘플레이트와 해상도, 모니터 설정은 바꾸지 않는다.

- **4K 안정성 우선**은 25,000 kbps, NVENC P5, 단일 패스, Look-ahead 끔, B 프레임 0개다.
- **4K 균형과 화질 우선**은 각각 28,000과 32,000 kbps다. 35,000 kbps는 가이드의 상한으로 따로 표시한다. P6, 1/4 해상도 2패스와 Look-ahead를 쓴다. 프로젝트는 가이드가 허용한 B 프레임 0~2개 중 2개를 선택했다. 모든 4K 후보에서 High 프로필과 높은 품질 조정을 적용하고 적응형 양자화를 끈다.
- 4K 가이드는 대칭형 500 Mbps 이상과 1 Gbps 권장을 명시한다. 추천 화면의 계산은 지정한 추가 송출 예산과 미디어 전송량을 비교한다. 회선 대칭 여부와 실제 지속 속도는 사용자가 확인해야 한다.

[씨미 동시 송출 정책](https://guide.ci.me/streamer-guide/stream-settings/multi-streaming-and-third-party-policies)에 따르면 YouTube 이외의 플랫폼으로 동시에 송출할 때는 스튜디오에서 해당 옵션을 켜야 하며 수수료율이 8%p 오른다. 파트너와 개국공신은 YouTube 외 플랫폼의 동시·교차 송출에 제한이 있다. [설정 절차](https://guide.ci.me/streamer-guide/stream-settings/setting-up-multi-streaming)와 계약 조건을 확인한다. 플러그인은 계정 권한과 수수료를 조회하거나 변경하지 않는다.

![씨미 Premium과 4K를 비교하고 32,000 kbps를 초안에 적용한 화면](../screenshots/cime-4k-ko.png)

## Twitch

[Twitch 인제스트 API](https://dev.twitch.tv/docs/video-broadcast/reference/ingest/)가 제공하는 보안 주소에서 키를 뺀 `rtmps://ingest.global-contribute.live-video.net/app`을 사용한다. 접속 화면에서 직접 선택할 때만 서버를 채운다. 다른 인제스트 호스트도 지정할 수 있다. 경로는 `/app` 또는 `/app/`까지만 허용한다. [스트림 키](https://dashboard.twitch.tv/settings/stream)는 OBS의 보안 입력 창에서 별도로 등록한다. 키가 포함된 전체 송출 URL은 저장과 가져오기에서 거부한다.

[Twitch 방송 가이드](https://help.twitch.tv/articles/en_US/Knowledge/broadcasting-guidelines)의 단일 H.264 NVENC 설정을 기준으로 한다. 아래 값에 CBR, 키프레임 2초와 B 프레임 2개를 적용한다. NVENC를 명시한 경우 품질 설정으로 P5를 사용한다. 자동 선택과 다른 하드웨어 백엔드는 유지한다.

| 크기 | 60 또는 50 fps | 30 또는 25 fps |
| --- | --- | --- |
| 1920×1080 | 6,000 kbps | 4,500 kbps |
| 1280×720 | 4,500 kbps | 3,000 kbps |

음성은 호환성을 고려한 AAC-LC 96 kbps로 제안한다. 공식 가이드의 최대치는 160 kbps다. 1080p60 하나에 필요한 미디어 예산은 6,096 kbps다. 50 fps 입력에서는 50과 25 fps를, 100 fps 입력에서는 50 fps만 제안한다. 60 fps 입력을 50 fps로 바꾸거나 영상을 확대하지 않는다.

추가 대상은 영상 한 개와 오디오 트랙 한 개를 전송한다. [Enhanced Broadcasting](https://help.twitch.tv/s/article/enhanced-broadcasting?language=en_US)과 [VOD 전용 오디오 트랙](https://obsproject.com/kb/twitch-vod-track-guide)이 필요하면 OBS 기본 방송을 사용한다. Twitch의 [이용약관 11절](https://legal.twitch.com/en/legal/terms-of-service/)과 [동시 송출 FAQ](https://help.twitch.tv/s/article/simulcasting-guidelines?language=en_US)를 확인한다. Twitch에서도 다른 플랫폼과 동등한 수준의 시청 경험과 소통을 제공해야 한다. 다른 동시 방송으로 시청자를 유도하거나 외부 채팅을 합쳐 Twitch 방송에 표시하지 않는다.

[공식 서버 선택 화면](../screenshots/twitch-server-ko.png)

![Twitch에서 OBS 50 fps 입력에 맞는 네 가지 후보를 비교하는 화면](../screenshots/twitch-50-ko.png)

## 치지직과 YouTube를 동시에 보낼 때

입력은 1080p60이고 OBS 기본 방송과 별도로 두 곳에 송출한다고 가정한다. 표의 합계에는 전송 오버헤드가 없다. 인코더 수는 플러그인이 소유하는 개수다. 예시의 공유안은 영상만 공유하며 음성은 각 플랫폼의 비트레이트에 맞춰 분리한다.

| ID | 치지직 | YouTube | 영상 / 음성 | 합계 | 판정 |
| --- | --- | --- | --- | --- | --- |
| RC-01 | 1080p60 8,000 | 1080p60 17,000 | 2 / 2 | 25.320 Mbps | 각 플랫폼 영상 권장값을 적용한다. |
| RC-02 | 1080p60 8,000 | 720p60 8,000 | 2 / 2 | 16.320 Mbps | 회선 부담을 줄인다. 해상도와 키프레임 설정이 달라 영상 인코더는 2개다. |
| RC-03 | 1080p60 8,000 | 1080p60 8,000 | 1 / 2 | 16.320 Mbps | 치지직의 1초·B0을 공유한다. YouTube의 영상 최소값은 넘지만 17,000·2초·B2 권장값과 다르다. 실수신 검증과 사용자의 명시적 선택이 필요하다. |

OBS 오디오가 48 kHz이면 YouTube의 44.1 kHz 권장값과 다르다고 알린다. 두 오디오 인코더를 만들었다고 별도 리샘플링이 동작한다고 가정하지 않는다. 해상도·프레임률·오디오 샘플레이트·색 공간을 조정하기 위해 OBS 전역 설정을 바꾸지 않는다.

## 추천 순서

예산을 모르면 세 칸을 모두 비운 채 개별 추천을 비교한다. 한 칸이라도 입력하면 세 값을 모두 채워야 한다. 추천마다 영상과 음성의 합계와 하드웨어 세션 수를 확인한다. 선택하는 시점에는 OBS에서 해당 인코더를 계속 쓸 수 있는지 다시 확인한다. 추천 적용은 초안만 바꾼다. 실제 시작에는 저장한 프로필 한도를 적용한다.

1. OBS 출력의 해상도, 분수 프레임률, 색 공간의 HDR 여부, 샘플레이트와 채널 수를 읽는다. [형식 판정 코드](../../crates/obs-multistream-settings/src/application/recommend.rs)는 정수 비율로 30·60·120 fps와 각각의 1000/1001 배율을 판정한다. Twitch에서는 정수 25·50·100 fps도 지원한다. 30 fps 입력에서 30 fps를 만들 때는 1로 나눈다. 59.94 fps에서 29.97 fps를 만들 때는 2로 나눈다.
2. 단일 플랫폼은 원본보다 크지 않고 나눗수 1 또는 2로 만들 수 있는 후보만 표시한다. 치지직·YouTube 동시 비교는 1080p60 또는 1080p59.94 출력을 만들 수 있어야 적용할 수 있다. HDR, 미확인 입력과 스테레오 외 구성에서는 자동 적용을 차단한다. 수동 편집은 가능하다. 음성 샘플레이트가 권장값과 다르면 안내하고 OBS 전역 설정은 유지한다.
3. 업로드의 80%를 초기 운용 예산으로 제안한다. `추가 예산 = max(0, 지속 업로드 × 0.8 − 기본 방송 − 기타 예약 대역폭)`이다. 20% 여유는 프로젝트의 운용 가정이다. 플러그인에서 이미 사용 중인 전송량은 시작 단계에서 따로 계산하므로 외부 사용량에 중복해서 넣지 않는다.
4. 치지직과 YouTube를 함께 추가하는 경우 RC-01, RC-02, RC-03 순서로 비교한다. HW 세션이 하나뿐이면 앞의 두 후보는 보류한다. RC-03의 절충은 확인창을 거친다. 같은 백엔드와 장치 등 실제 세션 키가 일치해야 영상을 공유한다.
5. ‘초안 반영’은 선택한 대상에만 적용한다. 서버, 키, 트랙, 기본 방송과 다른 대상의 프리셋은 유지한다. 값을 저장하기 전에 변경을 취소할 수 있다. 확인 중 입력 형식이나 송출 세대가 바뀌면 다시 확인한다. [자원 한도](encoding.ko.md#프로필별-한도)는 별도 버튼으로 지정하고 저장해야 실제로 적용된다.
6. 추천표와 출처는 이 문서 및 [치지직](../../crates/obs-multistream-recommendations/src/domain/platforms/chzzk.rs)·[YouTube](../../crates/obs-multistream-recommendations/src/domain/platforms/youtube.rs)·[씨미](../../crates/obs-multistream-recommendations/src/domain/platforms/cime.rs)·[Twitch](../../crates/obs-multistream-recommendations/src/domain/platforms/twitch.rs) 모듈에서 함께 관리한다. 방송 중에는 원격 조회와 자동 변경을 하지 않는다. 개별 인코더의 부가 옵션, 색상과 샘플레이트는 실제 장치에서 확인해야 한다.

![1080p30 입력에서 30 fps만 제시하는 동작](../screenshots/recommendations-30-ko.png)

### 추천 시험

지속 업로드가 40 Mbps이고 기본 방송이 6.16 Mbps라면 추가 예산 25.84 Mbps로 RC-01이 들어간다. 30 Mbps이면 17.84 Mbps로 RC-02가 들어간다. 이때 추가 영상 세션을 1개만 허용하면 RC-03만 비교한다. 25 Mbps이면 13.84 Mbps로 세 후보 모두 보류한다. 키프레임과 B 프레임을 다르게 유지한 상태에서 두 인코더가 잘못 합쳐지거나, 키·서버 주소·기본 방송이 추천 적용으로 변경되면 실패다.
