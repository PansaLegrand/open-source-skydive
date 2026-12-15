# OpenAI Skydive and the open-source computer-use landscape

15 December 2026 · Product and engineering reference

**The product test is whether a person can speak naturally while the assistant operates another application, correct it mid-task and take over immediately.** A pencil mark should show what the assistant understood. It should move with the actual control and disappear when that target becomes invalid.

Read alongside [AGENT.md](../AGENT.md), [model selection](model-selection.md) and [OSWorld and independent upgrades](osworld-and-modularity.md). The following separates public evidence, implementation choices and proposed release gates.

## 1. What OpenAI shipped

[OpenAI launched Skydive on 14 December 2026](https://openai.com/index/meet-skydive/) in ChatGPT for macOS. The user can start from the app, Dock or a shortcut. The same session accepts voice and text. The assistant can begin before the speaker finishes, click, type, navigate and draw over the screen. Users can request differently colored text or backgrounds. The announcement describes adjustable cursor speed.

The [usage guide](https://learn.chatgpt.com/docs/features/skydive) distinguishes taking over with physical input from cancelling work. Moving the mouse or typing in another app takes priority. Stop, double Escape and the launch shortcut provide ways to end or interrupt work. OpenAI also describes a review pause for certain actions such as sending a message or permanently deleting files.

For a similar experience, explain permissions at the moment they are needed. Distinguish observing the screen, listening to speech and controlling another application. Keep a visible scope and an accessible Stop control. A one-second double-Escape window is our implementation choice. No particular hotkey, panel position or capture library is assumed to be required for parity.

### Documented architecture and unknowns

The [Skydive system card appendix](https://deploymentsafety.openai.com/gpt-6-1-terra/introducing-skydive) identifies GPT-6.1 Terra. OpenAI describes a continuous desktop video feed during actions and speech entering the model as audio tokens. Its two-stage monitoring system uses a fast first pass and further reasoning for flagged cases. Synchronous checks can intervene before an effect. The public material does not establish one precise transport, a shared cache topology, client capture API, frame rate or fixed click throughput.

The [public Terra API](https://developers.openai.com/api/docs/models/gpt-6.1-terra) documents text and image inputs. A standard request to this model cannot be assumed to reproduce the product's live session. The [provider comparison](model-selection.md) identifies public interfaces we can evaluate now and their different media constraints.

### What the performance numbers mean

| OpenAI-reported result | Start and finish | Appropriate comparison |
|---|---|---|
| 17× at Default, 26× at Fastest | New visual information to a click | Existing ChatGPT computer use with Terra on Fast |
| About 2 minutes versus 11 minutes at similar accuracy | End-to-end OSWorld 2.1 task time | OpenAI's existing computer-use configuration |

These [vendor measurements](https://openai.com/index/meet-skydive/) do not measure speech-to-action latency or a general advantage over humans. We have not independently reproduced them. Count useful completed work, errors, human interventions and cost. A high action rate can make an error more expensive.

### Launch access, usage and privacy

At launch the [announcement](https://openai.com/index/meet-skydive/) listed Pro outside the EEA, UK and Switzerland and Business Premium globally. Windows was planned. Recheck availability before making current product comparisons.

If a subscriber spent the entire shared allowance on Skydive, OpenAI estimated 5, 10 and 25 weekly hours for Pro 100, 200 and 500 respectively at Default. It estimated 2.7 hours for Pro 500 at Fastest and 5 hours for Business Premium. Listening counts toward usage. These are launch illustrations of shared capacity. They do not translate directly into public API prices or guaranteed hours.

OpenAI says it does not retain Skydive screen images, video or microphone audio. It may keep text transcripts, screen summaries and action records for flagged sessions. This is a description of its stated policy. We have no basis here to claim a particular redaction implementation or to infer absence of client-side checks. Our own commitments must be verified independently by inspecting captured pixels, outbound data and storage after a session ends.

## 2. Open-source projects to learn from

These are source and documentation observations. Each implementation needs the same device, scope, provider and task conditions for a fair comparison.

| Project | Useful design | What to check independently |
|---|---|---|
| [Freefall](https://github.com/walidboulanouar/freefall/tree/9bd78f8bbf79be04bea87b3d779798fecff16ac5) | Swift client, Python service, multiple providers, Live and Guide modes, [on-screen drawing](https://github.com/walidboulanouar/freefall/blob/9bd78f8bbf79be04bea87b3d779798fecff16ac5/app/Sources/FreefallClient/UI/Overlay.swift#L114-L157) and a fixture benchmark. | Compare explicit cancellation with voice interruption during a batch. Recheck saved references after a control moves. Distinguish the optional offline checker from remote checks. |
| [Localdive](https://github.com/EschatiaLabs/localdive/tree/b002ae12d35dba126edcec9872ae48f74d4da00f) | Local speech, model routing and GUI targeting with [hardware-specific profiles](https://github.com/EschatiaLabs/localdive/blob/b002ae12d35dba126edcec9872ae48f74d4da00f/src/localdive/models.toml). | Test cold start, RAM pressure, accuracy on corrections and outbound traffic for each profile. |
| [OpenSkydive](https://github.com/nafisfaysal/OpenSkydive) | Canopy controls and Guide, Review and Assist handoffs. | Check how modes change available actions, whether input is intercepted and whether marks follow moving controls. |
| [saadkamal/Opensky](https://github.com/saadkamal/opensky/tree/647fc0ca4ef5788a09e205302eed31bd5a32a4dc) | Cross-platform command bar, streaming Live routes and [published timing methods](https://github.com/saadkamal/opensky/blob/647fc0ca4ef5788a09e205302eed31bd5a32a4dc/docs/latency.md). | Its first-action requests and visible text events have different endpoints from verified task completion. |
| [icodehq/OpenSky](https://github.com/icodehq/opensky/tree/770207e60170dd076b2c5ba8d701eb9b34a27f7e) | A separate local-first design sketch covering scope, permission gates and external clients. | That revision describes a draft. Treat features as proposals until a runnable release demonstrates them. |

### Candidate model layers

- **Hosted realtime.** [Gemini Live](https://aistudio.google.com/docs/live-api/capabilities#sending-video) accepts video frames at up to one per second. [OpenAI Realtime](https://developers.openai.com/api/docs/guides/realtime-conversations) supports audio and image items. Choose by measured correction accuracy, pause behavior, cost and handling of delayed media.
- **Local multimodal research.** [Qwen3-Omni](https://github.com/QwenLM/Qwen3-Omni) and [MiniCPM-o 4.5](https://huggingface.co/openbmb/MiniCPM-o-4_5) are candidates for evaluating simultaneous speech and visual context. A conversation demo alone does not establish reliable desktop targeting, hardware fit or execution safety.
- **Visual targeting.** Compare [Dexter-1](https://huggingface.co/SteelmanLabs/Dexter-1-0.8B), [UI-TARS](https://github.com/bytedance/UI-TARS) and local semantic matching on the same screens. Require ambiguity handling, small-control tests and revalidation. The model never grants itself permission to act.
- **Speech.** Test [Silero VAD](https://github.com/snakers4/silero-vad), [Moonshine](https://github.com/moonshine-ai/moonshine) and [Qwen3-ASR](https://huggingface.co/Qwen/Qwen3-ASR-0.6B) separately for onset, transcription and intent. Verify actual time to freeze the dispatcher under speaker echo, overlapping speech and a busy UI.

## 3. Architecture to test

~~~text
  Microphone       Window capture       Accessibility       Physical input
       |                  |                   |                    |
       +------- local timestamps, volatile buffers, scope ---------+
       |                  |                                        |
       |                  +-- filtered observations --> planner     |
       |                                                |          |
       |                                validated typed proposals  |
       |                                                |          |
       +--- speech onset ---> native stop and controller <---------+
                                   |                 |
                             read-only marks    single-use permit
                                   |                 |
                             overlay surface     OS adapter
                                                     |
                                          independent readback
~~~

1. **Observe while acting.** The [media timeline](../crates/realtime-session/src/lib.rs) retains the latest frame, bounded cursor history and up to 500 ms of PCM. Timestamp media at acquisition. Resolve “this” at speech time, then recheck the object at execution. Discard stale frames before transmission.
2. **Respect each provider's limits.** Avoid unnecessary idle transmissions. During activity, prioritize changed controls and coalesce keyframes within the negotiated rate. Evaluate overview plus native-resolution target crops where supported. A change never grants permission to transmit more than the approved scope.
3. **Keep takeover independent of inference.** Voice onset should freeze new actions before transcription completes. Physical input and global stop must work while another window owns focus. If synthetic events are added, distinguish their origin and release only keys and buttons held by this agent.
4. **Separate the model from authority.** A typed hint can move a mark. Only the [controller](../crates/controller/src/lib.rs) can authorize a mutation through a bound permit. Re-resolve the current target and check scope immediately before dispatch. A supplied image cannot grant permission.
5. **Check results before dependent steps.** An accepted launch request is weak evidence. Observe the intended window and, for document work, the expected document and selection. Preserve an unknown result until reconciliation. Keep observation, overlay updates and speculative reasoning responsive throughout.

### Implemented boundaries versus planned behavior

The [driver contract](../crates/computer-use/src/driver.rs) separates observation, semantic lookup, priority monitoring, overlays and actuation. On macOS the [ScreenCaptureKit bridge](../crates/computer-use/src/macos_capture.swift) produces an in-memory single-window snapshot. Repeated snapshots differ from a persistent native frame stream. The Windows adapter's capability report determines which operations are available. A platform build cannot prove capture, UI Automation or microphone support.

The [Live transport](../apps/desktop/src-tauri/src/live.rs) and [Gemini codec](../crates/realtime-session/src/gemini.rs) target read-only guidance. They do not enable arbitrary native clicks. An energy threshold, fake device, scripted WebSocket peer and alignment test establish different things. See [benchmark evidence](benchmarks.md) for what was actually measured. A verified third-party desktop edit, physical takeover and clean undo remain separate qualification requirements.

## 4. Three levels of authority

| Class | Examples | Policy |
|---|---|---|
| Read-only | Inspect an approved view, highlight a control or offer numbered choices | Can begin during speech. Expire on target invalidation. Do not move the underlying application merely to preview. |
| Reversible | Select a document, adjust a view setting, restore a known previous value | Check scope, object identity, user priority and permission. Verify the result before dependent changes. Treat opening unknown content conservatively. |
| Consequential | Send, publish, pay, overwrite or permanently delete | Require a specific, fresh confirmation tied to the actual destination and effect. Never grant approval by timeout or silence. |

## 5. The release test

**M1 · One spoken workflow.** In an isolated Finder folder, locate and circle the second report. Ask to open it, then say “wait, the other one” during a pending step. Verify the resulting document in a separate editor. Change a view setting one step, change it again and restore the original value. Repeat after reordering the list and moving the window. Stop by voice, physical input and double Escape. Report manual intervention explicitly. Do not count a practice-only task, direct SaaS call or manual transfer as independent success.

**M2 · Generalization.** Repeat with File Explorer and a Windows editor, then another app family. Test semantic and visual fallback separately, including unidentified targets, hidden windows and mixed monitor scales.

**M3 · Reliability and speed.** Run matched trials with a target p95 below 150 ms from speech onset to local dispatch freeze, no new stale dispatch after cancellation acknowledgement and p95 below 100 ms for supported semantic overlay updates. Count wrong actions and false pauses. Keep [OSWorld](osworld-and-modularity.md) outcomes separate from human interruption results.

**M4 · Delivery.** Validate a clean installation, permissions, model packaging, local-only operation and recovery on supported devices. The Apache-2.0 source license does not remove provider charges, service availability limits or model redistribution requirements. Keep optional integrations and longer-term automation behind the core experience.
