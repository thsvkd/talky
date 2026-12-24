[Talky](../README.md) / 서버 연결

# 서버가 Talky와 호환되는지 확인하기

Talky는 한 개의 기본 주소와 한 개의 인증 키를 사용합니다. 전사와 교정이 서로 다른 장비에서 실행된다면 한 주소에서 두 서비스로 요청을 전달하는 게이트웨이가 필요합니다. 모델을 다운로드하거나 서버를 시작하는 기능은 포함하지 않습니다.

## 처음 연결할 때

**설정 → 화면과 서버 → 전사 및 교정 서버**를 엽니다. 아래 주소와 모델 이름은 설명용입니다. 실제 서버가 반환하는 값으로 바꾸세요.

![같은 PC의 예시 서버와 두 모델 ID를 입력한 설정 화면](server.png)

| 항목 | 입력할 값 |
| --- | --- |
| API 기본 주소 | 예를 들어 `https://example.org/v1`. 경로의 마지막 `/audio/transcriptions` 등은 앱이 붙입니다. |
| 전사 모델 ID | 한국어 WAV 전사를 지원하는 모델의 정확한 ID |
| 기본 교정 모델 ID | 채팅 요청을 받는 모델 ID. 교정을 생략할 때도 설정 양식에는 값이 필요합니다. |
| 고급 교정 모델 ID | 비우면 기본 모델을 사용합니다. 별도 ID는 해당 모드로 실제 요청해 확인하세요. |
| API 키 | 키 값만 입력합니다. 앱이 `Bearer`를 붙입니다. 저장할 때 비우면 기존 키를 제거합니다. |

원격 주소에는 HTTPS가 필요합니다. 같은 PC의 `localhost`, `127.0.0.1`, `[::1]`에서는 HTTP도 사용할 수 있습니다. 주소에 사용자 정보, 쿼리, 프래그먼트를 넣을 수 없습니다. 리디렉션을 따라가지 않으므로 최종 주소를 입력하세요.

## 1. 모델 목록 확인

인증이 필요한 서버에서만 PowerShell 7의 `-Authentication Bearer -Token (Read-Host -AsSecureString)` 옵션을 HTTPS 요청에 추가하세요. 키를 명령 기록에 직접 남기지 마세요.

```powershell
$base = 'http://127.0.0.1:8000/v1'
(Invoke-RestMethod -Uri "$base/models").data | Select-Object -ExpandProperty id
```

`GET /models`에 대한 최소 응답 예시입니다.

```json
{"data":[{"id":"speech-ko"},{"id":"editor-small"}]}
```

**저장하고 확인**은 이 목록에 전사와 기본 교정 모델 ID가 모두 있는지만 확인합니다. 목록을 제공하지 않는 서버에서는 실제 전사가 가능해도 확인에 실패할 수 있습니다.

## 2. 전사 확인

**있는 그대로**를 선택하고 공개해도 되는 짧은 문장을 녹음하세요. 서버는 `POST /audio/transcriptions`에서 `multipart/form-data`를 받아야 합니다.

| 필드 | 값 |
| --- | --- |
| `file` | `input.wav`, `audio/wav`, 16 kHz 모노 16비트 PCM |
| `model` | 설정한 전사 모델 ID |
| `language` | `ko` |
| `response_format` | `json` |

```json
{"text":"내일 오후 세 시에 만나자."}
```

응답의 `text`는 비어 있지 않은 문자열이어야 합니다. 한 번 녹음해도 여러 HTTP 요청이 발생할 수 있습니다. 앱은 무음 구간을 활용해 중간 결과를 미리 요청합니다. 전송 오류, HTTP 429 또는 5xx 응답에는 한 번 재시도할 수 있습니다.

## 3. 교정 확인

**자연스럽게**를 선택하고 같은 문장을 말합니다. 한글을 포함해 여섯 글자 이상인 문장으로 시험하세요. **기록**에서 처리 상태와 원문을 확인합니다.

`POST /chat/completions`는 일반 JSON을 사용합니다. 서버는 `model`, `messages`, `temperature`, `max_tokens` 외에 `chat_template_kwargs`도 허용해야 합니다. 아래 요청은 실제 지시문을 줄인 예시입니다.

```json
{
  "model": "editor-small",
  "temperature": 0,
  "max_tokens": 128,
  "chat_template_kwargs": {"enable_thinking": false},
  "messages": [
    {"role":"system","content":"말투를 유지하고 문장부호를 정리하세요."},
    {"role":"user","content":"<transcript>내일 오후 세 시에 만나자</transcript>"}
  ]
}
```

```json
{"choices":[{"message":{"content":"내일 오후 세 시에 만나자."}}]}
```

토키는 응답을 한 번에 읽습니다. 스트리밍 이벤트만 반환하는 서버는 지원하지 않습니다. 연결은 되지만 결과가 다르다면 [문제 해결](troubleshooting.md)과 [요청 구현](../src/api.rs)을 확인하세요.
