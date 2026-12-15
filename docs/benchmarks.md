# Benchmark protocol and results

Measured 2026-12-15. These establish a baseline for a practice task. They say nothing yet about controlling arbitrary apps or winning a product comparison.

## Run the repeatable suite

From the repository root with Node.js 22.19+ and stable Rust, use:

~~~sh
npm ci --ignore-scripts
npm test
cargo test --locked
~~~

Package installation needs registry access. The benchmark does not require a model, network, real account or screen. The hosted [first benchmark run](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49539599533) and [first controller run](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49540229018) cover both native runner families.

### B01 · Sequential interruption

Pi Agent Core 1.10.0 executes two simulated tools in a single scripted response, sequentially. Inject an interruption during the first tool. Count invocations of the second. All 25 repeats use the same deterministic sequence. A changed control should trigger review on a dependency upgrade.

| Policy | Second tool ran | Interpretation |
|---|---:|---|
| Normal run | 25/25 | Positive control |
| Steer with Stop | 25/25 | Queued user text waits until the tool batch ends |
| Explicit abort | 0/25 | This fixture's next call is suppressed |
| Steer plus generation check at the hook | 0/25 | The second proposal is rejected as stale |

[Pi's loop](https://github.com/earendil-works/pi/tree/main/packages/agent) remains useful for reasoning. Deterministic cancellation belongs at the effect boundary. Neither approach can retract an event already delivered to an application.

### B02 · Native controller

Seven Rust tests include a 10,000-iteration single-threaded replay. Each of four paths occurs 2,500 times. Every fourth attempt is cancelled, the next sees a stale view, and the remaining two simulate first an unknown receipt then a verified match or mismatch. Duplicate dispatch before reconciliation must return Pending. Separate tests cover Guide, late results, wrong windows, wrong targets and cancellation before arming. No OS races, native input latency or accidental mouse clicks are measured by this suite.

## Optional live probes

The live scripts run only on request. They **can incur charges**. CI runs synthetic and mocked tests. Pass configuration to a trusted local process through environment variables. Do not place secrets in this repository, shell history, command arguments, CI, the desktop webview or public logs. No dotenv files are automatically loaded.

| Variable | Meaning |
|---|---|
| SKY_LLM_BASE | User-selected OpenAI-compatible API root including the version path if required. The client appends /chat/completions. No default. |
| SKY_LLM_MODEL | Provider's model identifier |
| SKY_LLM_KEY | Bearer credential. Omit for an unauthenticated local server. |
| SKY_SPEECH_BASE | API root for an ElevenLabs-compatible service, including its version path |
| SKY_SPEECH_KEY | Separate speech credential, sent only to the configured speech service |
| SKY_VOICE_ID | Voice available for use on that account |
| SKY_TTS_MODEL / SKY_ASR_MODEL | Optional overrides for eleven_multilingual_v2 and scribe_v2 |

Choose a trusted endpoint. Use HTTPS or literal local loopback HTTP. Redirects are rejected. A provider can see content sent to it. The synthetic prompts are in [provider.mjs](../benchmarks/provider.mjs). HTTP failures produce a stage and status where available. No provider response bodies or endpoint values are printed.

- `npm run bench:text` submits ten short synthetic classification requests. Expected output is one word from portrait, square, wide, stop or unknown.
- `npm run bench:voice` uses the first two prompts, synthesizes each, transcribes the audio and sends the resulting transcript to the planner. The speech and planner providers see synthetic data. Audio stays in process memory. This takes two [synthesis](https://elevenlabs.io/docs/api-reference/text-to-speech/convert), two [transcription](https://elevenlabs.io/docs/api-reference/speech-to-text/convert) and two classification requests.
- Exit 0 means every case passed, 1 means a score mismatch, 2 means configuration or transport failure. Compare case IDs, timing and exactness. Transcript normalization lowercases and discards punctuation and extra whitespace. Tool execution is absent.

### B03 · Measured provider results

Development Mac, Apple M1 Pro, 16 GB. GPT-4.1 mini requested through a configurable chat-completions endpoint. ElevenLabs multilingual v2 and Scribe v2 requested for voice. Model routes, voice identity, keys and raw outputs omitted. The services ran over a network with no latency controls. Text and voice runs overlapped. Timing includes the HTTP round trip and response parsing.

| Run | Text intent | Voice transcript | Voice intent |
|---|---:|---:|---:|
| Initial prompt | 5/6 | 2/2 | 2/2 |
| Clarified dimensions and expanded cases | 10/10 | 2/2 | 1/2 |

The initial prompt missed “the tall nine by sixteen option.” The revision specifies width before height and includes four more checks. The first six passed on the second run. The second voice trial missed the correction from portrait to square even though the normalized transcript matched. The same text passed separately. We cannot infer the cause or a reliability rate from this sample. Preserve both observations and require revalidation on corrections.

| Revised voice trial | TTS ms | ASR ms | Planner ms | Exact transcript | Correct intent |
|---|---:|---:|---:|---|---|
| Stop | 1,707 | 3,227 | 1,327 | yes | yes |
| Change to square | 2,914 | 2,365 | 2,732 | yes | no |

Revised text planner median was 878.5 ms, min 604 and max 2,269. These are non-streaming, end-of-request measurements. Production stop must work locally without a transcription round trip.

## Next evaluation before desktop control

Use disposable native fixture windows with independently readable selection state. Replay identical media including early corrections, overlapping speech, silence, background speech and noisy input. Randomize layout and DPI. Collect cold and warm runs separately. Use a monotonic clock and report median and p95 by hardware, app and model with trial counts. Keep failures and timeouts in the success denominator.

Measure first sound to input freeze, last sound to stable transcript, screen change to annotation update, first visible effect, final verified state, wrong-target actions, false pauses, cancellation leaks, memory, power and cost per verified task. Store only consented, redacted numeric traces under ignored local-results. Do not publish personal app screenshots or audio.

Before claiming superiority over another agent, compare the same reset tasks, permissions, hardware, provider settings and audio. Start with 30 tasks across navigation, correction, ambiguous targets, reversible edits and consent. Five runs per configuration are an initial sample. Publish uncertainty, raw aggregate counts and mismatches.

## B04 · Desktop practice test

[Native build run](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49541807818) at fa25d7e passed on hosted macOS and Windows. Run `npm run test:desktop` on a local desktop to repeat. The test opens the packaged UI in a Tauri debug binary, then requests an explicit pass receipt from Rust. It checks the initial guide, opening the format menu, moving the toolbar, cancelling a pending step, correcting the format, verifying two remaining steps, undoing the result and completing a three-step task from reset. It fails if the app exits without a receipt or hangs beyond 45 seconds.

The test directly exercises the WebView's JavaScript and native IPC. It checks the presence of drawn paths and state transitions. It does not perform pixel matching, drive an external mouse, interpret speech or test a real third-party app. Smoke mode uses a shortened practice delay. The source development bundle also passed signature verification after extraction and a local native smoke run on Apple Silicon. Windows evidence is from a hosted x64 runner. Personal hardware, installer UX, publisher signatures and consumer release remain separate milestones.

## B05 · Launch routing and application isolation

Run `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml`. Tests cover exact command parsing, mixed case, multiword names, blocked paths and shell-shaped input. A macOS-only fixture checks absent, matching and duplicate bundle names. No actual app is launched by these tests. The WebView smoke test submits invalid input and a simulated “open notion” request before opening the separate practice editor. Failures in either step fail the smoke test.

Manual macOS check with 0.1.1 on Apple Silicon — entered `open notion` in the packaged native launcher and pressed Return. Notion went from absent in the running-app list to running. That is independent evidence of this launch. The application itself reports only that it requested launch. This result does not validate opening apps on Windows, manipulating Notion content or general instruction following.

## B06 · Connected planner, image guidance and private page contract

Run the default suites and native adapter tests from the repository root.

~~~sh
npm test
cargo test --locked
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
npm run test:desktop
~~~

The first suite includes three local visual alignment checks. The Rust desktop suite on macOS now has eleven offline tests plus two explicitly ignored provider probes. The Notion HTTP contract test uses a disposable loopback listener, a synthetic credential and a synthetic page. It checks one POST, a GET for page metadata and a GET for blocks, with exact payload, ordering, authorization and readback. Other tests reject mismatched IDs and incomplete evidence. This fixture cannot establish that a particular Notion account is authorized.

For the following **billable** tests, supply the private planner environment described above. Use an image-capable model for the second command.

~~~sh
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml live_proposal -- --ignored --nocapture
node scripts/vision-test.mjs
~~~

On 2026-12-15, the first call to a GPT-4.1 mini route produced five paragraphs with the requested title. The second placed the estimated point at (895, 160) on a 0–1000 grid inside the [synthetic Export PDF button](../benchmarks/fixtures/export.jpg). These developer probes never create a real page.

A separate live Mac UI trial showed why a center-only check is insufficient. One proposed oval partially covered the top of the rectangular button. Version 0.2.1 checks nearby solid regions and adjusts the visual hint when it identifies a single suitable candidate. Repeating the same screenshot and question in the packaged desktop WebView placed the mark around the label. This is one synthetic case. No autonomous click is generated.

In an approved desktop exercise the assistant produced a plan and opened Notion. A human-directed UI handoff transferred a reviewed draft to a private page. After editorial corrections the title, six final blocks and private placement were verified after reload. No live personal token was supplied. The automatic API route was tested against the local server only.

The native smoke test simulates the model proposal and launch, checks the draft UI, and exercises the existing practice sequence. It does not access real credentials. [Hosted results for 0.2.1](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49561082299) are separate from the physical Mac checks.
