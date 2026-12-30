[Talky](../README.md) / 서비스 연결

# 전사와 교정 서비스 연결하기

**모델** 화면에서 **음성 모델**을 누르고 전사 서비스와 필요한 값을 입력합니다. 교정 서비스는 같은 화면의 **교정 모델**에서 고릅니다.

- 여러 전사 서비스를 연결해 두고 **음성 모델**에서 바꿀 수 있습니다. 처음 연결한 서비스는 바로 사용하고, 그다음부터는 직접 바꿀 때까지 기존 서비스를 씁니다.
- 교정 서비스도 설정한 것마다 따로 기억하므로 키를 다시 입력하지 않고 바꿀 수 있습니다. **설정 삭제**는 그 교정 설정과 키를 지웁니다.
- **평균**은 이 PC에 남은 기록에서 잰 값으로, 키를 놓은 뒤 교정이 끝날 때까지 걸린 시간입니다. 0.4.1까지 남긴 기록에는 서비스 이름이 없어 계산에서 빠집니다.
- **비교할 조합 추가**로 만든 조합은 같은 녹음을 각각의 서비스에 보냅니다. 5분 이하의 녹음만 쓸 수 있고, 서비스마다 요금이 나올 수 있습니다.

## 클라우드 서비스

| 전사 서비스 | 입력할 값 | 기본 모델 |
| --- | --- | --- |
| OpenAI | API 키 | `gpt-transcribe` |
| Groq | API 키 | `whisper-large-v3-turbo` |
| Together AI | API 키 | `openai/whisper-large-v3` |
| Mistral | API 키 | `voxtral-mini-transcribe-latest` |
| Deepgram | API 키 | `nova-3` |
| ElevenLabs | API 키 | `scribe_v3` |
| AssemblyAI | API 키 | `universal-3-6-pro` |
| Google Gemini | Google AI Studio에서 만든 API 키 | `gemini-transcribe-1` |
| Azure AI Speech | 리소스의 키와 엔드포인트 | 없음. 무료(F0) 요금제는 지원되지 않습니다. |
| NAVER CLOVA Speech | 장문 인식 도메인의 Invoke URL과 Secret Key | 없음 |
| 리턴제로 RTZR | Client ID와 Client Secret | `sommers` |

**이 서비스들은 실제 API 키로 전사에 성공한 것을 확인하지 않았습니다.** 요청 형식은 각 서비스의 문서를 보고 만들었고, 가짜 키를 보내면 인증 오류가 돌아오는 것까지 확인했습니다(CLOVA는 계정마다 주소가 달라 제외). 오류가 나면 [버그 신고](https://github.com/thsvkd/talky/issues/new?template=bug.yml)에 서비스 이름과 오류 문구를 알려 주세요.

- 클라우드 서비스에는 녹음이 끝난 뒤 한 번에 보냅니다. 녹음 중 미리보기는 나오지 않습니다.
- **단어장**의 용어는 전사 힌트로도 보냅니다. ElevenLabs는 추가 요금이 있어 보내지 않습니다. RTZR `sommers` 모델에는 한글 표기만 보냅니다.
- Deepgram에는 음성을 모델 개선에 쓰지 않도록 하는 옵션(`mip_opt_out`)을 함께 보냅니다. Deepgram의 요금 조건에 영향을 줄 수 있습니다.
- 키 칸을 비우고 저장하면 서비스와 주소가 같을 때 저장된 키를 유지합니다.
- 음성 모델로 연결한 서비스를 교정에도 쓰면 교정 키는 비워도 됩니다. 이 경우 음성 모델의 키를 바꾸면 교정 키도 함께 바뀝니다.

## 직접 입력한 서버

아래 주소와 모델 이름은 설명용입니다. 실제 서버가 반환하는 값으로 바꾸세요.

| 항목 | 입력할 값 |
| --- | --- |
| API 기본 주소 | 예를 들어 `https://example.org/v1`. 경로의 마지막 `/audio/transcriptions` 등은 앱이 붙입니다. |
| 모델 | 한국어 WAV 전사를 지원하는 모델의 정확한 ID |
| 교정 모델의 API 기본 주소 | 비우면 음성 모델에 직접 입력한 서버의 주소와 키를 씁니다. |
| 교정 모델의 기본 모델 | 채팅 요청을 받는 모델 ID |
| 교정 모델의 고급 모델 | 비우면 기본 모델을 사용합니다. 별도 ID는 해당 모드로 실제 요청해 확인하세요. |
| API 키 | 키 값만 입력합니다. 앱이 `Bearer`를 붙입니다. 저장할 때 비우면 기존 키를 제거합니다. |

원격 주소에는 HTTPS가 필요합니다. 같은 PC의 `localhost`, `127.0.0.1`, `[::1]`에서는 HTTP도 사용할 수 있습니다. 주소에 사용자 정보, 쿼리, 프래그먼트를 넣을 수 없습니다. 리디렉션을 따라가지 않으므로 최종 주소를 입력하세요.

아래 확인 절차는 직접 입력한 서버에 해당합니다.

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

**저장하고 연결 확인**은 이 목록에 전사 모델 ID가 있는지, 교정 모델의 **저장**은 기본 교정 모델 ID까지 있는지만 확인합니다. 목록을 제공하지 않는 서버에서는 실제 전사가 가능해도 확인에 실패할 수 있습니다.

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

응답의 `text`는 비어 있지 않은 문자열이어야 합니다. 앱은 무음 구간에 중간 결과를 미리 요청하므로 한 번 녹음해도 HTTP 요청을 여러 번 보낼 수 있습니다. 전송 오류, HTTP 429 또는 5xx 응답에는 한 번 재시도할 수 있습니다.

## 3. 교정 확인

**자연스럽게**를 선택하고 같은 문장을 말합니다. 한글을 포함해 여섯 글자 이상인 문장으로 시험하세요. **홈**에서 처리 상태와 원문을 확인합니다.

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
