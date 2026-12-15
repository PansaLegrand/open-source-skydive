# Choosing a model for real-time desktop guidance

**Decision · 15 December 2026.** Qualify `gemini-4-live` first for the hosted voice-and-screen experiment. Use `gpt-realtime-2.1-mini` as the next comparison and the existing chat planner as a control. Keep providers optional. These are test priorities. No live provider has won a desktop benchmark in this repository.

The product test is whether someone can speak while a window changes, correct a target mid-request and immediately take back control. An accurate answer to a screenshot tests only one part of that interaction.

## What is known

[OpenAI's announcement](https://openai.com/index/meet-skydive/) describes continuous desktop video and audio tokens while actions run. The [system card, section 10](https://deploymentsafety.openai.com/gpt-6-1-terra/introducing-skydive) names GPT-6.1 Terra and synchronous safeguards. The [public Terra model card](https://developers.openai.com/api/docs/models/gpt-6.1-terra) lists text and image inputs. We cannot infer the product's exact transport, frame rate, cache layout or serving optimizations from these disclosures. No public model identifier alone establishes equivalent behavior.

## What the adapters can do

| Path | In this repository | Limits and next test |
|---|---|---|
| Gemini Live | The [wire codec](../crates/realtime-session/src/gemini.rs) and [desktop transport](../apps/desktop/src-tauri/src/live.rs) handle setup, audio, latest-frame updates, transcription and a read-only rectangle tool. | Test a real permissioned microphone and selected window with an authorized Live account. The tool reply reports acceptance. Verify rendered pixels separately. |
| OpenAI Responses | [Typed planner](models.md#responses-planner) with streaming output. Two Kie models passed synthetic image and history tests. | No bidirectional audio or continuous video. Keep Stop independent of inference. [Timing and failures](benchmarks.md#b08--responses-planner). |
| Chat Completions | The [planner](../apps/desktop/src-tauri/src/agent.rs) supplies history and scoped context. Its [decoder](../apps/desktop/src-tauri/src/agent/chat.rs) accepts SSE or a normal JSON reply and can preview a complete validated guide before the stream closes. | One proposal per request. Streaming response bytes alone cannot supply a running model with new audio and frames. Benchmark speech recognition separately until the whole path is connected. |
| OpenAI Realtime | Proposed second realtime adapter. | Requires its own session protocol, media conversion, image items, tool acknowledgements and interruption behavior. A working Chat Completions credential or route does not establish Realtime access. |
| Local inference | The [media timeline](../crates/realtime-session/src/lib.rs) supports timestamped PCM, cursor history, a simple energy detector and externally supplied speech detection. | No claim of qualified echo cancellation, speech accuracy or fully offline voice control. Evaluate the [local candidates](models.md) on the same recordings and hardware. |

**Evidence boundary.** A scripted WebSocket peer verifies message ordering and serialization. [Replay tests](../crates/realtime-session/tests/replay.rs) exercise cancellation and media policies. Neither measures a remote model's accuracy, billing, microphone latency or the effect of a real click. Earlier GPT and ElevenLabs [probes](benchmarks.md) used separate requests. They cannot be counted as a native real-time voice session.

## Media and session constraints

| Constraint | Gemini 4 Live | OpenAI Realtime 2.1 mini |
|---|---|---|
| Transport | [Live WebSocket protocol](https://aistudio.google.com/api-reference/live). Wait for setup acknowledgement before sending media. | [Realtime API](https://developers.openai.com/api/docs/guides/realtime) supports WebRTC, WebSocket and SIP. Prefer WebSocket in the trusted native host for a matched comparison. |
| Audio | [16 kHz mono PCM16 little-endian input, 24 kHz output](https://aistudio.google.com/docs/live-api/capabilities). This codec consumes transcripts and guide calls. Generated audio can still be billed when playback is off. | [PCM input requires 24 kHz mono](https://developers.openai.com/api/docs/guides/realtime-conversations). A 20 ms packet is 480 samples after conversion from 320 at 16 kHz. Preserve sample time across buffers. |
| Vision | Google documents a [maximum of one video frame per second](https://aistudio.google.com/docs/live-api/capabilities#sending-video). Coalesce superseded frames, including after a sudden UI change. | The [model](https://developers.openai.com/api/docs/models/gpt-realtime-2.1-mini) accepts images, with no native video modality. Add discrete `input_image` items and account for retained history. One frame per second is our comparison setting. |
| Session lifetime | [Uncompressed audio-video sessions](https://aistudio.google.com/docs/live-api/session-management) last up to two minutes, audio-only up to 15. Plan for about ten minutes per socket, a 120 s inactivity timeout and early closure. Prove compression and resumption before promising longer sessions. | [Realtime sessions](https://developers.openai.com/api/docs/guides/realtime-conversations) last up to 60 minutes. Handle cancellation and truncate any unplayed assistant audio if speaker playback is introduced. |

[Gemini function calls](https://aistudio.google.com/docs/live-api/tools) are asynchronous by default for this model. Match each response to its call ID. A finished conversational turn cannot prove an OS operation succeeded. A new connection must not replay a command or restore an old permission.

For an opt-in development session, the Live adapter accepts `SKY_LIVE_URL`, `SKY_LIVE_MODEL` and `SKY_LIVE_KEY` separately from chat settings. Supply a trusted compatible WSS route without credentials in the URL. Keep configuration, payloads and raw errors out of published traces. Google lists different product-improvement terms for free and paid tiers on its [pricing table](https://aistudio.google.com/docs/models/gemini-4-live#pricing). Start with synthetic media.

## Budget before buying latency

Published standard USD prices per million uncached tokens, checked 15 December 2026. Confirm the route's tariff before running a paid test.

| Provider | Audio in / out | Image or video in | Text in / out |
|---|---:|---:|---:|
| [Gemini 4 Live, paid](https://aistudio.google.com/docs/models/gemini-4-live#pricing) | $3 / $12 | $1 | $0.75 / $4.50 |
| [GPT-Realtime-2.1 mini](https://developers.openai.com/api/docs/models/gpt-realtime-2.1-mini) | $10 / $20 | $0.80 | $0.60 / $2.40 |
| [GPT-Realtime-2.1](https://developers.openai.com/api/docs/pricing/) | $32 / $64 | $5 | $4 / $24 |

For 15 seconds of user audio and four seconds of generated speech, Google's listed per-minute rates imply about $0.00245 for audio. With [OpenAI's audio token estimates](https://developers.openai.com/api/docs/guides/realtime-costs), mini costs about $0.0031 for the same new audio. Both examples exclude images, conversation history, text, tool arguments, thinking, retries and provider fees. Tokenization differs by service. Record actual modality-specific usage, cached inputs and cost per **successful** trial. Missing usage is unknown, never zero.

[Google limits](https://aistudio.google.com/docs/rate-limits) depend on the project and tier. [OpenAI limits](https://developers.openai.com/api/docs/guides/rate-limits) also depend on model and account. Check concurrency, token and request budgets before each run. Count throttling and reconnects as outcomes. Do not silently substitute another provider.

## A matched, low-cost comparison

1. Record four 10–15 second synthetic cases. Use a clear target, a target moved during speech, a spoken correction and two indistinguishable targets requiring clarification. Preserve one timeline for audio, pointer, window revisions and independently scored target boxes.
2. Run each case once on a cold connection and twice warm, alternating provider order. Use identical frames at the same one-second boundaries and the same guide-only task. Report local full-rate tracking separately. Restrict spoken answers to one short sentence. Twelve trials per provider are a screening pass.
3. Log setup time, first sound, speech end, first complete valid hint, first correctly rendered mark, local dispatch freeze, stale events rejected and final target. Include failures, wrong targets, unjustified guesses and timeouts. Measure a correct mark from the moment new information becomes visible. Separately measure time from the last spoken word.
4. Repeat with a slow observation, an interrupted connection and a delayed old tool call. Locally invalidate pending work before awaiting network cancellation. A model may use a frame as evidence. Only the host can grant authority.

**Claim gates.** Do not claim live voice from recorded PCM alone, OS control from a highlighted rectangle, or task success from a tool acknowledgement. Before an interruption claim, run at least 100 timed interruptions per OS including real speakers, echo, physical mouse input and a stalled worker. Target p95 under 150 ms from speech onset to local freeze with zero old-instruction dispatches after acknowledgement. For desktop completion, require independent readback in a real external application. Report model revision, device, costs, failures and operator interventions. Compare with a named product only on matched workloads and clocks.
