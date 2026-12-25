# 외부 구성 요소

Talky의 자체 코드는 [MIT](LICENSE)로 배포합니다. 아래 구성 요소는 원저작자의 조건을 따릅니다.

| 구성 요소 | 출처와 라이선스 |
| --- | --- |
| Patter 참고 코드 | [Fiber MIT 고지](licenses/Fiber-MIT.txt) |
| 음성 구간 감지 모델 | [Silero VAD 원본](https://github.com/snakers4/silero-vad/tree/446da2ad95fc90d67a3b12e12ea3f5410b9b3ec4) · [MIT](assets/LICENSE-Silero) |
| 글꼴 | [Pretendard 1.3.9](https://github.com/orioncactus/pretendard/releases/tag/v1.3.9) · [SIL OFL 1.1](web/fonts/LICENSE.txt) |
| 아이콘 | [Lucide](https://lucide.dev/) · [라이선스](assets/LICENSE-Lucide.txt) |
| 실행 시 필요한 라이브러리 | [Microsoft ONNX Runtime 1.32.0](https://github.com/microsoft/onnxruntime/releases/tag/v1.32.0) · 검사 스크립트가 원본 라이선스와 제3자 고지를 추출하며, 배포 파일에 함께 담습니다. |

녹음 시작음 `assets/ready.wav`는 Talky용으로 OpenAI Sound에서 생성해 길이와 음량을 조정했습니다. 종료음 `assets/finish.wav`는 시작음의 일부를 역재생하고 감쇠를 적용한 버전입니다.

소스에는 ONNX Runtime이 포함되지 않습니다. 바이너리 재배포 시 위 고지와 Cargo.lock에 고정된 의존성의 라이선스 및 고지를 함께 검토하세요.
