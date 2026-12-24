# 기여하기

1. 변경하려는 동작을 재현하고 기대 결과를 적습니다. 한국어 문장 예시는 가상의 문장을 사용하세요.
2. Rust 코드는 `cargo fmt`으로 정리하고 관련 회귀 테스트를 추가합니다. 화면은 `web/`, 녹음과 전사는 `src/pipeline.rs`, 서버 설정은 `src/server.rs`에서 관리합니다.
3. Windows에서 `pwsh -File scripts/check.ps1`을 실행합니다. 이 검사는 메모리 DB와 별도 WebView 프로필을 사용하며 실제 전사 요청을 보내지 않습니다.
4. 녹음 흐름을 바꿨다면 테스트 계정에서 단축키 누르기와 떼기, 취소, 시작음 끄기, 네트워크 실패, 말투 보존, 붙여넣기를 확인하고 결과를 적습니다.
5. `git diff --cached --check`와 변경 목록을 검토하세요. 개인 데이터, 설치 파일, 빌드 산출물은 커밋하지 않습니다.

의존성 변경 시 Cargo.lock과 라이선스를 함께 검토합니다. ONNX Runtime을 바꿀 때는 공식 릴리스의 체크섬과 DLL 로딩을 확인합니다. 버전 태그를 붙이기 전에 Cargo.toml과 tauri.conf.json의 버전을 맞추고 깨끗한 체크아웃에서 다시 검사합니다.

## 공개 전 검사

```powershell
git status --short --branch
git diff --cached --stat
pwsh -NoProfile -File scripts/check-public.ps1
```

전체 이력이 있는 Windows x64 체크아웃에서 실행하세요. 검사 스크립트는 [Gitleaks 8.30.1](https://github.com/gitleaks/gitleaks/releases/tag/v8.30.1)의 공식 압축 파일을 처음 한 번 내려받아 SHA-256을 검증하고 Git 이력과 스테이징 영역을 로컬에서 검사합니다. 녹음과 DB 등은 파일 이름도 확인합니다. 커밋 전에는 이미지와 오디오, 문서에 개인정보가 없는지 직접 검토하세요. 미추적 파일과 스테이징하지 않은 수정 사항은 검사 대상에 포함되지 않습니다.

공개 소스는 Git이 추적하는 파일만 기준으로 합니다. 개인 설정을 포함한 설치 파일이나 로컬 작업 폴더 전체를 공유하지 마세요.
