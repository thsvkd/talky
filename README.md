# Talky · 토키

Windows용 한국어 받아쓰기 앱입니다. 단축키를 누른 채 말하면 녹음 중간에 전사를 시작하고, 키를 놓으면 문장을 마무리해 원래 입력창에 붙여넣습니다.

Rust와 Tauri 2로 만들었습니다. 음성 구간 감지는 PC에서 실행합니다. 전사와 언어 모델 교정에는 사용자가 지정하는 OpenAI 호환 서버가 필요합니다. 서버와 모델 가중치는 포함하지 않습니다.

## Windows x64에서 빌드

[Visual Studio C++ 빌드 도구와 WebView2](https://v2.tauri.app/start/prerequisites/), [Rust MSVC stable](https://rustup.rs/), Node.js, PowerShell 7이 필요합니다. 저장소 루트에서 실행하세요.

```powershell
rustup component add rustfmt clippy
pwsh -File scripts/check.ps1
.\target\release\talky.exe
```

최초 실행 시 검사 스크립트가 ONNX Runtime 1.32.0을 내려받아 SHA-256을 확인하고 필요한 DLL을 실행 파일 옆에 둡니다. JS 문법, Rust 형식과 정적 분석, 단위 테스트, 릴리스 빌드, 숨겨진 창에서의 자체 검사까지 수행합니다. 실행 파일만 옮기면 DLL을 찾지 못합니다.

## 첫 연결

1. 서버 설정에서 API 기본 주소(예: `https://example.org/v1`), 전사 모델 ID, 기본 교정 모델 ID를 입력합니다. 고급 모델을 생략하면 기본 모델을 사용합니다. 원격 서버에는 HTTPS를 사용하고, 같은 PC의 루프백 주소에는 HTTP도 허용합니다.
2. 인증이 필요하면 API 키를 입력합니다. 설정을 다시 저장할 때 키를 비우면 인증 없이 연결합니다. 연결 확인은 `GET /models` 응답의 `data[].id`에서 전사 모델과 기본 교정 모델을 찾습니다.
3. 새 프로필의 기본 키는 **F9**입니다. 설정에서 단축키, 길게 누르기와 연속 녹음, 녹음 효과음과 볼륨, 자동 붙여넣기를 조절할 수 있습니다.
4. ‘자연스럽게’ 모드는 말투와 숫자 등을 검사해 과도한 교정을 걸러냅니다. ‘있는 그대로’는 교정을 생략합니다. 기록에서 원문과 결과를 비교할 수 있습니다.

| 요청 | 데이터 |
| --- | --- |
| `POST /audio/transcriptions` | multipart WAV, model, language=ko, response_format=json. 응답의 text 사용 |
| `POST /chat/completions` | 교정 지시, 용어, 전사문. 응답의 choices[0].message.content 사용 |

## 녹음 효과음

마이크가 열리면 상승음, 정상적으로 녹음을 끝내면 마이크가 닫힌 뒤 하강음이 울립니다. 취소하거나 파일을 전사할 때는 종료음이 울리지 않습니다. 설정의 효과음 볼륨은 두 소리에 함께 적용됩니다. 기본값은 50%이며 0%에서는 음소거됩니다. 대기 중 슬라이더를 변경하면 종료음이 한 번 재생됩니다. Windows 시스템 음량과 녹음 감도에는 영향을 주지 않습니다.

## 데이터와 보관

녹음 중에도 음성 조각이 전송될 수 있습니다. 취소해도 이미 보낸 데이터는 회수되지 않습니다. 서버가 같은 PC에 있지 않으면 음성은 장치 밖으로 나갑니다.

공개 소스 빌드는 `%LOCALAPPDATA%\Talky\desktop\local.db`에 설정, 서버 인증 정보, 전사 내용과 녹음을 Windows 계정 단위로 암호화해 저장합니다. 기본값은 텍스트와 녹음 30일입니다. 저장 안 함, 텍스트만, 사용자 지정 기간, 무제한 보관을 지원합니다. [보안 안내](SECURITY.md)를 참고하세요.

## 개발과 라이선스

[기여 방법](CONTRIBUTING.md) · [MIT 라이선스](LICENSE) · [외부 구성 요소](NOTICE.md)

GitHub용 Windows 검사와 주간 의존성 업데이트 설정은 `.github/`에 있습니다. 외부 전사 서버를 호출하는 선택 테스트는 기본 검사에서 제외합니다.
