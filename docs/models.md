# Models, voice and latency

## On-device Assist

[Local Assist](local-assist.md) has no API setup. The launcher-only `local_voice_status` command checks readiness without requesting access and keeps the button disabled on unavailable devices. Startup checks the requirements again. In the packaged Mac app, **Start local voice** requests microphone and speech permissions. The [speech bridge](../apps/desktop/src-tauri/src/voice/LocalSpeech.swift) checks [on-device support](https://developer.apple.com/documentation/speech/sfspeechrecognizer/supportsondevicerecognition) and [requires local recognition](https://developer.apple.com/documentation/speech/sfspeechrecognitionrequest/requiresondevicerecognition). Unsupported configurations stop. Final English commands pass through the same restricted native parser as typed Assist. Partial transcripts cannot act. This is a command recognizer with an energy detector. A physical microphone and end-to-end correction still need qualification.

## Interruption and frame freshness

The local segmenter and Live timeline share an energy detector. It adapts to stable, moderate background noise and preserves a conservative onset after quiet. Partial transcripts never authorize a change. The detector still needs real microphone, echo and noise evaluation.

Live associates fresh captures with a speech generation. The local host compares a small pre-encode luminance grid with the last delivered frame, rechecks window ownership and media access before transmission and drops superseded frames. A guide rectangle requires unambiguous recent frame evidence. A local pointer sample at most 100 ms old can label a matching mark. This check does not send pointer coordinates in the Live stream. It does not establish what the speaker meant.

## Live setup

The [source-linked comparison](model-selection.md) explains why Gemini Live is the first hosted candidate. Chat Completions streaming and OpenAI Realtime use different protocols. A chat root, credential or model ID cannot establish access to a Live route.

1. Use the **packaged macOS 14+** development app. Build it with `npm run test:desktop` and `sh scripts/package-mac.sh` under a current macOS SDK. Only a bundle with the microphone purpose string can start the microphone. The app has no microphone prompt at boot.
2. Supply `SKY_LIVE_URL` (a trusted complete secure WebSocket route for Gemini BidiGenerateContent), `SKY_LIVE_KEY` and `SKY_LIVE_MODEL` (candidate `gemini-4-live`) through a private environment when launching the bundle executable. The adapter uses a separate API-key header. URLs containing secrets or query strings are rejected. Verify header compatibility with your route. Do not reuse a chat key at another host.
3. Choose a disposable window. Review microphone and selected-window disclosure, then confirm Live. The app requests microphone permission at use. Allow screen capture only if appropriate. End with the visible control or global double Escape when available. The experiment limits each run to 110 seconds after microphone startup. It does not auto-resume.
4. Check that the indicator closes, that the selected window was the only image source and that the provider did not receive further media. Account retention and billing are independent of local cleanup. Test permission revocation and a moved window before using any personal data.

For typed guidance configure a trusted chat-completions root and model in Settings or use `SKY_LLM_BASE`, `SKY_LLM_MODEL` and optional `SKY_LLM_KEY`. The planner requests streaming, accepts ordinary JSON from compatible servers, and never silently retries a rejected request. Read-only hints can use accessibility controls or an attached static image. App launches and practice work without inference.

The remainder describes qualification goals. Local ASR, speech synthesis, speech-driven edits, speaker echo cancellation and OpenAI Realtime are not shipped here.

## Responses planner

In the packaged app select **Settings → Planner protocol → OpenAI Responses**. Enter the provider's trusted versioned API root, exact model ID and service key. You can also supply the complete Responses endpoint. The app checks HTTPS or local loopback, rejects embedded credentials, refuses redirects, and never forwards a stored key to a new origin. When configuring an unrelated service, disconnect first. No remote endpoint or keys ship with the application.

For a private development process set `SKY_LLM_PROTOCOL=responses` plus `SKY_LLM_BASE`, `SKY_LLM_MODEL` and `SKY_LLM_KEY`. Existing Chat Completions setups keep the default `chat` mode. A Responses credential stays with the selected service. It does not authenticate to a different vendor's Realtime or Live API.

The [Kie Terra](https://docs.kie.ai/market/chat/gpt-6-1-terra.md) and [Kie Sol](https://docs.kie.ai/market/chat/gpt-6-sol.md) routes tested with `gpt-6-1-terra` and `gpt-6-sol` consumed role-tagged input, including prior assistant text and an optional JPEG. The client requests low reasoning effort for GPT-6 models. A completed, validated, read-only proposal can be previewed during streaming. The host requires a successful matching final response, rejects incomplete replies and hosted tool calls, and applies the same local action policy as the Chat Completions adapter. The model's role is to describe or propose a step. Keys and API roots stay out of the prompt.

This is a turn-based connection with streaming output. It sends neither a live microphone feed nor continuously changing video. Use [the benchmark protocol](benchmarks.md#b08--responses-planner) for comparable results.

## Voice readiness for the compact experience

0.7 should use the same native request entry point for typed text and final speech whenever a local recognizer is already available. The first test Mac lacked the US English asset. Keep typing immediately available and retain an interrupted draft. An explicit user choice is required before any hosted audio path starts.

For 0.9, test the OS recognizer and a redistributable offline recognizer against identical synthetic and consented recordings on clean hardware. Include missing assets, quiet corrections after loud speech, CPU load, cold start, installation size and language coverage. Select one tested default per platform. Use the [matched comparison](model-selection.md) for optional hosted routes. M4 packages the qualified assets with recovery and license information.

## Proposed local package

| Job | Candidate | Qualification test |
|---|---|---|
| Recognize speech onset | [Silero VAD](https://github.com/snakers4/silero-vad) | Time to pause dispatch, false pauses during music, speaker echo and background speech |
| English transcription | [Moonshine Streaming](https://github.com/moonshine-ai/moonshine) | Short commands, corrections, app names and partial transcript stability |
| Multilingual transcription | [Qwen3-ASR 0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) | Mandarin and English code switching, names, dates, numbers and accents |
| Planning and visual interpretation | Quantized [Qwen3.5 4B](https://huggingface.co/Qwen/Qwen3.5-4B) | Tool selection, screen reading, target ambiguity, inference memory under app load |
| Canvas grounding | Optional [Dexter-1 0.8B](https://huggingface.co/SteelmanLabs/Dexter-1-0.8B) evaluation | Small bounded pointer tasks against a deterministic visual fixture |
| Spoken feedback | OS speech or optional [Kokoro](https://huggingface.co/hexgrad/Kokoro-82M) | Time to first audible syllable, stop latency, voice license and intelligibility |

Each candidate must pass on both target systems before inclusion. Local inference may use ONNX Runtime, a compatible llama.cpp build, MLX on Apple Silicon or another native backend. Capability-test the exact model format, image encoder and quantization. The runtime and weights are separate dependencies with independent licenses.

For optional hosted planning evaluate a published text and image model such as [GPT-6.1 Terra](https://developers.openai.com/api/docs/models/gpt-6.1-terra). Its documented input boundary differs from the continuous audio/video experience described in [Meet Skydive](https://openai.com/index/meet-skydive/). A realtime conversation model may delegate planning. It cannot bypass the host's interruption, target or permission checks.

## A turn from microphone to action

1. User presses the talk shortcut. Start audio only after a local grant. Show a live microphone indicator. Keep text input available throughout.
2. Run echo cancellation and onset detection locally. On new speech during execution, pause the dispatcher immediately. Stop synthetic speech. Mark the old instruction stale and block future side effects before waiting for words.
3. Timestamp audio chunks and selection changes on the same monotonic clock. Maintain a short, volatile pre-roll buffer. Drop it when the session ends. Never log PCM by default.
4. Partial text can warm a planner, resolve a candidate control or preview a mark. If the transcript changes, discard any speculative target attached to the obsolete phrase.
5. On push-to-talk release or a stable endpoint, distinguish a question, a correction, a direct command and an explicit stop. A pause is not consent. Resolve competing targets visually.
6. Choose a deterministic operation if the request and current app make it unambiguous. Otherwise supply filtered state to the chosen planner. Return only structured proposals.
7. Revalidate scope, target and instruction at the moment of dispatch. Read back the result. Provide short visual feedback. Speak only if requested or needed for accessibility.

A silence detector can confuse the user's hesitation with the end of an instruction. Retain a reversible preview during uncertainty. Support a keyboard stop and visible stop regardless of voice quality. Test ambient speech separately from actual commands.

## Local versus remote execution

- **Local** keeps tasks, audio, images and memory on device. Make the symbol, typed entry and supported local launches available before model initialization. Keep Practice optional. If a dependency is absent, show the features available and the size of the optional download.
- **Hybrid** transcribes locally and shares a scoped, redacted app description, plus an image crop only where necessary. Show the recipient and data categories before activation.
- **Voice service** separately discloses outbound audio, transcript and synthesis text. A user can connect speech without connecting a remote planner and vice versa.

Provider settings belong under Advanced. Let the user select an API root and model per capability, then run a synthetic health test. The API root is confidential configuration. Show a friendly private alias in logs and diagnostics. Require explicit user action to reveal or change the root. Never send credentials to a different host on redirect. Credentials belong in Keychain or Windows Credential Manager. No key, root, transcript or user-specific provider alias in project files, support bundles, analytics or crash reports.

The chat-completions probe uses a user-selected root and the provider's model ID. A production adapter needs capability discovery for image support, structured responses, interruption, streaming, context limits, cost reporting and tool-call semantics. Test unavailable providers, malformed payloads, 429s, timeouts and interrupted streams. Only retry read-only inference with a bounded budget. Verify the outcome of an interrupted mutation before replanning.

## Download and recovery contract

A versioned model manifest should list package name, immutable digest, bytes, model revision, license, compatible backend, supported languages, minimum tested hardware and fallback. Verify manifests and files before activating them. Download to a staging directory with resumable chunks. Preserve the previous working set until the new package passes a local known-answer check. Expose cache size and uninstall controls.

Test the entire working set with a second app open. Record memory pressure, time to first useful command, p95 voice delay, steady-state power and network egress. A machine that misses a latency or memory threshold should receive a lighter profile with explicit limitations. Never silently upload private data as a fallback.
