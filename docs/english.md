[한국어](../README.md) / English

# Talky

Hold the hotkey (**F9**, or **right Option** on macOS), speak Korean, then release the key. Talky pastes the result into the original window if it still has focus. A floating waveform and two short sounds mark the start and end of recording.

![Talky with a sample Korean transcript](dictation.png)

Talky is a desktop client for Windows x64, macOS 14+ (Apple Silicon) and Linux x64/arm64, built with Rust and Tauri 2. Its interface is in Korean. Voice activity detection runs on your PC. **Bring an API key for a transcription service (OpenAI, Groq, Together AI, Mistral, Deepgram, ElevenLabs, AssemblyAI, Google Gemini, Azure AI Speech, NAVER CLOVA Speech or RTZR) or your own OpenAI-compatible server.** Correction by a chat model is optional. The hosted integrations follow each provider's documentation and have not been exercised with real keys. With your own server, audio may be sent during recording, even if you cancel later.

## Install

Download the file for your system from [Releases](https://github.com/thsvkd/talky/releases/latest): a zip for Windows, a dmg for macOS, a deb for Linux (Debian 12 / Ubuntu 22.04 or later). The [Korean README](../README.md) covers macOS permissions and the differences between Linux desktops. On any desktop, a custom shortcut running `talky --toggle` starts and stops recording.

## Build from source

Install Git, stable Rust, Node.js and the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/).

```bash
git clone https://github.com/thsvkd/talky.git
cd talky
rustup component add rustfmt clippy
sudo ./scripts/linux-deps.sh   # Linux only
./scripts/check.sh             # macOS and Linux
```

On Windows run `pwsh -NoProfile -File scripts/check.ps1` instead. The scripts download and check ONNX Runtime, run tests, build the app and run a hidden WebView smoke test.

## Connect and try it

On **모델** (models), click **음성 모델** to pick a transcription service and enter its key, then optionally add **교정 모델** (correction). **말해서 시험** records a test sentence and shows what each step does to it. For your own server, enter the base URL and model IDs; use HTTPS except for loopback, and **re-enter the key each time you save** or the next requests will omit authentication. Hosted services keep the saved key when the field is left blank.

| Endpoint relative to the base | Required behavior |
| --- | --- |
| `GET /models` | List the speech and default chat IDs in `data[].id` for the connection check. |
| `POST /audio/transcriptions` | Accept a multipart WAV with `language=ko` and return JSON with `text`. |
| `POST /chat/completions` | Accept `chat_template_kwargs` and return non-streaming `choices[0].message.content`. |

See the [example payloads](server.md). Start with **있는 그대로** (raw) in a text editor. Switch to **자연스럽게** (conservative editing) and compare the original and edited text in **홈** (home). The editor checks for changes to numbers, negation and speech level. It cannot recover tone already lost during transcription.

## Limits and privacy

- Microphone sessions stop at five minutes. Imported files are limited to 30 minutes.
- **설정** (settings) controls the hotkey, chime volume, clipboard behavior and retention. **녹음 중 컴퓨터 소리 끄기** mutes the computer before the microphone opens and until it closes, so that its sound does not reach the transcript. It is on by default. On macOS and Linux it also silences the start chime. **끝에 공백 넣기** adds a space after the inserted text (off by default). Ctrl (Command on macOS) with `+`, `-` or `0` changes the size of the main window. Turning off automatic paste still copies dictation from other apps to the clipboard.
- By default, Talky keeps text and audio for 30 days in `local.db` under `%LOCALAPPDATA%\Talky\desktop` (Windows), `~/Library/Application Support/Talky` (macOS) or `~/.local/share/talky` (Linux). Choose **새 기록 저장 → 저장 안 함** to stop saving new entries. Existing records and copies held by your server are separate.
- Stored content is encrypted under your user account: DPAPI on Windows; AES-256-GCM with a key in the Keychain or Secret Service on macOS and Linux, or in a `0600` key file next to the database when no keyring is available. Timestamps and row IDs remain readable. Avoid sharing logs, voice samples or credentials in issues.

[Security reporting](../SECURITY.md) · [Contributing](../CONTRIBUTING.md) · [MIT](../LICENSE) · [Third-party notices](../NOTICE.md)
