# MV Tool (Android)

사진을 프레임에 넣어 음악·가사·박자에 맞춘 뮤직비디오를 만드는 휴대폰 앱입니다.
편집 엔진은 데스크톱과 같은 Rust 코드(`crates/mv-mobile`)이고, 이 폴더는 화면(Flutter)과 Android 연동(Kotlin)입니다.

- `lib/engine.dart` — Rust 엔진 연결 (명령·미리보기를 백그라운드 isolate에서 실행)
- `lib/editor/` — 편집 화면: 미리보기, 타임라인, 도구 모음, 가사, 내보내기
- `android/app/src/main/kotlin/.../` — 사진·음악 가져오기, 음악 재생, MediaCodec 내보내기

빌드 방법은 저장소 루트의 README "개발" 항목을 보세요.
