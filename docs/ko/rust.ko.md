# Rust 1.100.1 사용 기준

[English](../en/rust.md) · 한국어

[툴체인](../../rust-toolchain.toml)은 `1.100.1`로 고정하고 [워크스페이스](../../Cargo.toml)의 `rust-version`에도 패치 번호까지 지정한다. 에디션은 2024, 의존성 해석기는 3이다. Rustup은 이 저장소 안에서 사용할 도구를 선택한다. 전역 기본 버전을 바꿀 필요가 없다.

[Rust 1.100.0](https://blog.rust-lang.org/2026/11/12/Rust-1.100.0/)에서 안정화한 표준 라이브러리 API를 사용한다. [1.100.1](https://blog.rust-lang.org/2026/11/27/Rust-1.100.1/)은 일부 타입의 `Iterator` 구현을 추론하지 못하던 문제를 수정했다. 새 기능은 수명과 실패 처리를 더 명확하게 하거나 중복을 줄일 때 적용한다.

| 사용처 | 적용한 API와 이유 |
| --- | --- |
| [OBS 경로](../../crates/obs-multistream-plugin/src/obs/frontend.rs)와 [AVC 헤더](../../crates/obs-multistream-plugin/src/obs/publish.rs) | `std::mem::DropGuard`에 libobs가 할당한 버퍼의 해제를 등록한다. UTF-8 검사나 헤더 처리에 실패해도 같은 해제 경로를 사용한다. |
| [프로필 저장](../../crates/obs-multistream-profiles/src/storage/file.rs)과 [내보내기](../../crates/obs-multistream-settings/src/storage/mod.rs) | 임시 파일을 만든 직후 정리를 등록한다. 대상 파일을 게시한 뒤에는 정리할 임시 이름과 게시된 이름을 구분한다. |
| [주소 정규화](../../crates/obs-multistream-destinations/src/domain/endpoint.rs) | 검증된 호스트에 `trim_prefix('[')`와 `trim_suffix(']')`를 적용해 IPv6 괄호를 한 쌍만 제거한다. |
| [큐 예산](../../crates/obs-multistream-plugin/src/application/buffer.rs) | `AtomicUsize::try_update`와 `checked_add`로 동시 예약과 오버플로를 다룬다. 두 번째 예약에 실패하면 첫 번째 예약도 반환한다. |
| [SRT 전송](../../crates/obs-multistream-srt/src/network/mod.rs) | `as_chunks::<188>()`로 MPEG-TS 패킷 경계를 검사한다. 일부만 들어온 패킷은 전송 전에 거부한다. |
| [종료 처리](../../crates/obs-multistream-plugin/src/obs/media.rs) | `HashMap::extract_if`로 종료된 작업만 회수한다. 다른 대상의 연결 정리가 끝날 때까지 기다리지 않는다. |
| [동시 예약 시험](../../tests/plugin/queue.rs) | `Vec::from_fn`으로 각 큐에 별도 송수신 쌍을 부여하고 같은 전체 예산을 공유한다. |

## 경계와 검사

도메인과 일반 연동에는 워크스페이스의 `unsafe_code = "forbid"`를 적용한다. 플러그인은 기본값이 `deny`이고 [obs/](../../crates/obs-multistream-plugin/src/obs)에서만 명시적으로 예외를 허용한다. Rust 2024의 `#[unsafe(no_mangle)]`, `unsafe extern "C"`, 개별 `unsafe` 블록을 사용하고 호출자·대상 포인터·소유권과 해제 조건을 설명한다. 외부 입력의 오류는 반환값으로 처리한다. 매크로와 FFI를 포함하는 네이티브 빌드는 별도로 검사한다.

```sh
rustc -vV
cargo fmt-check
cargo lint
cargo test-all
cargo test-release
cargo clippy --workspace --locked --all-targets --features native -- -D warnings
cargo test --workspace --locked --features native
```

버전을 올릴 때는 툴체인, 워크스페이스, 메타데이터 검사, [도메인](../../.github/workflows/tests.yml)·[네이티브](../../.github/workflows/native.yml)·[CodeQL](../../.github/workflows/codeql.yml) 워크플로와 이 문서를 한 변경에서 갱신한다. `Cargo.lock`의 별도 변경은 직접 의존성과 전이 의존성의 차이를 확인한다. 릴리스 전에는 [호스트별 빌드](build.ko.md)와 [의존성 검토](security.ko.md)를 반복한다.
