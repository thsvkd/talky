<div align="center">
  <img src="web/talky.svg" width="64" alt="">
  <h1>Talky · 토키</h1>
  <p>Windows, macOS, Linux에서 단축키로 시작하는 한국어 받아쓰기</p>
  <p><a href="docs/english.md">English</a> · <a href="docs/guide.md">사용법</a> · <a href="docs/server.md">서비스 연결</a> · <a href="docs/troubleshooting.md">문제 해결</a> · <a href="CONTRIBUTING.md">기여하기</a></p>
</div>

메모장이나 채팅창에 커서를 두고 단축키(기본 <kbd>F9</kbd>, macOS는 오른쪽 <kbd>Option</kbd>)를 누른 채 말하세요. 키를 놓으면 토키가 받아쓴 문장을 원래 입력창에 붙여넣습니다. 녹음 중에는 작은 창에 파형이 표시됩니다.

![Talky의 홈 화면. 왼쪽 목록에서 고른 받아쓰기 결과를 오른쪽에 표시한 예시](docs/dictation.png)

> [!IMPORTANT]
> **지원 환경은 Windows x64, macOS 14 이상(Apple Silicon), Linux x64와 arm64입니다.** 전사 서비스의 API 키 또는 OpenAI 호환 서버가 필요합니다. 음성 구간은 PC에서 감지하고, 녹음한 음성은 선택한 서비스로 보냅니다. 직접 입력한 서버에는 녹음 도중에도 보냅니다. [전송 및 보관 범위](docs/privacy.md)를 먼저 확인하세요.

## 말투를 얼마나 다듬을지 선택하세요

“했잖아? 넣어보자”라고 말했는데 교정 모델이 “했잖아요. 넣어보겠습니다.”로 바꿨다면, **자연스럽게** 모드는 그 수정을 거절합니다. 이 예시는 [회귀 테스트](src/api.rs)로 확인합니다. 전사 단계에서 이미 바뀐 말투까지 복원하지는 못합니다.

| 하고 싶은 일 | 선택할 모드 |
| --- | --- |
| 전사 서버가 반환한 문장을 그대로 확인하기 | 있는 그대로 |
| 교정 모델을 호출하지 않고 용어와 치환 규칙 적용하기 | 빠른 입력 |
| 숫자, 부정 표현, 어미가 달라지는지 검사하며 교정하기 | 자연스럽게 |
| 기술 메모를 쓰거나 말한 내용을 목록으로 정리하기 | 개발 메모 · 목록 정리 |

## 첫 받아쓰기

### 1. 설치

[Releases](https://github.com/thsvkd/talky/releases/latest)에서 운영체제에 맞는 파일을 내려받으세요. `SHA256SUMS`로 파일이 온전한지 확인할 수 있습니다.

| 운영체제 | 파일 | 설치 |
| --- | --- | --- |
| Windows x64 | `Talky_<버전>_windows_x64.zip` | 압축을 풀고 `talky.exe`를 실행합니다. [WebView2](https://v2.tauri.app/start/prerequisites/)가 필요합니다. |
| macOS 14 이상, Apple Silicon | `Talky_<버전>_aarch64.dmg` | `Talky.app`을 응용 프로그램 폴더로 옮깁니다. |
| Linux x64 | `Talky_<버전>_amd64.deb` | `sudo apt install ./Talky_<버전>_amd64.deb` |
| Linux arm64 (Raspberry Pi 64비트 등) | `Talky_<버전>_arm64.deb` | `sudo apt install ./Talky_<버전>_arm64.deb` |

Linux 패키지는 Debian 12, Ubuntu 22.04 이상을 대상으로 합니다. 설치한 뒤에는 **설정 → 업데이트**에서 [새 버전으로 바꿀 수 있습니다](docs/guide.md#새-버전으로-업데이트하기).

#### macOS에서 처음 열 때

배포 파일은 Apple 공증을 받지 않았습니다. 처음 실행이 차단되면 **시스템 설정 → 개인정보 보호 및 보안**에서 **그래도 열기**를 선택하세요. 이어서 두 가지 권한을 허용합니다.

- **마이크**: 처음 녹음할 때 요청합니다.
- **손쉬운 사용**: 전역 단축키와 자동 붙여넣기에 필요합니다. 허용하면 몇 초 안에 단축키가 연결됩니다.

새 버전으로 바꾼 뒤에 단축키가 동작하지 않으면 손쉬운 사용 목록에서 Talky를 지우고 다시 추가하세요.

#### Linux 데스크톱별 차이

| 환경 | 전역 단축키 | 자동 붙여넣기 |
| --- | --- | --- |
| X11 | 바로 동작합니다. | 바로 동작합니다. |
| Wayland, `input` 그룹에 속한 사용자 (Raspberry Pi OS의 기본 사용자) | 바로 동작합니다. 누른 키는 현재 앱에도 전달됩니다. | labwc 등 wlroots 계열에서는 `wtype`로 붙여넣습니다. |
| Wayland, labwc (Raspberry Pi OS) | 위와 같습니다. | 녹음 창이 떠 있는 동안 입력창의 초점이 잠시 풀렸다가, 붙여넣기 직전에 돌아옵니다. |
| Wayland, GNOME·KDE | 데스크톱이 단축키 사용을 묻습니다. 지원하지 않는 버전에서는 아래 명령을 사용하세요. | 처음 붙여넣을 때 원격 입력 허용을 묻습니다. |

어느 환경에서든 데스크톱 설정의 사용자 단축키에 `talky --toggle`을 등록하면 한 번 눌러 녹음을 시작하고 다시 눌러 끝낼 수 있습니다. 실행 중인 Talky가 있어야 합니다.

#### 소스에서 빌드

Git, [Rust stable](https://rustup.rs/), Node.js를 준비하고 [Tauri 사전 준비](https://v2.tauri.app/start/prerequisites/)를 따르세요.

```bash
git clone https://github.com/thsvkd/talky.git
cd talky
rustup component add rustfmt clippy
sudo ./scripts/linux-deps.sh   # Linux에서만
./scripts/check.sh             # macOS, Linux
```

Windows에서는 PowerShell 7에서 `pwsh -NoProfile -File scripts/check.ps1`을 실행합니다. 처음 빌드할 때 Rust 의존성과 ONNX Runtime을 내려받습니다. 마지막에 `OK Tauri main + overlay, Pretendard, IPC, VAD`가 표시되면 자체 검사를 통과한 것입니다. 설치 파일까지 만들려면 [Tauri CLI](https://v2.tauri.app/reference/cli/)를 설치하고 `./scripts/check.sh bundle`을 실행합니다.

### 2. 서비스 연결

처음 실행하면 **모델** 화면이 열립니다. 말소리가 글자가 되기까지의 단계를 그림으로 보여 주며, 각 단계를 누르면 설정이 열립니다. **음성 모델**에서 전사 서비스를 고르고 API 키를 입력하세요. 교정이 필요하면 선 위의 **+ 교정 모델**을 누릅니다. 연결한 뒤에는 **말해서 시험**으로 단계마다 문장이 어떻게 바뀌는지 바로 확인할 수 있습니다.

| 단계 | 고를 수 있는 서비스 |
| --- | --- |
| 전사 | OpenAI, Groq, Together AI, Mistral, Deepgram, ElevenLabs, AssemblyAI, Google Gemini, Azure AI Speech, NAVER CLOVA Speech, 리턴제로 RTZR, 직접 입력(OpenAI 호환) |
| 교정 | OpenAI, Groq, Together AI, Mistral, Google Gemini, 직접 입력(OpenAI 호환) |

서비스별로 입력할 값과 확인 범위는 [서비스 연결](docs/server.md)에 있습니다.

### 3. 입력창에서 확인

1. **모델** 화면에서 교정 모델과 자동 치환을 끕니다. 기본 단축키는 Windows와 Linux에서 <kbd>F9</kbd>, macOS에서 오른쪽 <kbd>Option</kbd>입니다.
2. 텍스트 편집기에 커서를 두고 단축키를 누른 채 “내일 세 시에 다시 이야기하자”라고 말합니다.
3. 키를 놓고 문장이 들어오는지 확인합니다. 교정 모델을 다시 켜고 반복한 뒤 **홈**에서 전사 원문과 최종 결과를 비교합니다.

아무 글자도 입력되지 않으면 [녹음·전사·붙여넣기 중 어디서 멈췄는지 확인하세요](docs/troubleshooting.md).

## 알아두면 좋은 제한

- 마이크 녹음은 한 번에 **5분**, 파일은 **30분**까지 지원합니다.
- 기본값은 **텍스트와 녹음 30일 보관**입니다. 설정에서 저장 안 함, 텍스트만, 기간 지정, 무제한을 선택할 수 있습니다.
- 직접 입력한 서버에는 녹음 도중 전사를 시작합니다. 다른 서비스에는 녹음이 끝난 뒤 한 번에 보냅니다. 키를 놓은 뒤에도 남은 음성을 전사하고 교정하는 데 시간이 걸릴 수 있습니다.
- 다른 창으로 이동하면 자동 붙여넣기를 건너뛰고 결과를 클립보드에 남깁니다. Linux Wayland는 앱이 현재 창을 알 수 없으므로, 붙여넣는 시점에 초점이 있는 창에 입력합니다. 앱별 모드도 Wayland에서는 적용되지 않습니다.

## 더 알아보기

[단축키·사전·재전사](docs/guide.md) · [데이터 흐름](docs/privacy.md) · [코드 구조와 테스트](CONTRIBUTING.md) · [보안 제보](SECURITY.md) · [빌드 검사](https://github.com/thsvkd/talky/actions/workflows/build.yml)

Talky 자체 코드는 [MIT](LICENSE)로 배포합니다. 글꼴, 아이콘, 음성 감지 모델 등의 조건은 [외부 구성 요소](NOTICE.md)를 참고하세요.
