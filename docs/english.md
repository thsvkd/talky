[한국어](../README.md) / English

# Talky for Windows

Hold **F9**, speak Korean, then release the key. Talky pastes the result into the original window if it still has focus. A floating waveform and two short sounds mark the start and end of recording.

![Talky with a sample Korean transcript](dictation.png)

Talky is a Windows x64 desktop client built with Rust and Tauri 2. Its interface is in Korean. Voice activity detection runs on your PC. **You supply the transcription and chat models through one OpenAI-compatible API base URL.** Audio may be sent during recording, even if you cancel later.

## Build from source

Install Git, [Windows C++ build tools and WebView2](https://v2.tauri.app/start/prerequisites/), [stable Rust for MSVC](https://rustup.rs/), Node.js and PowerShell 7.

```powershell
git clone https://github.com/thsvkd/talky.git
cd talky
rustup component add rustfmt clippy
pwsh -NoProfile -File scripts/check.ps1
.\target\release\talky.exe
```

The script downloads and checks ONNX Runtime, runs tests, builds the app and runs a hidden WebView smoke test. Keep both ONNX DLLs beside the executable.

## Connect and try it

Enter the base URL, speech model ID, default chat model ID and optional API key. Use HTTPS except for loopback. The optional second chat model defaults to the first. **Re-enter the key each time you save** or the next requests will omit authentication.

| Endpoint relative to the base | Required behavior |
| --- | --- |
| `GET /models` | List the speech and default chat IDs in `data[].id` for the connection check. |
| `POST /audio/transcriptions` | Accept a multipart WAV with `language=ko` and return JSON with `text`. |
| `POST /chat/completions` | Accept `chat_template_kwargs` and return non-streaming `choices[0].message.content`. |

See the [example payloads](server.md). Start with **있는 그대로** (raw) in Notepad. Switch to **자연스럽게** (conservative editing) and compare the original and edited text in **기록** (history). The editor checks for changes to numbers, negation and speech level. It cannot recover tone already lost during transcription.

## Limits and privacy

- Microphone sessions stop at five minutes. Imported files are limited to 30 minutes.
- **설정** (settings) controls the hotkey, chime volume, clipboard behavior and retention. Turning off automatic paste still copies dictation from other apps to the clipboard.
- By default, Talky keeps text and audio for 30 days in `%LOCALAPPDATA%\Talky\desktop\local.db`. Choose **새 기록 저장 → 저장 안 함** to stop saving new entries. Existing records and copies held by your server are separate.
- Windows DPAPI protects stored content under your user account. Timestamps and row IDs remain readable. Avoid sharing logs, voice samples or credentials in issues.

[Security reporting](../SECURITY.md) · [Contributing](../CONTRIBUTING.md) · [MIT](../LICENSE) · [Third-party notices](../NOTICE.md)
