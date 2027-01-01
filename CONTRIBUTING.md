[Talky](README.md) / 기여하기

# Talky에 기여하기

오류는 [버그 신고](https://github.com/thsvkd/talky/issues/new?template=bug.yml), 개선 제안은 [기능 제안](https://github.com/thsvkd/talky/issues/new?template=feature.yml)을 이용해 주세요. 말투 오류를 제보할 때는 가상의 문장으로 **의도한 말 → 전사 원문 → 최종 결과**를 구분하면 어느 단계에서 문제가 생겼는지 알 수 있습니다. 비공개 제보는 [보안 안내](SECURITY.md)를 따르세요.

## 로컬 환경

저장소를 포크하고 [빌드 준비](README.md)를 마친 뒤 작업 브랜치를 만듭니다. 웹 화면은 기본 HTML, CSS, JavaScript를 사용합니다. 별도 프런트엔드 패키지 설치는 필요하지 않습니다.

```bash
git switch -c fix/short-description
./scripts/check.sh                            # macOS, Linux
pwsh -NoProfile -File scripts/check.ps1       # Windows
```

GitHub Actions가 Windows x64, macOS arm64, Linux x64와 arm64를 모두 검사합니다. `--self-test`는 메모리 DB를 쓰며 마이크나 실제 전사 서버를 사용하지 않습니다. 일반 실행은 현재 사용자의 앱 설정을 사용하므로 실제 녹음 테스트는 별도 테스트 계정과 공개 가능한 문장으로 진행하세요. `TALKY_HOME`에 빈 폴더를 지정하면 설정을 따로 둘 수 있습니다.

Linux의 단축키, 녹음, 붙여넣기를 끝까지 확인하려면 버려도 되는 컨테이너에서 [E2E 스크립트](scripts/e2e/setup.sh)를 사용하세요. [X11](scripts/e2e/x11.sh)과 [Wayland](scripts/e2e/wayland.sh)용이 있습니다.

## 코드에서 찾을 곳

| 변경 대상 | 시작 지점 | 검증할 동작 |
| --- | --- | --- |
| 단축키와 붙여넣기 | [platform](src/platform/mod.rs): [Windows](src/platform/windows.rs), [macOS](src/platform/macos.rs), [Linux](src/platform/linux.rs) | 길게 누르기, 짧게 누르기, 창 전환, 클립보드 복원 |
| 녹음과 효과음 | [audio.rs](src/audio.rs), [chime.rs](src/chime.rs), [mute.rs](src/mute.rs) | 장치 오류, 컴퓨터 소리 끄기와 복원, 마이크 종료 이후 재생 |
| 중간 전사와 취소 | [pipeline.rs](src/pipeline.rs) | 남은 음성 처리, 취소 후 붙여넣기 방지 |
| 서버 설정과 요청 | [server.rs](src/server.rs), [api.rs](src/api.rs) | 기본 주소 검증, 키 비노출, 말투와 숫자 보호 |
| 기록과 보관 기간 | [store.rs](src/store.rs) | 저장 안 함, 녹음 제외, 만료와 무제한 |
| 앱 안의 업데이트 | [update.rs](src/update.rs) | 서명과 체크섬 거부, 설치 실패 시 복구, 재실행 |
| 창과 앱 명령 | [main.rs](src/main.rs), [메인 화면](web/index.js), [오버레이](web/rec.js) | 두 창의 상태 일치, 설정 저장, 모드 전환 |

## 검증 절차

1. 수정한 동작을 재현하는 테스트를 추가하세요. 말투 검사라면 [기존 예시](src/api.rs)처럼 허용해야 할 수정과 거부할 수정을 구분합니다.
2. `cargo fmt`으로 정리한 뒤 아래 검사를 실행합니다.
3. 관련 파일만 스테이징하고 `git diff --cached`로 내용을 검토하세요. 화면 변경에는 가상 데이터로 만든 캡처와 재현 단계를 첨부하세요.

```powershell
pwsh -NoProfile -File scripts/check.ps1
git diff --cached --stat
pwsh -NoProfile -File scripts/check-public.ps1
```

[빌드 검사](scripts/check.ps1)는 문서 내부 링크와 JSON 예시, JavaScript 문법, Rust 형식과 Clippy 정적 분석, 단위 테스트, 릴리스 빌드와 Tauri 자체 검사를 실행합니다. [공개 전 검사](scripts/check-public.ps1)는 전체 이력이 있는 체크아웃에서 [Gitleaks](https://github.com/gitleaks/gitleaks/releases/tag/v8.30.1)를 내려받고 SHA-256을 대조합니다. Git 이력과 스테이징 영역을 로컬에서 검사합니다. 미추적 파일, 스테이징하지 않은 수정, 이미지나 오디오에 담긴 개인정보는 직접 검토하세요.

## 선택 사항 · 실제 서버로 처리 시간 측정

[통합 테스트](src/probe.rs)는 앱 설정을 읽지 않습니다. `TALKY_TEST_URL`과 `TALKY_PUBLIC_SAMPLE`에 테스트용 기본 주소와 공개 가능한 음성 파일 경로를 설정합니다. 인증이 필요한 경우 `TALKY_TEST_TOKEN`을 테스트 세션에만 주입하세요. 테스트가 사용하는 모델 ID는 `asr-hq`, `small`, `big`입니다.

```powershell
cargo test --release --locked probe::timed_public_sample -- --ignored --nocapture
```

**이 명령은 음성과 교정 요청을 실제 서버에 전송합니다.** 기본 검사와 GitHub Actions에서는 건너뜁니다. 테스트에서는 처리 시간을 확인하고 전사문이 비어 있지 않은지 검사합니다. 인식 정확도를 측정하려면 별도의 정답 문장과 비교해야 합니다.

## 릴리스 전 확인

`v<버전>` 태그를 푸시하면 네 플랫폼의 빌드와 `SHA256SUMS`, 그 서명(`SHA256SUMS.minisig`)이 GitHub Releases에 올라갑니다. 서명에는 저장소 시크릿 `UPDATE_SIGNING_KEY`([minisign](https://jedisct1.github.io/minisign/) 비밀 키)를 쓰며, 공개 키는 [update.rs](src/update.rs)에 있습니다. 이 키를 잃어버리면 이미 설치된 앱이 새 버전을 받지 못합니다. 설치된 앱은 파일 이름으로 새 버전을 찾으므로 `Talky_<버전>_<플랫폼>` 형식을 유지하세요. 태그 전에 `docs/releases/v<버전>.md`를 작성하세요. Cargo.toml과 tauri.conf.json의 버전, Cargo.lock 변경, [외부 고지](NOTICE.md)를 함께 확인하세요. 깨끗한 체크아웃에서 두 검사 스크립트를 실행하고 배포할 파일을 직접 선별합니다. 개발용 설정이나 개인 서버가 포함된 설치본을 공유하지 마세요.
