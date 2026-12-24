<div align="center">
  <img src="web/talky.svg" width="64" alt="">
  <h1>Talky · 토키</h1>
  <p>Windows에서 단축키로 시작하는 한국어 받아쓰기</p>
  <p><a href="docs/english.md">English</a> · <a href="docs/guide.md">사용법</a> · <a href="docs/server.md">서버 연결</a> · <a href="docs/troubleshooting.md">문제 해결</a> · <a href="CONTRIBUTING.md">기여하기</a></p>
</div>

메모장이나 채팅창에 커서를 두고 <kbd>F9</kbd>를 누른 채 말하세요. 키를 놓으면 토키가 받아쓴 문장을 원래 입력창에 붙여넣습니다. 녹음 중에는 작은 창에 파형이 표시됩니다.

![Talky의 받아쓰기 화면. 기본 마이크와 자연스럽게 모드를 선택한 예시](docs/dictation.png)

> [!IMPORTANT]
> **Windows x64용 소스 배포판입니다.** 전사와 교정에 사용할 OpenAI 호환 서버를 직접 준비해야 합니다. 음성 구간은 PC에서 감지하고, 녹음 도중에도 지정한 서버로 음성을 보냅니다. [전송 및 보관 범위](docs/privacy.md)를 먼저 확인하세요.

## 말투를 얼마나 다듬을지 선택하세요

“했잖아? 넣어보자”라고 말했는데 교정 모델이 “했잖아요. 넣어보겠습니다.”로 바꿨다면, **자연스럽게** 모드는 그 수정을 거절합니다. 이 예시는 [회귀 테스트](src/api.rs)로 확인합니다. 전사 단계에서 이미 바뀐 말투까지 복원하지는 못합니다.

| 하고 싶은 일 | 선택할 모드 |
| --- | --- |
| 전사 서버가 반환한 문장을 그대로 확인하기 | 있는 그대로 |
| 교정 모델을 호출하지 않고 용어와 치환 규칙 적용하기 | 빠른 입력 |
| 숫자, 부정 표현, 어미가 달라지는지 검사하며 교정하기 | 자연스럽게 |
| 기술 메모를 쓰거나 말한 내용을 목록으로 정리하기 | 개발 메모 · 목록 정리 |

## 첫 받아쓰기

### 1. 빌드

[Visual Studio C++ 빌드 도구와 WebView2](https://v2.tauri.app/start/prerequisites/), [Rust stable MSVC](https://rustup.rs/), [Node.js](https://nodejs.org/en/download), [PowerShell 7](https://learn.microsoft.com/powershell/scripting/install/installing-powershell-on-windows), Git을 준비하세요. PowerShell에서 실행합니다.

```powershell
git clone https://github.com/thsvkd/talky.git
cd talky
rustup component add rustfmt clippy
pwsh -NoProfile -File scripts/check.ps1
.\target\release\talky.exe
```

처음 빌드할 때 Rust 의존성과 ONNX Runtime을 내려받습니다. 마지막에 `OK Tauri main + overlay, Pretendard, IPC, VAD`가 표시되면 자체 검사를 통과한 것입니다. 실행 파일 옆의 DLL 두 개도 필요합니다.

### 2. 서버 연결

처음 실행하면 **API 기본 주소**, **전사 모델 ID**, **기본 교정 모델 ID**를 입력하세요. 인증이 필요하면 API 키도 입력합니다. 세 API가 같은 기본 주소 아래에 있어야 합니다. [설정 화면과 요청 예시](docs/server.md)에서 서버가 맞는지 확인하세요.

### 3. 메모장에서 확인

1. 토키에서 **있는 그대로**를 선택합니다.
2. 메모장에 커서를 두고 <kbd>F9</kbd>를 누른 채 “내일 세 시에 다시 이야기하자”라고 말합니다.
3. 키를 놓고 문장이 들어오는지 확인합니다. **자연스럽게**로 바꿔 반복한 뒤 **기록**에서 전사 원문과 최종 결과를 비교합니다.

아무 글자도 입력되지 않으면 [녹음·전사·붙여넣기 중 어디서 멈췄는지 확인하세요](docs/troubleshooting.md).

## 알아두면 좋은 제한

- 마이크 녹음은 한 번에 **5분**, 파일은 **30분**까지 지원합니다.
- 기본값은 **텍스트와 녹음 30일 보관**입니다. 설정에서 저장 안 함, 텍스트만, 기간 지정, 무제한을 선택할 수 있습니다.
- 녹음 도중 전사를 시작할 수 있습니다. 키를 놓은 뒤에도 남은 음성을 전사하고 교정하는 데 시간이 걸릴 수 있습니다.
- 다른 창으로 이동하면 자동 붙여넣기를 건너뛰고 결과를 클립보드에 남깁니다.

## 더 알아보기

[단축키·사전·재전사](docs/guide.md) · [데이터 흐름](docs/privacy.md) · [코드 구조와 테스트](CONTRIBUTING.md) · [보안 제보](SECURITY.md) · [Windows 검사](https://github.com/thsvkd/talky/actions/workflows/windows.yml)

Talky 자체 코드는 [MIT](LICENSE)로 배포합니다. 글꼴, 아이콘, 음성 감지 모델 등의 조건은 [외부 구성 요소](NOTICE.md)를 참고하세요.
