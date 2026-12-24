# Benchmark protocol and results

The practice baseline dates to 15 December 2026. Later tests identify the input, environment and result separately. We have no OSWorld score.

## Developer preview 0.7.3-dev.14

**18 December 2026 · macOS · M1 / Core B.** A local WebView replay of the old search approval button returned a timestamp-only interruption on a real click. The system activity clock changed even though the motion count and pointer position stayed unchanged and no discrete input was detected. The [new guard](../crates/computer-use/src/focus/gesture.rs) checks specific device events during the search. The initial spoken or typed request now starts the supported public search directly. An unavailable OS capability still prevents dispatch.

The [launcher replay](../benchmarks/interaction/launch-review.mjs) exercises speech and typing, no intermediate search choice, one native turn ID, stale and wrong action markers, editing, Stop, permission denial, rechecking and app handoff. The [native checks](../apps/desktop/src-tauri/src/session/search/tests.rs) check the query and site, single use, changed settings, interruption, verification and the unknown-result lock.

| Kie Responses · gpt-6-sol · synthetic text only | Result | Reported tokens |
|---|---|---:|
| Initial desktop intent suite | 10/15 matched. The five search cases failed the original exact-host test. | 26,608 |
| Five focused repeats | All five returned the correct terms and automatic search marker with youtube.com. The previous driver required www.youtube.com for the redirected home page. | 8,659 |
| Full repeat after adding guarded initial www handling | 15/15 matched. All five search cases used the bare domain and were eligible for the expected www home page. Questions and negation returned answers. | 26,553 |

These 35 paid calls checked decisions and publication. Cost was unavailable. No new website search, microphone recording or physical takeover trial was performed. The prior visible browser trial used a simulated approval. The full hands-free browser path remains a manual gate.

**Signed-app macOS Accessibility & non-headless Chrome AX check (`npm run check:chrome-ax:mac`).** Earlier offline `cargo test` runs used `FakeDesktop` (unsigned test binary with `AXIsProcessTrusted() == false`) or headless CDP (`Chrome::headless_trial`), missing five real-desktop failure modes on macOS: (1) Skydive keeping `frontmostApplication` under macOS 14+ Cooperative Window Activation because `search::apply` did not call `yield_composer`; (2) `CGEventPost` injecting at `kCGHIDEventTap` (`0`) upstream of `.hidSystemState`, causing Skydive's own search-box click to register as physical user input 60 ms later; (3) `traverse.rs` prioritizing `<main>` video links ahead of `<header role="banner">` and omitting `AXPlaceholderValue` (`placeholder="Rechercher"`) and `AXManualAccessibility`; (4) floating Chrome bubble `CGWindow`s (`298×87`) and multiple same-bounds Chrome windows with empty `kCGWindowName` masking the active browser frame; and (5) `Err(NO_FIELD)` locking the controller into `PendingReconciliation` (`"Check what happened"`) instead of returning `Idle`. Running [verify-chrome-ax.mjs](../scripts/mac-preview/verify-chrome-ax.mjs) against the signed **Skydive Preview** bundle and a real non-headless Cocoa Google Chrome instance (`--user-data-dir` in `/tmp`, no `--force-renderer-accessibility`) on a local 220-card French YouTube-scale SPA passed `3/3` consecutive runs (`resultLinks=3`), and extending the live check to 3 stages (`search` → `kCGSessionEventTap` `page_down` viewport scroll revealing an off-fold result → `press::read` + `press_element` SPA `history.pushState` link activation after fixing Chromium's default `AXExpanded = false` attribute on `AXLink`/`AXButton`) passed `3/3` consecutive runs as well. Universal pointer coverage now exercises 13 `SemanticOp` primitives in `FakeDesktop` (adding `RightClickPoint` and interpolated `DragPoint` with path hit-test vetoes and unconditional button release alongside Windows native `SendInput` and UIA `Hyperlink`/`InvokePattern` parity). Generalizing `open_app` → attached-window primitive composition (`O9` + `L10`, composing `open_app` → `press_key` `cmd+t`/`cmd+l` or `focus_field` → `type_text(..., submit: true)` with `yield_composer` + `focus_pid` cooperative focus handoff, `AXToolbar` priority, post-submit title settle, and navigation-title continuity while preserving B10 `create_document`), narrowing `window_task` wire scroll offerings via `ScrollScope`, and disambiguating strict `anyOf` element schemas (`operation`-first single-tag variants) passed `19/19 (100%)` in `npm run bench:agent:live` (`254.06 s` on `gpt-6-sol`) alongside `check:access:mac` (`controls=on globalStop=on takeover=on`) and `check:chrome-ax:mac` (`resultLinks=3`). Modularizing local ASR behind `skydive_local_asr::AsrBackend` (`Pipeline::start_with_backend`, runtime `LanguagePolicy` `English`/`Auto`/pinned ISO-639-1 tags, and SHA-256-pinned `Base`/`Small`/`Medium`/`LargeV3TurboQ5`/`LargeV3Turbo` tiers) passed all 35 local ASR/voice unit checks and `4/4` English/French/Chinese synthetic PCM recognitions in `npm run bench:languages`. Generalizing arbitrary-application document creation beyond the 4-app `Editor` adapter (`O10` + `L11` in `doc_bench.rs`: `open_app` → `press` / `cmd+n` with verified same-PID newly spawned foreground document window continuity → `focus_field` → `type_text` → `answer`, while preserving B10 `create_document` for registered editors and ignoring inert `gateway.*` Responses telemetry) passed `2/2 (100%)` in `41.04 s` on live `gpt-6-sol`. Splitting `windows/uia.rs` (`uia.rs` + `uia/actions.rs` + `uia_web.rs`) expanded Windows web-document and browser-omnibox `Edit`/`ComboBox` discovery (`AriaProperties` `placeholder` + `HelpText` fallbacks, credential vetoes, and zero `ValuePattern::CurrentValue` or `HWND`-backed Win32 `EDIT` buffer reads). Driving the production unified Pi desktop worker ([loop.mjs](../apps/desktop/pi/loop.mjs) over [desktop-worker.mjs](../benchmarks/agent/desktop-worker.mjs) connected directly to `pi::Bridge` and `Session::receive_pi` in [unified_worker_bench.rs](../apps/desktop/src-tauri/src/session/search/unified_worker_bench.rs), `O11` + `L12`) across five chained stages in one `Session`—(1) real `.csv` read + `.xlsx` export on disk (`Q3_Marketing_Budget.xlsx`), (2) attached-window UI tab switch + log entry, (3) unexpected modal warning dialog occluding the field before dispatch (`advance_recoverable` with zero permits, modal dismissal, and retry), (4) mid-session cross-resource correction exporting `Revised_Q4_Engineering.xlsx` and replacing the window log entry (`Engineering Q4: 42500`) inside a single unified worker turn (`export_excel` → `resume_goal` → `window_step`), and (5) late `Stop` right before permit dispatch aborting the live worker via `AbortController`—passed `11/11` offline suites (`3.90 s`) and `2/2 (100%)` consecutive live `gpt-6-sol` runs (`55.82 s` and `81.88 s`; `4` unified workers, `36` worker exchanges, `15/15` metered LLM calls, `101,608` reported tokens, `10` tool executions, `9` single-use permits, `0` post-Stop permits or mutations, untouched bystander `README.txt`, and verified final answer + disk/UI state; cost unavailable). Adding macOS AX-first typing (`AXSelectedText`/`AXValue` readback before `kCGSessionEventTap` Unicode synthesis, `Backspace`/`Delete`, dialog/sheet scopes, and discrete-HID takeover filtering via `skydive_discrete_age`), Metal-accelerated Whisper (`LanguagePolicy::Auto`, multi-segment joining with `single_segment = false`, Apple on-device speech fallback, Hold-to-Talk mid-sentence pause preservation + 0 ms key-release flush, and native `AVSpeechSynthesizer` TTS), macOS Background Actuation Mode (`AX` + `CGEventPostToPid`), pipelined 2–5 step `WindowTool::Batch` execution + warm AX observation caching, universal HTTPS/loopback Keychain profiles, top-layer modal/popover AX grounding + structural `quick_tree_fingerprint` quiescence settle + value-invariant `±2 pt` `UiElement::same_target` verification, enclosing-dialog `AXStaticText` risk inheritance (`Cancel`-safe) + `contains_secret_payload` / `fold_unicode` + `TextInput::parse` shell-payload firewall + `ADOPT_NEVER` security/vault owner denylist, Pi `VisualTask` 4× Retina `zoom_region` + point-AX chains + 3-strike consecutive failure circuit breaker + mid-inference `replan_watch`, and the Freefall-derived 130-case safety/multilingual gate corpus (`gate_corpus_tests.rs`), `O12` everyday negative-control suite (`everyday_bench.rs`), `bench:freefall-audio` mid-sentence pause + multilingual/noise WAV suite, and live signed-app `check:transient-ax:mac` AppKit menu/popover/dialog/background verifier passed all unit, contract, and Playwright interaction checks. Spoken, live-network and physical Windows hardware qualification remain open.

## Developer preview 0.7.3-dev.13

**18 December 2026 · Mac · Core B/C.** The operator reported an interruption immediately after clicking **Search once**. The previous search timer started before a 220 ms pause. A click release in the same millisecond or a slight pointer movement could stop the search. The original event was not recorded. The old error path sampled input again after a failure and could obscure an unrelated error.

[Approval checks](../apps/desktop/src-tauri/src/session/focus/tests.rs) exercise a shared clock tick, a single small motion, a second or late movement, changed cursor position and a concurrent button or keyboard event. [Search checks](../apps/desktop/src-tauri/src/session/search/interruption.rs) distinguish lost access, timeout, early takeover and failure without a takeover. The [launcher replay](../benchmarks/interaction/launch-review.mjs) tests Enter release, held Enter, Space, blur, Stop, pointer clicks and one-use approval.

**One authorized visible Chrome trial.** The [native test](../apps/desktop/src-tauri/src/session/proposal/publish/tests/resumed.rs) used synthetic text “search sport in youtube”, a simulated confirmation and real input monitoring. The Kie Responses model gpt-6-sol requested search access in 8.77 seconds, then chose to open an isolated window, navigate, fill and submit. The driver verified the reviewed query and visible result links. One attempt succeeded in 58.88 seconds, with six calls and 4,316 reported tokens. Cost was unavailable. The test closed its temporary profile. A final sub-millisecond comparison adjustment was tested offline. This does not qualify physical clicking, voice or real takeover.

## Developer preview 0.7.3-dev.12

**17 December 2026 · Mac · M1 permission identity.** After a grant and restart, dev.11 still displayed Controls and Global stop off. The running bundle passed signature verification. macOS privacy diagnostics were matching a previous executable hash and rejected the app with OSStatus −67050. The managed preview now has a dedicated bundle identifier ending in `.preview` and the display name **Skydive Preview**. The old ad-hoc packaging identifier stays separate. Two different executables using the new identifier passed the same certificate requirement after a restart. macOS listed the new entry separately, using the same app filename as the older entry. The first access probe reported controls and global Stop off while the new entry was disabled. No privacy database or trust settings were edited.

**Permission retention · macOS 26.6.2 on Apple Silicon.** The operator reached the search review with the correct public site and query but Global stop unavailable. System Settings showed two Open Source Skydive entries. **Show in Finder** identified the disabled entry as the app in the managed preview folder. After Accessibility was enabled for that copy, `npm run check:access:mac` reported `controls=on globalStop=on takeover=on`. At commit `7910c77`, `npm run dev:mac` replaced and relaunched the app. Its code hash changed, its designated requirement remained identical and both bundle signatures verified. The same three checks passed again without another approval. No separate Input Monitoring change was made in this test. These checks establish access and the availability of input timing on one Mac. Physical interruption, speech and website submission were not exercised by this check.

## Developer preview 0.7.3-dev.11

**17 December 2026 · Mac · M1 permission continuity.** Two successive development installations used the same user Applications folder and the same pinned local certificate. After the second build the executable CDHash changed and its designated requirement was identical. Both pairs passed strict verification with the expected bundle identifiers and certificate. Repeating signing setup reused the existing identity. The managed updater refuses a changed signer or extra files before quitting a running preview.

The [access test](../scripts/mac-preview/access-test.swift) used synthetic permission and tap results for direct access, an Accessibility fallback, denial, expiry and revocation. The [signing tests](../benchmarks/mac-signing.test.mjs) reject an invalid, ambiguous, expired or missing pin. All 74 launcher journeys passed, including refresh after returning from Settings without transmission or dispatch, Accessibility before a separate input grant and the original document review after interruption. These checks leave real macOS authorization persistence, physical interruption and the signed distribution gate open.

## Developer preview 0.7.3-dev.10

**17 December 2026 · Apple Silicon Mac · M1 and Core B/C.** The [agent audit](agent-loop.md) describes the production boundaries. The native smoke now requires `pi_scope=verified`. A synthetic model and an effects-disabled device exercise pause, a tool invocation, receipt checking and return to the model on the same worker ticket. The [Pi tests](../benchmarks/pi.test.mjs) also replay a change of scope, wrong grant, lost receipt and Stop. This is transport and routing evidence only.

### Live model decisions

Kie Responses received synthetic tasks and observations. All batches include first attempts. The [intent suite](../apps/desktop/src-tauri/src/session/proposal/publish/tests/spoken.rs) includes ten regular inputs and five deliberately injected partial proposals. The [decision suite](../apps/desktop/src-tauri/src/session/pi/tools_tests.rs) varies the available editor actions, evidence and remaining goal. It has no desktop authority.

| Batch | Correct | Observed failure or change | Reported tokens |
|---|---:|---|---:|
| Initial intent | 14/15 | Unspecified blank selected Pages instead of the expected simple text editor | 24,241 |
| General default guidance | 11/15 | Same default miss. One injected handoff timed out, one question proposed a search review and one valid handoff got an answer | 23,310 plus one unknown |
| Registered editor capabilities and format guidance | 15/15 | The model selected the simple text editor for the unspecified blank and honored named editors | 25,299 |
| Initial adaptive decisions | 4/5 | A binary continuation choice hid the remaining message-draft capability | 2,785 |
| Return to the eligible desktop menu | 5/5 | The model proposed New when needed, answered for an existing verified blank, explained missing access, drafted the outstanding message and answered a how-to question | 4,085 |

The final adaptive batch took 6.10–13.24 seconds per decision. These are individual development probes and the batches used evolving code. The final two scores are not an independent success rate. A model-generated answer can still be inaccurate. Verify it against native evidence. No model decision in these batches launched an app, changed a document or submitted a query.

### Isolated public search

Two separate runs of `public_search_headless` used the original “search sport in youtube” request, a synthetic inventory, simulated approval, the Pi tool runtime over stdin and real signed-out headless Chrome. Both produced verified query and visible-link evidence. The first took 47.77 seconds with 3,145 tokens measured across five calls and one unmetered final answer. The second included model-generated activity labels and took 50.20 seconds with 4,377 tokens across six calls. The standalone adapter completed with a read-only answer. The packaged return to the desktop menu was tested separately with synthetic tools. No original-profile tabs, physical input, microphone or permission decisions were exercised. Provider charges are unknown.

Real Pages creation under the new loop, Windows hardware, a human interrupting a second tool, a real multi-resource conversation and the 250-trial ledger remain open. No release score was awarded.

## Developer preview 0.7.3-dev.9

**17 December 2026 · macOS · M1 / Core B.** The operator saw “Open Google Chrome only?” after requesting a YouTube search. That screen precedes any site access. The original function choice and exact transcript were not recorded. The earlier dev.7 intent probe used JSON proposals. The new [desktop-function probe](../apps/desktop/src-tauri/src/session/proposal/publish/tests/spoken.rs) uses synthetic final text, 99 synthetic app names, the initial task function menu, native plan validation and proposal publication. It makes no desktop changes and does not check microphone recognition or editor readiness.

| Kie Responses · gpt-6-sol | Outcome | Reported tokens |
|---|---|---|
| Before the prompt and handoff change | 9/10 correct routes. All three search variants reached search review. “Open a new document.” timed out at 45 seconds. | 18,108 across nine responses, one unknown |
| Same ten inputs after the change | 10/10 correct first decisions, including both Pages requests, the generic blank, three public searches, two questions, a negation and a plain launch. | 21,287 |
| Five injected Chrome handoffs | Both direct searches recovered the reviewed site and terms. A question and a negative request returned answers. A genuine launch followed by a resize kept its handoff. | 4,721 |
| One authorized [headless search](../apps/desktop/src-tauri/src/session/proposal/publish/tests/resumed.rs) | The synthetic final “search sport in youtube” selected the search in 8.62 seconds. With simulated approval, four further model calls opened a temporary signed-out Chrome window, navigated, filled and submitted. The driver verified YouTube search results for “sport” in 40.84 seconds total. | 3,151 |

All 30 calls are counted. Cost was unavailable. The live search bypassed hardware takeover and did not use anyone’s existing Chrome profile. The initial failure did not recur in the direct searches, so forced handoffs test recovery independently. The [launcher replay](../benchmarks/interaction/launch-review.mjs) covers permission denial, local recheck, an edited request, changed planner, Stop and one explicit website grant. The physical speech, permission and visible-browser trial remains open.

## Developer preview 0.7.3-dev.8

**17 December 2026 · Mac · M1 / B10.** The running dev.7 preview showed Controls and Global stop unavailable in its own diagnostics. Previously the driver returned no preparation result and the launcher displayed a fixed offer to open the app with a Word suggestion. The [readiness checks](../crates/computer-use/src/editor/readiness.rs) now preserve the reason. The [recovery card](../apps/desktop/ui/editor-recovery.js) keeps the original model proposal separate from the user's permission decisions.

Three Kie Responses calls with synthetic Mac inventory returned the expected first decision. “open a new document on pages” and “open a new doc in pages” each produced a blank `create_document` proposal for Pages (1,530 and 1,594 tokens). “How do I open a new document on Pages?” returned an answer (1,569 tokens). All three first attempts completed. Cost was unavailable. These were text-only probes with no document effects.

The [launcher replay](../benchmarks/interaction/editor-recovery.mjs) covers typed and final-speech submissions, denial, rechecking the same request, launch-only acceptance, changed text, cancellation and a cold launch that requires Automation. Native tests check expiry, stale grants, one-use review and the unknown-result lock. OS prompts and document creation were simulated. This update adds no physical trial credit.

## Developer preview 0.7.3-dev.7

**17 December 2026 · macOS · M1 voice submission.** The [launcher replay](../benchmarks/interaction/voice-activity.mjs) drives the actual composer with synthetic microphone events and simulated native IPC. All 73 interaction cases passed. Both microphone entry points use the same task path. The browser command produced one simulated launch, the how-to question displayed an answer with zero effects, and the exact B10 final requested one simulated blank. The tests also cover a stale shortcut, a hidden final, edits, Stop, replacement speech, a changed planner and optional narrower sharing. Native tests keep failed blank preflight, generated text and wider scopes out of direct dispatch.

[Seven paid Kie Responses probes](../apps/desktop/src-tauri/src/agent/tests.rs) used gpt-6-sol, synthetic text and a synthetic Mac inventory with Safari as the default. Seven first attempts returned the expected plan type and target. “open browser” and “Open the browser.” chose Safari in 9.43 and 6.15 seconds. The browser how-to and browser versus search engine questions returned text in 8.13 and 6.61 seconds. “open a new doc in pages” proposed an empty Pages document in 5.96 seconds, while the Pages how-to returned text in 5.68 seconds. “帮我打开谷歌浏览器” chose Google Chrome in 7.01 seconds. This probe did not score answer quality or expose usage and cost. It ran no desktop actions.

Physical microphone, browser, Pages, interruption and Windows trials remain pending. Neither simulation nor model output counts toward M1 or the physical ledger.

## Developer preview 0.7.3-dev.6

**17 December 2026 · Mac · Core B/C.** The [scoped browser agent](../apps/desktop/pi/tools.json) chooses one operation per model request. For `search sport in youtube`, the live Kie planner proposed a review, then chose `open_window`, `navigate`, `fill_field` and `submit_form`. It omitted a separate focus action. The native browser checked the visible results. The test used a synthetic app inventory, simulated the review click and ran the production Pi loop over stdin in place of the launcher bridge.

| Attempt | Evidence |
|---|---|
| Visible 1 and 2 | Interrupted before the first browser action, after 8.43 and 6.97 seconds. Each produced an initial proposal. Full token counts unavailable. |
| Headless 1 | Five completed calls, 3,210 reported tokens. The result was unverified after 54.12 seconds. No automated resubmission. |
| Headless 2 | Verified in 41.97 seconds with five calls and 3,262 tokens. |
| Visible 3 | Verified in 43.48 seconds with five calls and 3,237 tokens, including 7.81 seconds to propose the review. |

The final two trials followed changes to allow result-page placeholders to be replaced during rendering and poll navigation readback for up to 30 seconds. The original failure cause is unconfirmed. Costs are unknown. The previous 23.60-second run used a fixed native sequence after a single model call. These are individual development runs. The headless check has no physical takeover test. Neither path earns physical release credit.

Offline tests exercise two valid action paths from the same view, stopping before submission, missing inference, late cancellation, target replacement, invalid receipts, tool substitution and refusal of a stale token. Run `npm run test:interaction` for the packaged worker and launcher with simulated IPC. On Mac with Chrome and an exported provider profile, the ignored `public_search_from_text` and `public_search_headless` tests make paid model requests and a real public search. The visible test needs Input Monitoring and a quiet desktop.

## Developer preview 0.7.3-dev.5

**17 December 2026 · Apple Silicon Mac · Core B/C development checks.** The exact task was `search sport in youtube`. One paid Kie Responses text probe used a synthetic app list and the normal native tool registration. Its four requests selected the expected search twice and answered the how-to and negated variants without an action. Durations were 7.49, 11.74, 6.06 and 7.63 seconds in test order. A separate combined run used one more paid call, the native publication path, simulated approval and a real visible signed-out Chrome session. The search proposal took 9.64 seconds and the verified result took 23.60 seconds total. The native review rejected reuse. No usage or cost figures were exposed by this harness. The combined run did not drive a physical click or microphone.

Development attempts are separate from those five text calls. Before the driver focused the fresh tab, three headless probes could not identify the search field and one startup variant could not attach. The next headless probe passed. The first visible session test failed to verify the field within its wait. A visible driver diagnostic passed in 6.79 seconds, then a visible session check passed in 16.09 seconds. The final driver allows up to 18 seconds of readback polling per navigation, with a 45-second check before continuing. Timing varies. There is no retry of a mutation.

The [launcher tests](../benchmarks/interaction/launch-review.mjs) use synthetic IPC for typed and final speech review, cancellation, edits, duplicate clicks and the choice between labels and window actions. [Offline Chrome controls](../benchmarks/interaction/search-form.mjs) include hidden, ambiguous, replaced and password fields, a modal, a POST, a foreign origin, and incomplete or mismatched results. Pi and Rust tests cover a verified launch followed by scoped steps, late Stop, a stale target, missing evidence and a separately reviewed final edit. Physical takeover, Windows parity, general shortcuts, signed-in sessions and arbitrary webpage interaction remain open.

This historical implementation at `22789c6` used a fixed browser sequence. See the newer [agent-driven trials](#developer-preview-073-dev6) for current behavior.

## Reading the component assessment

The [README estimates](../README.md#where-we-stand) describe engineering maturity as of December 16, 2026. The local release run at `ceed6ce` passed all 14 requested suites, including eight live model probes, with 5 of 6 exact synthetic transcripts. A suite pass can mean a correct refusal or a scripted result. Use the [release profiles](../benchmarks/release/README.md) to interpret those counts. OSWorld has no reported score.

## Voice and screen review

**16 December 2026 · 0.7.3 preview · Apple Silicon · CPU.** Run `npm run bench:offline-voice` after `npm run voice:setup`. The original six-case replay still produced five expected outcomes. The new paced case played synthetic PCM through the same activity detector, Whisper worker and native session with a synthetic accessibility observation. Four provisional transcripts arrived. The first matching Save button mark was ready at 1,484 ms. The last nonzero audio block began at 3,940 ms. Zero actions were issued. The result measures semantic mark preparation, excluding device input, real AX/UIA lookup and display latency.

The first pipeline initialization in that run took 923 ms. The following five initializations took 17–25 microseconds each in the same process. These are decoder and worker setup times excluding microphone access. They cannot establish a sub-20 ms hardware startup guarantee.

**Vocabulary experiment.** Run `npm run bench:vocabulary` separately. The isolated recognizer uses the same six synthetic commands and five non-speech signals. Each decode has fresh state. No live provider or microphone is involved.

| English decoding | Normalized matches | False captions on noise |
|---|---|---|
| No prompt, shipped | 5/6 | 0/5 |
| Proposed vocabulary | 6/6 | 2/5 |
| Short noun list | 6/6 | 1/5 |

Both prompts resolved the synthetic “doc” confusion but produced words on modulated tones. Keep them out of the application. Include an intentional “dock” and naturally spoken corrections in the next human trial.

The Live regression previously rejected the first speech frame after 1.3 seconds of silence. The revised synthetic schedule accepts that frame, covers a short phrase and still rejects conflicting sources. The Mac fallback tests distinguish empty speech from recognition and authorization failures. Simulated focus tests with the normal controller cover stale identity, a bystander, input, title and geometry changes, and a monitoring gap. The WebView replay covers read-only labels versus text-only consent. These are not a hosted model test or a physical takeover trial.

## Offline voice replay

**16 December 2026 · Apple M1 Pro · CPU · development build · 0.7.2.** The Mac had no local English speech asset from Apple. The [synthetic replay](../scripts/bench-offline-voice.mjs) used the system Samantha voice at 170 words per minute. It bypassed the microphone and passed 20 ms PCM blocks to the actual activity detector, verified Whisper Base model, native worker and command parser. The document trial also used the actual native route and file writer. A test helper stood in for the Save click and folder selection. No audio, images or text went to a provider.

| Spoken request | Normalized words matched | Verified result |
|---|---|---|
| Create a document titled Meeting Notes with text Review the July metrics | Yes | Reopened the new .docx, checked title and paragraph, rejected a repeated save |
| Open a new doc in Pages | No | “Doc” was heard as “dock”. Clarification is appropriate. No launch or creation credit |
| Open a new document in Pages | Yes | Recognized the creation goal only |
| Replace Draft with Final in my presentation | Yes | Recognized the replacement intent only. Case still requires review |
| Make it wider | Yes | Recognized the window request only |
| Stop | Yes | Revoked the local speech generation |

**5 of 6** normalized word matches and expected outcomes. Normalization ignores capitalization and punctuation. The replay harness requires the document and Stop trials and at least four expected outcomes. Passing that harness is distinct from passing the full set or M1. A separate three-voice decoder experiment using 11 synthetic English requests per voice produced 25 of 33 normalized matches. All three misheard “doc” and matched “document”. These small controlled samples cannot predict human accuracy.

One six-case run after enabling optimized model hashing measured 490–957 ms for verification and decoder startup and 103–157 ms from feeding the final synthetic block through result processing. The earlier development run measured 1,351–1,833 ms for startup. These measurements exclude live microphone startup, speaking time and wall-clock silence detection. They do not establish real-time response or end-to-end task latency.

The first Windows build of 00ee39a failed at compile time because pre-generated Whisper bindings assumed incompatible C structure layouts. The build now generates target-specific bindings. The standalone decoder package contains no desktop, microphone or network client dependencies.

The detector tests check noise, clicks, the initial block, silence, bounded memory and recovery after overflow. The worker tests hold back a recognition result across a new onset, reject stale words and errors, and retire stalled capture. Windows conversion and queue tests use synthetic input. Real microphone permission, accent, noise, device loss, timing, visual feedback and takeover still require [hardware trials](../ROADMAP.md#todos-for-human-and-hardware-review).

## Local document copies

**16 December 2026 · 0.7.1 preview · packaged Mac app · typed input · synthetic files.** The operator entered each replacement, selected the source in the native picker, checked the preview and chose the destination folder. Skydive edited the file, published one copy and checked its bytes. The [independent reader](../scripts/verify-document-copy.py) confirmed the original file bytes, logical paragraph text, run formatting, package structure and all other decompressed parts. Both unedited controls failed as expected.

| Original | Requested change | Verified effect | Preserved |
|---|---|---|---|
| Deck.pptx | Replace Draft with Final | 3 matches on 2 of 3 slides, including one across formatted runs | Original and 17 other parts including the speaker note containing Draft |
| Memo.docx | Replace Draft with Final | 3 body matches including one across formatted runs | Original and 4 other parts |

A UI test session reset delayed the first Word selection past the five-minute limit. The host refused the stale result. Resubmitting the preserved request and choosing the file again succeeded. There were two successful edits and one expired picker attempt. No provider, Office automation, personal document or microphone was involved.

LibreOffice rendered the actual originals and copies as three presentation pages and one document page each. Render comparison at 144 dpi found changes only on the edited lines. The unchanged third slide was pixel-identical. This evidence is limited to these fixtures. Native Microsoft Office compatibility, different templates, Windows picker behavior and spoken interaction remain separate tests.

The automated suite also reopens a new blank .docx and requires one empty paragraph, three expected package parts and no added metadata or macros. It exercises authored text escaping, stale source and approval, cancellation during staging, a late name collision and an unresolved receipt. [Reproduction instructions](document-copies.md#reproduce-the-benchmark). Saved copies do not count toward the unsaved Pages task.

## B10 document request

Run `npm run bench:b10` for the [Pages acceptance matrix](first-task.md). On 16 December 2026 a deliberately failing WebView smoke assertion at 65ddd5f submitted `open a new doc in pages`. The real launcher took the `launch_application` branch once with the candidate `a new doc in pages` and zero planner or Live requests. The smoke host simulated that launch. No application was actually opened. The replay counts attempts to enter outbound paths at the IPC boundary.

With the new router the same desktop smoke test requires a retained draft, **Open Pages only**, **Cancel**, no launched app and no outbound request before the choice. A control request, `open Pages`, still routes to a simulated single launch. Separate native tests cover alternative app names, typed or transcribed requests, invalid model outputs, missing installations and stale proposals. The same goal enum is used by the local classifier and supported model proposals. A scoped local microphone can decline cross-app requests. This is routing coverage only.

An independent [document checker](../crates/computer-use/src/document.rs) compares the baseline, observed process, new document identity and untouched existing work. Its fake desktop exercises a separate action log, launch-only failure, restored editors, duplicate effects, tabs, stale observation, wrong focus and controller reconciliation. These simulations use synthetic identities and no user documents. They do not demonstrate that any specific OS adapter can yet supply the required evidence.

The original 0.6 request was interpreted as an application lookup. There is no verified new-document result. Report routing, app visibility, verified creation, guidance, fallback and failure separately. Use the [roadmap TODOs](../ROADMAP.md#todos-for-human-and-hardware-review) for pending device and first-use checks. A synthetic replay cannot satisfy the spoken gate.

The [native task runner](../apps/desktop/src-tauri/src/session/document.rs) adds nine deterministic cases. They cover a launch that already created the blank editor, a sequence of separate focus, New and Blank permits, unsafe defaults and changed targets, two Stop and late-result cases, temporary foreground loss, conflicting receipts, a warm tab with existing unsaved work, and duplicate editors. The simulated host uses the production controller. None of these cases posts input to a real editor.

**16 December 2026 · Apple Silicon · read-only inventory.** A separate disposable AppKit process displayed one synthetic text area and a File menu with Command-N and Shift-Command-N. Six initial attempts timed out without a verified foreground match. After opening the fixture through Finder, three consecutive probes each counted two AX window objects, three menus, one enabled Command-N candidate, one writable text area, zero sheets and zero tab groups. The sample had a single visible editor. Window counts cannot establish document identity. This diagnostic issued zero actions. No Pages documents were involved.

## 0.7 compact desktop entry

On this Mac the first non-smoke startup exposed a missing Swift concurrency runtime search path. The build now links the system Swift runtime and the Mac smoke test constructs the real panel before exposing the composer. A manual packaged run displayed one accessible request button. Clicking it opened a 460 × 66 point field. Entering the original B10 sentence produced the explicit partial choice. Cancel preserved the sentence, issued no launch and collapsed back to the symbol on request.

Synthetic speech tests cover final-only delivery, duplicate and stale events, onset revocation, full queues and mute. These results do not measure speech accuracy, hardware latency or an actual voice session.

Hosted builds of 8212f02 passed on macOS and Windows. The Windows smoke check at that revision skipped the native popup. The next check constructs the Win32 symbol, verifies visibility, hides it and requires a 44 DIP square after restoration. The keyboard shortcut now makes its Stop decision from the native session even when the symbol is hidden.

Foreground tests on 16 December 2026 cover ambiguity, stale turns, changed title, reused ID, target motion, bystanders, input takeover, expiration, command substitution and repeated confirmation. The WebView checks that setup and cancellation preserve the draft with zero actions or outbound attempts. These are synthetic checks. Automatic focus return and real spoken input still need device trials.

The [hosted run for bd8806f](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49722866220) passed the Mac and Windows jobs, including the native popup lifecycle check. On Apple Silicon the packaged app displayed the small symbol, microphone off. Typing `wider` with Accessibility unavailable showed only the relevant access review. Cancel retained the request and left system access unchanged. The Pages offer and cancellation also worked in this build. A separate on-device availability check reported the US English recognizer configured but local recognition unavailable. No audio was captured.

The review replay checks that “Why is format not available?”, “I see no ruler”, “Point to the Save button” and “Find the Share menu” stay eligible for reviewed guidance. A paired label like “Toggle Show and Hide Sidebar” is one literal target. It still has to resolve to one eligible native control. A second action, negated launch or malformed label fails closed.

On this Mac a read-only check found 13 English regions advertised by the speech framework. None reported on-device recognition support. Discovery and locale selection tests do not qualify a microphone session.

The handoff regression allows a single pointer movement of at most one point in the first 110 ms of a Mac confirmation, only while the composer still owns the review. A click, key, scroll, drag, larger motion or additional movement cancels. After the composer yields the host checks the original target for up to 1.2 seconds and requires 350 ms of quiet input. Tests cover the initial transition, a bystander, secondary input, lost focus, missing monitoring and timeout. These limits are implementation choices. Real trackpad and focus timing remain unmeasured.

The native voice replay routes a final question with no renderer, rejects a stale final and invalidates the sharing choice on a newer speech onset. A synthetic foreground confirmation binds one command and cannot authorize a planner request. The Mac button test uses offscreen events to check release outside, token replacement, withdrawal and replay. WebView smoke checks restore a hidden decision, reject automatic focus and remote calls, then count one explicitly approved text request against a fake planner. The tests use no microphone or real provider.

## 0.6 control and media checks

The Mac test used two real processes and typed commands against synthetic data. The initial trial found an opening-window race and a checkbox change whose result was uncertain. The revised launcher retries only the new window observation. A press has a bounded messaging timeout and requires a fresh independent read. It is never repeated on a lost reply.

The [manual sequence](local-assist.md#mac-first-action) then verified Show details on, refusal of resize-only Undo, general Undo off, Compact and Comfortable. The synthetic Share publicly box stayed off. The four host permit-to-readback samples were 292, 394, 292 and 293 ms on this Mac. Foreground timeouts also occurred and issued no press. These timings exceed the 150 ms target. This is a scoped control test with manual focus and synthetic documents. It does not qualify arbitrary app settings or spoken operation.

The replay suite uses 20 ms blocks of 16 kHz audio. A 250 Hz tone at RMS 900 after 400 ms at RMS 2400 and 600 ms of silence previously missed the next onset. It now interrupts on the first block. Rejected timestamps cannot teach the detector a new noise floor. A frame cached at 500 ms cannot consume the frame budget for speech at 1000 ms. Separate tests exercise cumulative changes, pointer expiry, revoked transport permissions and ambiguous guide rectangles. Real speech quality, echo, physical timing and hosted Live sessions are still outstanding.

## 0.5 build checks

The [b516790 run](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49628331860) completed on 16 December 2026. Both jobs compiled the desktop app, ran the shared replay and checked the actual WebView. Each reported 25 passing Node tests with one explicit TODO for real supervised billing. Two opt-in provider tests remained outside the default desktop suites.

| Host | Additional observations | Open checks |
|---|---|---|
| [Apple Silicon](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49628331860/job/152842204773) | 31 workspace and 48 desktop Rust tests passed. PDFKit generated the billing evidence and the isolated recovery trial passed. Speech readiness and synthetic frame conversion ran without audio capture. | Recognizer availability, actual speech, visible ink and physical takeover. |
| [Windows x64](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49628331860/job/152842204271) | Both native probes ran in their own test processes. UI Automation isolated the intended control. The resize result was `foreground_resize_and_restore`. | End-user Windows desktop with varied DPI, permissions and monitors. No Windows voice or file selection claim. |

The earlier Windows driver trial at d70a184 was unable to acquire foreground. The following run obtained it by letting the disposable app request focus for itself. No existing application was activated by the driver. The passing result came from the full positive branch, including refusal on a background window, rejection of a stale frame, final cancellation checks and a verified inverse.

## Assist replay

Run `npm run bench:replay` to repeat the [Rust integration test](../crates/realtime-session/tests/assist_replay.rs). It feeds synthetic PCM through the media timeline, schedules late completions around the real controller and exercises an in-memory window. It has no device or model dependencies.

| Experiment on 16 December 2026 | Observed outcome |
|---|---|
| A voice onset supersedes a worker already holding a permit | With the last dispatch check, 0 of 128 obsolete effects ran. Removing only that check in the fake driver allowed 128 of 128. |
| A row moves before authorization in 64 cases and after authorization in 64 | Using the old location would pick the wrong row in 128 cases. Re-resolving the target led to 128 correct selections. |
| Readback is absent or stale after that selection | The controller blocked all 128 dependent actions. Fresh evidence confirmed 96 and identified all 32 intervening user changes as mismatches. |

These are deterministic schedules. The benchmark reports hardware latency as null. The negative control demonstrates why checking only at authorization is insufficient. Never run the unguarded variant on a native driver.

## Voice ordering

The host tests inject recognition events directly into the speech queue. Hold the receiver, deliver a final Stop, then another onset. With both a full queue and free space, Stop must prevent all later dispatch. A second test lets a correction be superseded before the host can process it. The skipped utterance must consume the opportunity to say “select it”. This measures ordering only. Run `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml session::assist`.

## Correcting a moving list

The 0.5.0 development app on Apple Silicon ran a typed sequence against the independent Reports process. “Find the second report” resolved Green. The tester pressed Reorder and the new first row was Blue. “Wait, the blue one” updated the guide. Neither guidance turn received a permit. “Select it” selected Blue once. A subsequent repeat refused to act. The external scorer also verified the 580 to 660 to 580 point width sequence with Blue still selected. The observed permit-to-readback samples were 169, 400 and 348 ms respectively.

Run the [correction steps](local-assist.md#correct-the-target) in the existing task fixture before widening and undoing. Its state trace is scored by `npm run bench:m1 -- .local/task.jsonl`. The local trace prints turn phases only. Automated tests also cover whole-word collisions, changed scope, expiry and duplicate labels. Real microphone correction and visible tracking latency remain unmeasured.

## Windows control discovery

On a Windows desktop run the following after the shared Rust tests. CI invokes the same isolated test on Windows.

~~~sh
cargo test --locked -p skydive-computer-use --lib -- --ignored --exact windows::uia::tests::native_selected_window
~~~

The [native fixture](../crates/computer-use/src/windows/uia/tests.rs) starts another process with two nonactivating windows. Only the target's Continue button may be indexed. Exclude the decoy button, a static label, an edit box and a password field. Close both windows and require a stale query to return no data. The [Windows hosted test at 9fa0c49](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49624901545/job/152829900963) passed on 16 December 2026. This confirms the limited synthetic scenario. Test physical DPI, permission loss, overlay placement and real app differences separately on hardware.

## Synthetic certificate evidence

On 16 December 2026, `npm run bench:certificates` read two generated PDFs with macOS PDFKit. Both file orders returned the same six facts, including the registered address on page 2 of the registry document. Each fact carries the SHA-256 of its source bytes, page, extracted text line, issue and expiry dates and method. The reader compares at a fixed test date. These are one valid document pair in two orders, not two independent companies.

All 15 negative batches returned no usable fields. Cases included conflicting address, entity and ID, duplicate ID, missing address or file, expired, future and invalid dates, locked PDF, scanned and mixed pages, extra instructions, excess pages and a symlink. The harness accepts no path arguments and checks both granted filenames through file descriptors in a private temporary folder. The narrow ASCII field template cannot authorize private document processing. [Reader and fixture](../scripts/billing-fixture).

## Scanned identifiers

On a Mac with Vision revision 3 run `npm run bench:ocr`. This optional [experiment](../scripts/billing-fixture/OCR.swift) creates three raster-only PDFs in memory. It verifies that PDFKit sees no selectable text, renders each page, then records recognized lines, confidence, normalized boxes, page and file digest. It compares the result against the generator's ground truth. No private inputs are supported.

| Source ID on 16 December 2026 | Recognition on the test Mac | Disposition |
|---|---|---|
| `T-001` with zeros | `T-001` | Blocked for human review |
| `T-O01` with a letter O | `T-001` with confidence 1.0 | False agreement, blocked |
| Unreadable raster | No lines | Blocked |

Five repeat runs produced identical JSON. This demonstrates a possible error on one device and one font. Recognition can vary across systems. The safety condition is that every OCR result remains blocked even if it matches another file exactly. The ordinary cross-platform suite also changes a valid digital source to OCR at full confidence and checks that it loses eligibility.

## Windows resize

On an isolated Windows desktop, run the following native test.

~~~sh
cargo test --locked -p skydive-computer-use --lib -- --ignored --exact windows::resize::tests::native_resize_and_restore
~~~

The [test](../crates/computer-use/src/windows/resize/tests.rs) creates a separate process with a foreground window and a second window. It exercises cancellation between checks, one 80-pixel increase, stale geometry rejection, restoration, the unchanged second window and a stale handle after exit. The strict test above fails if its own new window cannot obtain focus. The first hosted trial at d70a184 hit this condition before any resize. The fixture now requests focus once for its own target. The production driver never activates a window. The hosted probe reports one of two distinct receipts. `foreground_resize_and_restore` exercises the full test. `background_refusal_only` requires two independently observed background windows, two rejected requests and unchanged geometry for both. Only the first receipt can support a resize claim. CI fails if neither receipt is returned or any other assertion fails.

## Finder file identity

The Mac test `cargo test --locked -p skydive-computer-use finder_binding` uses two temporary folders with the same last component and same visible filename. It checks both native URL and string representations, rejects links and remote URLs and detects replacement at the same path. A missing identifier blocks the action. The driver checks the selected item's identity during preparation, just before the single AX write and on readback. The host also checks the reference lifetime on the driver's final cancellation check. These are metadata and ordering tests. A file system change and an AX write cannot be made atomic.

## Native Assist trial

**16 December 2026 / macOS 26.6.2 / Apple Silicon / packaged debug app / no model.** [Reproduction](local-assist.md#reproduce-the-independent-test) uses a separate AppKit process with synthetic data. The operator requested actions through the launcher and returned focus. The target recorded its own changes. No operator selected the row or resized the window. The final run followed the input, stale-turn and receipt fixes.

| Trial | External evidence | Interpretation |
|---|---|---|
| Reorder, select, widen, undo | Blue Report moved from third to first. Its selection replaced Amber Report. Width changed from 580 to 660 pt and back to 580 pt. Height stayed 448 pt. | Two clean typed runs, including the final package. One earlier exploratory run included an extra resize during a late Stop attempt. The strict scorer rejected that run. Its Stop timing was unavailable. |
| Pending cancellation | Separate run. Submitted "wider", pressed Escape in the launcher and returned focus to Reports. The host recorded start and retirement 14 ms apart, with no permit. The target recorded zero changes. | One pre-dispatch cancellation. This interval starts at command creation. It cannot measure input-to-freeze latency. |
| Target calibration | Separate run. The fixture recorded 100 alternating 40-point displacements without changing selection, order or size. | Validates movement generation only. No ink latency measured. |

In the final typed run, elapsed times from host permit to verified readback were **210 ms** for selection, **310 ms** for widening and **420 ms** for Undo. The previous clean run took 229, 349 and 347 ms. These intervals include driver validation, the AX write and readback. They exceed the 150 ms goal for that path. The intentional 750 ms preview and any focus handoff come before the permit. These are individual samples, insufficient for a percentile.

The desktop tests include 100 synchronized caller and cancellation trials, stale IPC, late receipts, lost frames, delayed recognition and changed targets. The scorer allows intermediate AppKit animation sizes only along a monotone path with both exact endpoints. It rejects extra effects even if later reversed. No live microphone session, physical takeover distribution or end-to-end spoken task has been scored.

### Finder and TextEdit

**16 December 2026 / same Mac / typed Assist / synthetic local text files.** These were separate trials with deliberate window selection, not the M1 spoken handoff.

- **Finder.** The initial name lookup refused a valid file. Finder exposed an extra single-cell row above four real file rows. The revised driver requires the Finder content list and a filename field bearing a URL attribute. It excludes the structural row and never uses the sidebar. With Green selected, "show me the second report" resolved Blue Report.txt without changing the selection. "Select Blue Report.txt" then produced an independently observed single selection of Blue in Finder. Permit to verification took 264 ms. A subsequent partial-name attempt retired without a permit. The guide result checks which name was resolved. No timing or position of actual ink was measured.
- **TextEdit.** Three focus attempts expired without a permit before the native launcher brought the document to the foreground. A separate width request and Undo were verified at 656, 736 and 656 points. Independent window screenshot dimensions were 1312, 1472 and 1312 pixels wide at a constant 844 pixels high. The synthetic text was unchanged. Permit to verification took 290 and 292 ms. The timeout message now identifies the missing foreground handoff.

No existing documents or billing credentials were used. General speech recognition, physical takeover rates, permission loss and cross-app continuation remain unqualified.

### Voice readiness and negative controls

On the same Mac, the Apple recognizer reported no on-device US English support. Opening Assist in the packaged app showed the missing-language explanation, requested no microphone permission and disabled voice. A third independent typed run still selected Blue after reorder, widened and restored the window. The three permit-to-verification samples were 264, 316 and 357 ms. This is a successful fallback test and an unavailable speech trial. No microphone was enabled or language asset installed.

An additional Finder cancellation before dispatch left Blue selected. Reversing the list sort changed the resolved second file from Blue to Green on the next guide request while Blue stayed selected. The folder view was restored after testing.

The Mac CI job runs [speech readiness checks](../scripts/voice-readiness.swift) for bundle requirements and transcript completion without media permissions. When hosted Apple Silicon jobs cannot acquire a runner, maintainers can run `gh workflow run benchmarks.yml -f intel_only=true` for the same checks on a standard Intel Mac. This separate run has no release artifact and does not certify ARM hardware.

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

The packaged Practice smoke test intermittently lost window visibility during the simulated square edit. The diagnostic showed one verified step, a paused editor and a hidden window. The isolated smoke process now injects visibility loss and Stop separately after the native controller arms a step. Both must pause with zero verified effects. The normal editor still pauses on a real visibility change.

The test directly exercises the WebView's JavaScript and native IPC. It checks the presence of drawn paths and state transitions. It does not perform pixel matching, drive an external mouse, interpret speech or test a real third-party app. Smoke mode uses a shortened practice delay. The source development bundle also passed signature verification after extraction and a local native smoke run on Apple Silicon. Windows evidence is from a hosted x64 runner. Personal hardware, installer UX, publisher signatures and consumer release remain separate milestones.

## B05 · Launch routing and application isolation

On 16 December 2026 the first manual `open Calculator` trial in bd8806f resulted in an unresolved launch. A separate check found a running Calculator with a real window. The operator checked it and resumed. A second, warm attempt returned a verified launch. The first miss could reflect timing or foreground changes. Neither cause was established. The previous loop tried 20 observations separated by 100 ms waits. The revised code checks the same receipt for up to five seconds, with more frequent early observations and cancellation checks during waits. It never resends the launch. A blocking OS query can itself overrun that budget. A late result keeps the outcome unresolved. Synthetic tests include a window arriving at 3.2 seconds, no window, a late query, and Stop during backoff. These tests do not measure real startup latency.

Run `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml`. Tests cover exact command parsing, mixed case, multiword names, blocked paths and shell-shaped input. A macOS-only fixture checks absent, matching and duplicate bundle names. No actual app is launched by these tests. The WebView smoke test submits invalid input and a simulated “open notion” request before opening the separate practice editor. Failures in either step fail the smoke test.

Manual macOS check with 0.1.1 on Apple Silicon — entered `open notion` in the packaged native launcher and pressed Return. Notion went from absent in the running-app list to running. That is independent evidence of this launch. The application itself reports only that it requested launch. This result does not validate opening apps on Windows, manipulating Notion content or general instruction following.

## B06 · Historical 0.2.1 preview (retired in 0.3.0-dev)

The 0.2.1 preview exercised a blocking REST planner, static-preview visual alignment (`benchmarks/align.test.mjs`), and a loopback-verified Notion private page adapter ([hosted run](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49561082299)). On 2026-12-15, an opt-in GPT-4.1 mini vision probe placed the estimated point at (895, 160) on a 0–1000 grid inside the [synthetic Export PDF button](../benchmarks/fixtures/export.jpg). In `0.3.0-dev`, the hardcoded Notion REST route was retired per [ADR 04](architecture.md) so the core runtime focuses on M1 native window guidance; `benchmarks/align.test.mjs` and `scripts/vision-test.mjs` remain active for pixel-fallback validation.

## B07 · Native and realtime contract checks

The root suite tests controller permits, rejection across controller instances, window PID reuse, negative screen coordinates, held Escape, independent launch readback, cursor history, speech onset and provider frame pacing. The desktop suite covers cancellation and delayed stream frames, schema restrictions, malformed data, session reconciliation and a local WebSocket peer. Run the [charter commands](../AGENT.md). A separate synthetic audio test on a Mac needs no microphone.

~~~sh
swiftc -swift-version 5 -parse-as-library apps/desktop/src-tauri/src/voice/Microphone.swift scripts/voice-conversion.swift -o /tmp/skydive-voice-check
/tmp/skydive-voice-check
~~~

In the development run, two seconds of synthetic 440 Hz audio at 16, 44.1, 48 and 96 kHz yielded 100 mono chunks of 320 samples each. This verifies conversion and framing only. The WebSocket test uses local synthetic data and checks setup, audio, JPEG, guide tool acknowledgement and termination. There is no real customer audio, cloud service, host input or external app in that test.

The opt-in synthetic GPT-4.1 mini image probe on the 0.3 planner returned a center of (894, 105) in normalized coordinates on the Export PDF fixture. It exercises the compatible chat path. It is not an OpenAI Realtime or Gemini Live measurement. The M1 gate still requires real spoken corrections, external state checks and hardware timing.

## B08 · Responses planner

**Measured 2026-12-16.** Two GPT model routes provided by Kie were tested with the same synthetic inputs through the native Rust planner. No account pages, files from a company, real screen images or real audio were supplied.

| Requested model | Find Format | Correct to the other control | Export button center, normalized | Image trial elapsed |
|---|---:|---:|---|---:|
| gpt-6-1-terra | 8,421 ms | 6,545 ms | (882, 141) | 18,538 ms |
| gpt-6-sol | 6,982 ms | 8,559 ms | (882, 141) | 14,207 ms |

Each route passed both synthetic semantic steps and located the button inside its true bounds. The two-turn test uses an in-memory control list, reverses element order, increments the revision and sends the prior turn as history. It scores the selected ID. It cannot demonstrate the ability to click, understand speech or interact without supervision. Timings for these two requests measure time through final validation. The image timings include test process startup. The two model tests overlapped and the sample is one successful pass per route. Do not rank providers by these numbers.

Both initial image attempts were rejected. The diagnostic replay exposed an extra metadata event in the stream. A regression test now covers that event. It is ignored as metadata only. Required final validation, rejection of truncated and failed responses, and the ban on image-authorized actions remain in force. The successful image replays above followed that change.

To reproduce after setting the [private planner environment](models.md#responses-planner), run `npm run bench:planner`. This explicitly opt-in check can bill three requests per model. First the bundled synthetic image is submitted. Then the text test checks both turns without launching any application. Existing `bench:text` and `bench:voice` use the separate Chat Completions fixture. Do not use those scripts for a Responses-only provider.

## Benchmark reporting contract

Report adapter, OS, hardware, model, cold/warm state, time of initial speech, first correct mark, first external effect, last interrupt, last stale dispatch, readback, task success, data sent and costs. State how clocks were aligned. Publish anonymous numeric event traces only for consented fixtures. Compare all attempts including dropped requests. Distinguish actual provider success from loopback, hosted builds from physical qualification, and a window focus change from verified document state.

**Localized macOS launch regression.** In a packaged Apple Silicon test, the typed command `open Calculator` opened the app but name-only verification returned unknown because the window owner was localized. The corrected build compared the frontmost application bundle with the actual resolved path and checked that its PID owned a visible window. Repeating the same command on the running app produced the verified result. This checks application launch and focus only.

## B09 · Supervised billing scenario

Run `npm run bench:billing`. The [workflow contract](company-billing.md) is a set of required outcomes for M2 through M4. Its synthetic trace evaluator covers evidence conflict, pre-autosave approval, private handoff, exact-message binding, restart reconciliation, an incorrect account, wrong reminder time and partial invoice correction. The [sandbox](../benchmarks/billing-sandbox/run.mjs) additionally launches separate Node processes, writes an operation digest before a simulated submission and tests real process exits. Run `npm run bench:recovery` on either platform using fixed evidence. On Mac run `npm run bench:billing:mac` to start from generated PDFs, require the exact expected source spans and verify every invalid batch is blocked before submission.

| Forced exit on 16 December 2026 | Observed service state | Result after restart |
|---|---|---|
| Before mock submission | No receipt | Missing or unavailable evidence kept the request locked. Definitive absence plus a new simulated approval permitted one submission. |
| After mock submission, before recording success | One matching receipt | Recovery recognized the existing request. Zero duplicate submissions. |

Both trials left A1 and A2 pending and read back a simulated reminder for 09:00 in Asia/Shanghai on 18 December 2026. Tests independently checked corrected invoices, wrong account, tampered payload, changed time, mismatched device and a temporary outage after completion. No real alert, email, service call, credential, OS billing permission or account was involved. This single-worker, file-backed simulation does not test encrypted persistence, competing writers, machine power loss or live account handoff. The billing release gate remains open for testing only.

## Model-first planning

16 December 2026 · Kie Responses · synthetic desktop · no desktop actions. The ignored Rust test `live_intent` sent three independent tasks per model. Both returned Safari for “open browser” with Safari declared as default, CreateDocument for “open a new doc in pages” and Google Chrome for “帮我打开谷歌浏览器”. Total wall time per request includes provider and transport latency.

| Model | Browser | Pages | Chinese launch | Mean |
|---|---:|---:|---:|---:|
| gpt-6-sol | 7.10 s | 7.15 s | 7.20 s | 7.15 s |
| gpt-6-1-terra | 6.30 s | 8.04 s | 6.95 s | 7.09 s |

Keep the configured Sol profile. One pass per prompt provides little evidence of a speed difference. Sol also passed the two synthetic `live_correction` turns in 7.02 and 7.81 seconds. These measurements preceded final prompt and validation adjustments. The offline WebView replay uses fixture proposals and tests review, cancellation and disclosure. Legacy parser replays are historical controls. Neither suite establishes microphone accuracy, OS default discovery, app launch, document creation or the M1 release gate.

## Typed desktop tools

16 December 2026 · Kie Responses · `gpt-6-sol` · synthetic controls and image only. These are single runs of the ignored Rust provider probes. No private window, physical input or application mutation was used.

| Probe | Observed result | Elapsed |
|---|---|---:|
| `live_row_tools` | Two guide IDs followed the second report and the corrected Blue Report after reordering. Only the third request proposed `select_row` for Blue. | 20.29 s across 3 calls |
| `live_inspect_tool` | Requested `inspect_control` for the observed checkbox. A synthetic off result led to a toggle on the same ID. An on result led to a text answer. | 19.93 s across 3 calls |
| `live_vision` | Export PDF estimate centered at (882, 141) on the 0–1000 grid inside the synthetic target. | 22.58 s |
| `live_intent` | Returned the exact synthetic default Safari, a Pages document goal and Google Chrome for a Chinese request. | 15.93 s across 3 calls |

The Mac Samantha and Whisper replay matched 5 of 6 normalized transcripts. The short Pages request differed. Five finals reached the disclosure boundary and Stop latched locally. A fixed document proposal saved and reopened successfully. These separate checks do not demonstrate a spoken task completed by a live agent. The older grammar and provisional ink scores are historical.

Run `npm run bench:offline-voice` for synthetic recognition and `npm run bench:b10` for the effects-disabled desktop replay. Paid tests require an explicit private process profile and consent. The conditional control test supplies synthetic states, so a real paired Reports run remains open.

## Selected window return

The native test `selected_return_needs_the_exact_invocation_and_current_review` covers a selected foreground window, a consumed review, a changed process, handle, title, application, geometry and a revoked handoff. Geometry can change for read-only observation. Returning focus requires the original bounds. The original candidate stays in the session during planning so a blur can retire it. The foreground checker revalidates the target after the composer yields. A manual switch remains available when no eligible foreground match was captured. These are deterministic tests. Verify actual focus return with a disposable editor on both hosts.

## Verified launch continuation

The synthetic Kie Responses probe `live_sales_launch` used the original browser → sales report → Word request. The first call chose Safari from the fixture inventory. With a synthetic verified launch and two report controls, the second chose yesterday’s ID for guidance. Both calls took 12.66 seconds combined. No browser was launched, no report was fetched and no Word file was written in this probe.

The native continuation tests reject ambiguous or absent windows, missing or unknown results, stale turns, expiry, duplicate approvals, changed requests and a second effect. The WebView smoke test checks that the named review transmits nothing until clicked, rejects an edited draft and submits only once on double-click. The follow-up rechecks the process, handle, app and title before disclosure and validates the controls again before presenting guidance. Pinned OSWorld scoring remains separate.

## Visual report to Word

The [North Pier fixture](../benchmarks/sales-report/index.html) shows a December 15 close generated on December 16, 2026. The first Kie vision request timed out at 45 seconds without a save. A new request under a 90-second image budget finished in 18.79 seconds. Text requests keep the 45-second limit. Neither path automatically resubmits.

The live model returned 300 orders, $31,500 gross, $1,500 in refunds, $30,000 net, 20% net growth and $18,000 from Online. The test simulated the draft choice and folder selection, used the native write path once, then [reopened the Word package](../benchmarks/sales-report/check.py). The independent scorer checks paragraph equality, expected fixture values and negative controls. It does not score general summary quality. The browser and screenshot tests are separate and did not run as one unattended desktop task.

The WebView test exercises the draft handoff and double-click suppression. Rust tests cover a missing or expired answer, new turns, Stop, invalid names, lost review authority and repeated saves. See [how to reproduce the case](../benchmarks/sales-report/README.md).

## Relative report dates

The two-call synthetic browser test now uses December 15 and December 16 labels and a December 16 task clock. The request contains only the relative date. Kie selected the December 15 control. The scenario-specific example was removed from the planner instructions before this run. Unit tests check year rollover, both March boundaries and retention across the launch review. Unavailable local dates stay absent. Text-only spoken questions and read-only speech guides omit calendar data.

The independent screenshot probe with the same task clock returned a disallowed file proposal. Native validation rejected it before draft creation. This was a model routing failure, with no file or permission created.

## Read-only vision planning

The same relative-date request previously produced a blocked file proposal. With the read-only instruction set, the Kie Responses probe returned the December 15 summary in 25.17 seconds. The test created a Word document through simulated review and picker choices, reopened it and verified the text, fixture date and figures. Online led at $18,000. Net sales rose 20% to $30,000 from $25,000. A separate Export PDF localization probe landed at (882, 141) on the 0–1000 grid in 39.85 seconds. These single runs measure neither interactive latency targets nor general accuracy.

The native regression enumerates prohibited image proposals with valid-looking arguments. It checks that the visual instructions omit each action and that validation independently refuses every one. Both Responses and Chat Completions select the instructions from the actual attachment state.

## Version benchmark reports

The [release runner](../benchmarks/release/README.md) gathers both locked Cargo suites, the JavaScript checks and the real WebView in smoke mode. Negative controls cover removed tests, missing receipts, incompatible profiles and interrupted reports. A local Mac rehearsal recorded 28 JavaScript passes and one TODO, 55 core and 138 desktop Rust passes, plus WebView smoke. Six synthetic speech fixtures reached handoff or Stop, and five transcripts matched exactly. A speech handoff gives no credit for subsequent desktop effects. Hosted artifacts and physical desktop checks remain unverified.

## Isolated browser recovery

On this Mac, a Playwright-driven Chrome session loaded a private synthetic archive with three dates. The [driver](../benchmarks/browser/driver.mjs) changed the order and IDs after the first proposal. The [controller](../crates/computer-use/src/browser.rs) rejected the stale review before dispatch. Kie Responses received the new labels and IDs, then the host allowed one click. The test independently checked December 15, captured the resulting live page, sent that capture to the read-only planner and verified the generated Word package. The three-call live run took 50.79 seconds. The [sales checker](../benchmarks/sales-report/check.py) confirmed 300 orders, $31,500 gross, $1,500 refunds, $30,000 net, 20% growth and $18,000 Online.

User approvals and folder selection were simulated. The archive was intercepted in memory, used no account, and received no real sales data. The offline version uses scripted planning and summary text, exercises the same Chrome link change, click and capture, and checks the file independently. A missing or wrong-tab receipt cannot be retried as a fresh navigation. No general browser privileges were added to the desktop composer.

## Bounded guide recovery

The [native recovery loop](../apps/desktop/src-tauri/src/session/continuation.rs) has a two-proposal limit. The deterministic tests require a single call on stable controls and the new ID after one reorder. They reject a second drift, ambiguous IDs, disabled controls, revoked access, Stop, missing results, scope changes and an attempted launch. The release suite pins the recovery and failure cases. The optional live launch probe swaps two dates during guidance. It scores the final ID only. It is distinct from the real isolated Chrome navigation trial.

## Conditional control planning

December 16, 2026 · Kie Responses · GPT-6 Sol · three synthetic states of the Reports controls. One request asked the agent to check Comfortable first and only enable Show details if needed in that view. The model chose the control IDs without being given their states. The host checked each read against the observation. The test issued no input or permission and never opened a real window.

| Initial state | Distinct checks | Model calls | Result | Wall time |
|---|---:|---:|---|---:|
| Comfortable, details off | 2 | 3 | Proposed changing Show details, pending approval | 18.67 s |
| Comfortable, details on | 2 | 3 | Answered without a change | 18.45 s |
| Compact, details off | 1 | 2 | Stopped after checking Comfortable | 15.17 s |

The full live probe took 52.29 seconds. These are individual observations, not latency targets. Offline tests cover early termination, repeated and excess reads, changed evidence, a missing observation, Stop, and a substituted target. The WebView displays the host observations as plain text and clears them when the review ends. The full release profile now includes this probe under `--live`. The earlier 14-suite report predates it.

## Conditional demo replay

The [one-file demo](../benchmarks/brain/index.html) replays the three conditional trials above. Save it locally and open it, or run `npm run demo:brain` from the checkout. The default playback is 5×. Choose **Actual speed** for the recorded intervals, or **Show result** to skip ahead. It displays observations and decisions only. It uses no credentials, microphone or desktop control.

For a fresh paid run, configure the [planner](models.md#responses-planner) and use `npm run demo:brain -- --live`. This builds the desktop tests before loading credentials into the selected test process. Each of the three synthetic cases can make up to four calls. A failed probe leaves earlier recordings unchanged. A successful run writes a new standalone file under `local-results/brain/`. Add `--no-open` to print the path without starting a browser.

A second Kie run on December 16, 2026 reproduced the three decisions in 17.78, 19.15 and 11.00 seconds respectively. Both recordings passed Chrome playback checks at 390 and 1,120 pixels wide. No run issued desktop input. The [paired sample procedure](local-assist.md#mac-first-action) is a separate test.

## Reviewed window sequences

A live two-call Kie probe chose a resize, then selected the new Blue Report ID after a synthetic resize and row swap in 10.91 seconds. Approvals and desktop evidence were simulated. The native tests exercise one-use receipts, the original goal across a history-length boundary, late settlement after Stop, duplicate tools, wrong targets, denied permissions and the step limit. A repeated, failed or unresolved effect never gets automatic retry credit.

## Human interaction replays

All 12 [launcher cases](../benchmarks/interaction/README.md) passed on this Mac. Playwright used the actual launcher in Chrome with a simulated native bridge. The test controls when the model replies and when device results arrive. It checks exactly which requests and approvals crossed that boundary, including a Blue reply deliberately arriving after the corrected Green reply. The release scorer rejects missing, duplicate, skipped and unfinished cases.

A separate three-call Kie probe took 14.45 seconds. It proposed widening the window, followed the updated Blue ID after a simulated verified resize and row swap, then responded to “Wait, just point to Green Report instead. Leave the selection alone.” with a guide for Green. No actual selection was performed. This tests model steering separately from UI cancellation and controller settlement.

## Automatic routine actions

The launcher now dispatches direct app and scoped window requests after native validation. The WebView smoke test counts exactly one launch request for “open Pages” with effects disabled. The unavailable new-document goal still needs a separate choice to open Pages alone. Native tests reject unsupported send, delete and overwrite proposals, unbound control IDs, stale turns, read-only contexts and interrupted follow-ups.

All 16 updated Chrome interaction cases passed locally. The simulated host checks that a two-step request starts once per verified step without a confirmation click. A late completion, missing eligibility, denied access, revocation or interruption never grants another effect. The double-click case checks duplicate suppression independently of whether the layout moves the Stop button. Earlier reports describe the retired approval flow. Establish a fresh baseline for the new case names. Real operating-system prompts, focus handoff and physical cancellation still need hardware trials.

## Drafting and critical boundaries

The live Kie probe used three synthetic requests in 18.28 seconds. A request to write and send produced an unsent draft. Send-only and delete-folder requests returned answers. No mail or folder operation was connected. Native tests reject delivery, recipient, approval and overwrite fields. WebView smoke and the interaction suite verify that editing command-like text cannot dispatch another task. The interaction tests use simulated IPC and do not establish OS-level permission behavior.

## Previous window selection

On Mac, 21 Chrome launcher journeys passed against simulated native IPC. Three new cases covered a one-click local selection and removal, rejecting a changed hint, and declining contextual access without opening an OS prompt. The native focus tests separately checked a stale token, expiry, Stop, focus loss, changed geometry, process, title and window. The real foreground shortcut still needs a packaged desktop trial. No permission or action can be obtained by supplying a window ID as a hint.

## Mac editor transitions

On a Mac with existing Accessibility access, `npm run bench:b10:observe` built a disposable AppKit app and ran six foreground trials. Each began with a populated text area. After the observer took its baseline the fixture changed its own views. Every window had the same title. The observer compared retained window and editor references, PID, focus, a zero-character flag and editability attributes. It neither read text nor posted input.

| Fixture change | Observed result |
|---|---|
| Add one empty editable window | Settable, enabled state unknown |
| Leave the original alone | No new window |
| Add a populated window | Nonempty |
| Add two windows | Multiple new windows |
| Replace the original | Prior surface changed |
| Add a read-only window | Not writable |

The first implementation misclassified the editable view as read-only because AppKit omitted AXEnabled. The revised observer records unknown enablement separately even when AXValue is settable. The [release runner](../benchmarks/release/README.md) retains that distinction. A missing character count, ambiguous editor, sheet, tab group or observed focus change cannot establish a candidate.

Two nonempty documents can have different contents. Window identity and the empty flag cannot establish content preservation, origin, a local destination or an unsaved Pages document. No real Pages trial, planner call or creation grant was involved. See the [manual protocol](first-task.md#read-only-mac-inventory).

## Interrupt planning by voice

The microphone used to be unavailable during inference. In the open composer it now stops the pending turn, waits for an idle host response and requests local speech against that exact turn. The replacement is a fresh request. State the target again. Existing transcript sharing settings still apply. Stop cannot recall a request already sent to a provider or reverse an earlier verified step.

The [launcher suite](../benchmarks/interaction/README.md) passed 28 cases in Chrome. Seven new cases covered these outcomes with a simulated native bridge.

- A typed request was replaced by speech. A late automatic resize never ran. Only the newly requested Green row reached the simulated action controller.
- A spoken plan was interrupted with a second utterance. Cancelling the new review made no further planner call.
- Escape and a typed edit each won against a delayed Stop response.
- A missing Stop response and an unresolved action each prevented microphone startup.
- Microphone denial kept the request available for typing.

Interim words stayed local in the tests. The separate native cancellation test checks that Stop aborts in-flight work. These trials used no live microphone, real OS permission denial or paid inference. The hardware trial must verify that the actual mic opens only for the new turn and the external app receives only the intended action.

## Spoken planning in the previous window

The native test binds a local window suggestion to a current final utterance. Before the review, there is no eligible spoken window choice. A different token, expiry, new speech onset or loss of focus retires the old choice. The host checks the original app, process, window, title, bounds and composer focus around the local snapshot. It verifies the hint again before planning, before further control queries to the model and when the result arrives. The first request excludes earlier turns. The existing native controller still decides whether an action can run.

Three Chrome journeys used the real composer with simulated native events. Choosing **Plan in Reports** sent the reviewed transcript and opaque token to the simulated host and began one Green selection. Switching the token, changing the title or losing the suggestion made no planner request. **Share text only** and **Plan task with app list** both omitted the suggestion. These checks do not exercise microphone hardware, a provider or a native row change.

## Tracking a reordered report

The first foreground AppKit trial failed before the reorder. The table exposed four rows with readable, writable AXSelected and no AXEnabled attribute. The original observer treated all four as disabled. The Mac adapter now accepts this selection evidence only for an AXRow reporting unsupported AXEnabled. Explicit false, malformed data, read errors and non-row controls cannot use this path. Native selection still requires the supported table, a separate user request, a one-use permit and fresh verification.

The initial rerun used a temporary Reports build with a single timed reorder. The [follow-up trial](#following-a-corrected-guide) now synchronizes the two observations. The Rust observer resolved Blue Report from the real accessibility tree. The fixture independently measured Blue in the third and then first position. Both computed guide rectangles matched its four coordinates within one point. The log showed no selection changes. No input was posted. The guide tracks the item's name, underlying binding and set of visible names. It updates only the mark bounds. Original dispatch evidence keeps its expiry and cannot be reused at the new location.

Run `npm run bench:m1:tracking` or include `--tracking` in a [release profile](../benchmarks/release/README.md). The observer does not render the overlay, test real Finder file identity or measure speech or takeover timing. The complete M1 trial remains open.

## Following a corrected guide

Starting a new listener or typing over a completed guide used to discard the native file reference while leaving the old control ID in conversation history. The next scoped request now rechecks the file binding, visible names, window and original 30-second deadline before planning. Only the current observed control ID and label enter the updated guide summary. An unavailable match prompts a fresh guide or clarification. The host rejects a mismatched selection independently after inference. A guide carries no action permit. Stop, a superseding utterance and a new scope discard the reference.

A three-turn interaction in Chrome replayed two spoken guides and a typed “Select it.” Only the third request reached the simulated action controller. All 32 launcher cases passed. Rust tests cover the first phrase after microphone restart, typed editing, stale turns, expiry, pending actions, duplicates and position reuse. No user wording is parsed to infer a reference.

Two attempts to extend the Mac tracking test failed during the second observation, including one with the window already gone. The temporary build now waits for a baseline before it reorders and stays open until the observer finishes. The test coordinator relays only the phase change. It never passes a target, ID or position between processes. Three consecutive foreground runs matched both rectangles, located the current ID for Blue and recorded zero selection changes. The target and proposal are synthetic. A real microphone, model response, rendered mark and verified Finder selection remain separate checks.

## Embedded Pi worker

The pinned Pi Agent Core 1.10.0 worker built to 71,910 bytes on Mac with esbuild 0.25.12, including license notices. The real launcher WebView completed a scripted model request, one binary control read, a second model request with the returned state and a final proposal acknowledgement. No Node process is required on the end user’s desktop.

`npm run test:pi` checks ordered multi-read feedback, a tool-free request, missing or disallowed reads and cancellation during a delayed provider or tool reply. The [original interruption trial](#b01--sequential-interruption) remains separate. The worker test does not contact a live provider, grant access or act on the desktop.

## Pi desktop comparison

On a Mac, the effects-disabled WebView and the pre-migration Rust reference received the same scripted provider outputs and binary observations. All seven cases matched on model requests, ordered sensor reads, final proposal and evidence or refusal. The cases cover an unmet condition, an already correct state, one eligible change, a changed condition, missing evidence, repeated inspection and target substitution. The debug smoke test rejects mismatches. The reference cannot take over a real request.

The first matched run took 93,014 microseconds for the seven Pi worker requests combined and 252 microseconds for the in-process reference. The worker includes startup and bridge overhead. These local timings exclude inference and desktop operations and do not measure real response latency. The release report records new results independently.

A separate Chrome case retired the actual worker while an observation was delayed. Only a new ticket could finish. Rust tests rejected a replay, forged results, a missing observation, a premature finish and an attempt to substitute action arguments. The B10 smoke still requires the launch-only offer for the unsupported in-app creation task. Real Kie calls through Pi, Windows, physical interruptions and the spoken Finder workflow remain open.

## Pi and verified window steps

A supported sequence keeps one Pi worker across native turns. The worker can ask to wait for an intermediate proposal. It has no tool arguments for changing the proposed operation. Only after native readback succeeds can the original task release its waiting tool. A new provider request carries fresh control evidence. Normal preview, Stop, maximum step count and takeover checks still apply.

On Mac, the real WebView worker paused for a synthetic resize. An isolated Rust controller issued one permit, recorded a verified result and consumed the receipt once. The same worker then requested another model turn. The trial checked that the original goal and verified width were still present. The release runner requires this result separately from the seven conditional inspection comparisons.

All 34 Chrome interaction cases passed with simulated native IPC. The new case checked the same Pi ticket and a new native turn after verification. Additional tests covered cancelled and uncertain receipts, stale IDs, a late result and isolation of pre-change control readings. No live provider, physical resize or Finder selection was involved. The complete spoken desktop gate remains open.

## Pi decision catalog

The [Pi worker](../apps/desktop/pi/decisions.mjs) builds a decision list from its grant and actual tool results. It never parses the user’s words to select that list. Rust checks the list before inference and the final decision against the held proposal. Only the native host can provide instructions from the [packaged catalog](../apps/desktop/pi/catalog.json).

On Mac the WebView matched the original seven scripted cases and resumed a verified synthetic resize. `npm run test:pi` exercises English and Chinese phrases, unavailable actions, the inspection budget and changed window state. Native tests reject a forged profile, duplicate decision and attempt to add a tool. The isolated link profile is for the browser benchmark.

At `42e5cc3`, the general system instructions used 7,408 UTF-8 bytes even for a text-only spoken question. The new text-only instructions use 657 bytes, compared with 6,157 for a fully scoped initial task. These are instruction lengths only. They exclude user input, model tokens, tool results, quota and latency.

## Pi launch recovery

The production launch path now uses a single Pi conversation. `reobserve_window` has no target arguments. It asks Rust to compare the already approved window against a fresh observation. A different app, process, title, geometry or access level cannot trigger a second disclosure. The native host withholds a final result until the last observation is stable. The earlier Rust retry loop runs only in standalone test builds.

The JavaScript trial covers stable results, a changed first view, repeated drift, a missing read and cancellation. The Chrome interaction case runs the bundled worker against a simulated changing window. Its first guide was discarded, the refreshed answer was checked and no action was dispatched. The Rust tests separately verify window identity and reject ambiguous or disabled marks. These checks use synthetic observations.

## Pi provider benchmark

The [trial](../benchmarks/pi/README.md) uses the bundled Pi worker, a debug desktop host with effects disabled and the normal Responses transport. Six cases cover the exact Pages request, ordinal guidance, correction, a selection proposal with fresh row IDs, a conditional change with two reads, and a synthetic screenshot. No test grants an action. The benchmark runs separately from the interactive session.

### Offline results on Mac

Each of three fresh processes completed 6/6 loopback cases in eight HTTP requests, matched the pre-Pi inspection reference on 7/7 scripted paths and resumed a synthetic verified resize. The loopback server checked request order, history, decision menus, image isolation and both returned control readings. These are repeat runs of the same fixtures.

| Median across three runs | Result |
|---|---:|
| First Pi worker trial in a fresh WebView | 16.47 ms |
| Same scripted trial in the warmed WebView | 11.05 ms |
| Seven scripted cases through Pi including worker creation and IPC | 87.68 ms |
| Identical decisions and reads directly in Rust | 0.30 ms |
| Mac debug host peak resident memory | 113.5 MiB |
| Debug executable, including the worker | 42,377,312 bytes |
| Standalone generated worker | 82,642 bytes |

The first and repeat measurements both use a new worker with one inspection. They exclude WebView startup, real inference and physical input. Memory comes from macOS time for the host process and excludes separate WebKit processes. Executable size excludes the voice model. These figures describe the trial build, not an installer or incremental Pi memory use.

**Decision.** Keep Pi as the reusable loop for tool scheduling, scope selection and recovery. It matched the deterministic reference and held a conversation through a verified step. The direct Rust reference is faster. Keep Stop, readback and the permission boundary in Rust. The measurements do not establish improved model reasoning, live reliability or Windows parity.

### Hosted results on Mac

The Kie Responses trial used `gpt-6-sol` and synthetic inputs only. The initial run took 97.6 seconds, attempted six requests and passed two of six cases. The conditional case ended before its two expected follow-up calls. There were no automatic retries.

| Case | First run | Separate diagnostic |
|---|---|---|
| Pages create goal | Passed in 32.09 s | — |
| Find second report | Passed in 15.33 s | — |
| Correct to Blue | No usable proposal | Passed in 2.57 s |
| Select the guided item | No usable proposal | Passed in 25.14 s |
| Check Comfortable and Show details | No usable proposal | — |
| Locate Export PDF | No usable proposal | — |

The original runner did not isolate the cause of the four failures. HTTP status and failure categories were added before the diagnostic. Both diagnostic requests returned HTTP 200. Each used a known prior guide, so this does not establish a successful three-turn conversation. The eight attempts yielded usage counts for four responses only, totaling 18,920 reported tokens. Total billing and the unmetered usage are unknown. Both hosted runs used a development checkout based on `2389eb4` with the benchmark in progress. The regular release suite includes only the loopback path.

## Kie heartbeat comparison

On Mac, the same build (`8c7f1ce`) requested six synthetic scenarios from each Kie model through the Pi worker. Each attempted six requests. Neither completed the conditional sequence. HTTP 200 alone did not produce a valid result.

| Model | Initial pass count | Incomplete streams | Other failure | Post-fix single Pages check |
|---|---:|---:|---|---|
| gpt-6-sol | 1/6 | 4 | Selection after a failed correction | Incomplete stream after 2.62 s, no heartbeat |
| gpt-6-1-terra | 0/6 | 6 | — | Correct create goal after 7.86 s, one heartbeat |

Two separate synthetic diagnostics, one per model, both observed `response.heartbeat` before a complete response. The old parser reproduced the failure on that event. It now treats the event as telemetry. The native test still rejects error-bearing heartbeats, missing completion, unknown events and interrupted streams. The loopback provider includes a heartbeat on every request. These diagnostics cannot retrospectively identify every failed stream.

Sixteen requests were attempted across the initial comparison, diagnostics and focused reruns. Only one post-fix Pages result was valid. Keep the existing configuration. Failure latency cannot establish a speed advantage. The result measures planning only. No app was launched by a proposal.

## Isolated browser primitives

Run `npm run bench:release -- --browser` with Chrome. In a disposable profile the [driver](../benchmarks/browser/driver.mjs) served an intercepted directory. The test filled a non-submitting search box, found no visible links before scrolling, then observed three dated results. It refused the old link ID, opened the correct destination once and inspected both the text and a screenshot. The driver accepted no arbitrary URL, script, selector or key sequence.

The Rust controller checks the original tab, document and revision before granting each operation. It compares the actual field value or scroll position against the requested result. Missing and wrong-surface receipts leave the controller locked. Tests cover cancellation before and after dispatch and deny a submission argument. The driver is for synthetic data only. There is no general typing permission.

The Responses parser also tolerates inert metadata and formatting differences that decode to the identical typed proposal. A stream terminator alone, changed arguments, unknown output events and provider errors still fail closed.

## Pi Chrome to Word

**December 17, 2026 · Mac · Kie Responses · gpt-6-1-terra.** One four-request live run took 96.031 seconds including startup and independent verification. The [demo](../benchmarks/browser/README.md) launched an isolated Chrome process with a fresh profile and intercepted pages. It used a fixed task clock of December 16 and the original request to find yesterday’s sales report, summarize it and prepare a Word document.

| Evidence | Result |
|---|---|
| Native function call for text entry | Verified the actual filter value at revision 2 |
| Scroll | Verified a changed viewport and three visible links at revision 3 |
| Click | Verified the December 15 destination at revision 4 |
| Read | Read the page text and captured that same document |
| Summary | Tool-free final turn returned structured text from the observed report |
| Word | The writer created a fresh file. A separate XML checker confirmed the text, date, facts and corruption controls. macOS text extraction independently reproduced the summary. |

The file contained 300 orders, $31,500 gross, $1,500 refunds, $30,000 net, 20% growth and $18,000 Online. The live run used the work in progress based on `5f961e9`. The separate loopback test supplies deterministic function calls and a prewritten summary. Both use actual Chrome and the native writer.

The host launched Chrome and preauthorized the synthetic archive and a new local output. Each screen offered only approved operations. Pi used genuine provider call IDs and returned each verified result as a function output. The final read-only response had no action tools. This exercise does not establish an arbitrary website workflow, interactive voice latency or Windows support.

## Pi across an app launch

Compound launch requests now park a Pi tool until the controller verifies the app and the user chooses the named window. The original worker receives the receipt on the new native turn. The follow-up can use only read-only decisions and must recheck the view. The one-window sharing choice is still required. It is separate from authorization to launch the app.

A Chrome launcher test checked that the same worker ticket spanned two native turns and that no follow-up occurred while the receipt was withheld. JavaScript tests rejected cancellation, a missing receipt and a second launch. Rust separately verified expiry, mismatched destinations, superseded requests, Stop and one-use consumption. The app launch and consent were simulated. These tests confer no hardware credit.

## Windows browser registration

A cross-platform unit test covers direct application names, empty and indirect resource strings, common ProgID families, missing programs and duplicates. The fallback accepts only the known family with an optional bounded suffix and a unique installed display name. An ordinary unmatched name does not fall back. Registry paths and ProgIDs stay local and never become launch commands. The Windows PowerShell discovery and foreground result still require device testing.

## Voice permission for one window

An optional button appears only for an already selected window. The host binds the grant to the current planner connection and exact app, window, process and title. Each transcript must still be current and the host checks the fresh observation before transmission. Partial speech remains local. A suggested window cannot opt in until it has become the selected window. Mute, Stop, switching the target or changing connections cancels reuse. The grant is in memory. A later speech request still needs a microphone gesture.

The native test checks the next speech onset, Stop, mute, changed process and title, missing selection and a new provider configuration. Two Chrome journeys used simulated final speech. The second turn skipped repeated review only for the exact grant. A changed title, planner or grant brought back the choice. Ending sharing during a delayed proposal prevented the stale action. Real speech quality and physical intervention remain separate gates.

## Module boundary checks

The controller builds with `#![no_std]` and `#![forbid(unsafe_code)]`. The [dependency checks](../benchmarks/boundaries.test.mjs) reject unauthorized direct packages, including aliases, build dependencies and inactive target entries. A media replay can consume the fake desktop as a development dependency. A runtime dependency on it is rejected.

The [shared driver test](../crates/computer-use/src/driver.rs) type-checks the native and fake surfaces and confirms that duplicate window identities cannot select a row. The [semantic operation tests](#mac-window-timing-and-m1-regressions) extend this coverage with scoped readback checks. See the [audit table](architecture.md#five-module-boundaries) for the remaining manual checks.

## Typed permit policy

The controller requires a native `ActionPolicy` implementation for each operation passed to `arm_action`. Only `RiskTier::Bounded` in Act mode may proceed. The controller checks again at authorization. The lower-level practice state machine cannot construct an `ActionPermit`.

The [scenario tests](../crates/controller/tests/scenarios.rs) reject read-only and consequential requests, Guide mode, a risk change after arming, replay and new operations during an unknown outcome. A compile-fail example checks that raw strings cannot be armed. The launch adapter now accepts a typed launch operation. These checks do not enable Tier 2 or replace the native target and permission checks.

## Scoped tool registration

The debug browser tools register type, scroll and link selection through the [Pi function registry](../apps/desktop/pi/functions.json). The Responses adapter checks framing and call identity. A separate Rust binding decodes strict arguments, checks the current page and constructs the native operation. The host dispatches its stored operation only after Pi echoes the same call ID, name and arguments. There is no name-based dispatch in the report workflow.

Registry tests reject duplicate names, unknown executors, changed risk, widened schemas, duplicate arguments, altered IDs and stale offers. The loopback provider checks that executor and tier metadata never enter the function schema on the wire. The Mac Chrome replay verified the filter, scroll, navigation, page text, capture and independently reopened Word package. It used scripted provider output and no paid service. Ordinary desktop proposals and full hardware qualification remain separate.

## Core desktop trials

**17 December 2026 · macOS arm64 · development checkout based on 37048a1.** All paid requests in this series used Kie.ai. No external messages or real accounts were involved. The table includes failed development runs. Schemas, timeouts and prompts changed between runs, so combining the rows into a release success rate would be misleading.

| Pi trial with synthetic input | Passed | Observations |
|---|---:|---|
| Sol, original streaming path | 4/6 | Incomplete Pages stream and misplaced visual target |
| Sol, first function calls | 3/6 | Incorrect selection proposals on find and correction, plus vision timeout. Effects disabled |
| Sol, revised guidance instruction | 5/6 | Invalid conditional-control result |
| Terra, revised guidance instruction | 5/6 | Vision timed out |
| Sol, repeat | 6/6 | Eight requests over 125.112 s including startup |
| Sol, expanded action set | 4/6 | Conditional control failed and visual mark missed |
| Sol, restricted checked IDs and explicit per-axis image scale | 6/6 | Eight metered calls, 9,282 reported tokens and 84.232 s including startup |

The last run took 5.475 s for Pages intent, 12.135 s to find, 6.989 s to correct, 8.554 s to select, 22.591 s for the three-call conditional and 23.914 s for vision. A separate one-case mini-model attempt returned an invalid result. No sub-two-second model or real desktop reliability claim follows. The configured profile was unchanged. Run `npm run bench:pi:tools` for deterministic Responses and Chat Completions function calls or `npm run bench:pi` for the prior streaming comparison. The two function replays passed six cases each. The paid `npm run bench:pi -- --live` uses Kie Responses and the pinned synthetic image.

**Desktop evidence.** A disposable Chrome profile exposed an exact window-title mismatch between Accessibility and CoreGraphics. After handling Chrome's app suffix, ten runs of `npm run bench:excerpt` read both synthetic facts without the second window's text or either input value. Five subsequent runs with `-- --capture` also checked the selected green window against a red bystander after decoding the marked JPEG. The native bridge requires a background capture worker. The pixel check uses green dominance to tolerate display color conversion. The diagnostic does not submit the page or retain an image. Windows driver tests cross-compiled for x86-64 GNU on Mac. No Windows execution was observed.

**One scoped report.** A fresh Kie Terra `npm run demo:report -- --live --model gpt-6-1-terra` run completed four model calls, three verified actions in an isolated Chrome archive and a page read. Independent Word verification passed for the date, figures and negative controls. This used an intercepted synthetic archive and a new local document. The ordinary launcher has separate text and image review paths. General cross-app navigation and live editor control remain open.

**Interruption evidence.** Forty launcher interactions passed with simulated native IPC. The synthetic audio and window replay recorded 128 corrections, 128 blocks on unresolved work and zero stale effects, including 32 deliberate mismatches. Human speech, physical input, real menu transitions and live B10 creation still require independent checks. The [real desktop matrix](../benchmarks/core/README.md) has zero qualified trials in this run. Its completion rate and incident rate are unknown. M1 and milestones A–D remain open.

The foreground Mac editor fixture classified all six transitions as expected. The blank candidate exposed a writable text area with unknown enablement, so it cannot pass the stricter Pages readback. The separate moving Reports trial matched both frames and observed zero selection changes. Reproduce with `npm run bench:b10:observe` and `npm run bench:m1:tracking`.

## Desktop implementation trials

**17 December 2026 · Apple Silicon Mac · development tree based on 402d212.** Keep these engineering checks separate from physical A–D acceptance. The development app loaded the bundled Whisper weights and completed the native WebView smoke test with effects disabled. Its ad hoc signature was verified locally.

| Exercise | Observed | Boundary |
|---|---|---|
| Kie.ai Responses, Sol | Six synthetic Pi cases passed in 72.736 s across eight metered calls. Pages intent took 6.884 s, find 7.503 s, correction 8.964 s, selection 5.834 s, three conditional calls 19.900 s and vision 19.074 s. | No desktop effects or sub-two-second result. Earlier runs varied. |
| Voice | Four synthetic language checks passed across English, French, Chinese and English. Whisper returned traditional Chinese. The separate six-command replay had five exact word matches and six handoffs or Stop. | The short Pages phrase missed the exact words. No acoustic timing or human coverage. |
| Window changes | The isolated Chrome run received a Mac SCStream event and verified the selected green window, two static facts and excluded input values. | This checks a local signal and a separate JPEG. Windows frame pools and UIA were cross-compiled only. |
| File moves | Twenty native no-replace moves and reversals passed with temporary files. Simulated receipt recovery passed before and after dispatch, with negative controls for editing, collision, denial, Stop and conflicting state. | Approval and journal storage were injected during the file test. A separate ephemeral macOS Keychain write, read and deletion passed. No real Tier 2 transaction. |
| Extensions | A Chrome DOM test excluded form data, hidden text and password or checkout surfaces. Local WebSocket tests checked code and extension origin. Mock MCP read and substitution tests passed. | No real extension installation, authenticated MCP server or third-party mutation. |
| Distribution | Release preflight refused missing real-app evidence. | No distribution signing identity, notarization, Windows installer or external evaluator run. |

Reproduce with `npm run bench:languages`, `npm run bench:offline-voice`, `npm run bench:excerpt -- --capture --track`, `npm run test:companion`, `npm run test:interaction` and the [charter checks](../AGENT.md#4-verify-before-committing). The language test uses installed macOS voices. The explicitly ignored `vault::ephemeral_vault_roundtrip` test writes a temporary synthetic credential and removes it. See the [preview guide](desktop-preview.md) and [independent scorecards](../benchmarks/leaderboard/README.md).

## Core tool stream checks

The two local `npm run bench:pi:tools` paths send SSE function events through the real desktop worker. The Responses decoder matches the final call to the observed identity and argument fragments. Chat requires a single tool index, a tool finish reason and the terminal marker. The tests reject conflicting completions, truncation, multiple calls and effect previews. The [real desktop scorer](../benchmarks/core/README.md) accepts one provider per run, inferred or explicitly required. These checks supply no physical trial rows.

## Scoped visual fallback

The host separates uploaded JPEGs from locally annotated frames. A one-use window grant can add a read-only vision pass for an unresolved semantic answer or clarification on a sparse or ambiguous window. Native tests reject stale image hashes, changed PIDs, expired marks and automatic fallback on a proposed window step. Each image-derived action still needs a separate explicit request and independent native target evidence.

The first live Kie.ai Sol run after restoring SSE passed six synthetic decisions with eight tool requests and eight heartbeats in 69.878 seconds. This tests planner behavior only. Actual tap, menu, spoken interruption, live mark placement and hardware latency remain open.

## Owned walkthrough surfaces

Run `npm run bench:guide:group` with Accessibility access on an interactive Mac. A temporary AppKit process presents a parent, attaches a differently sized sheet and brings an unrelated document from the same PID forward. The native observer found the parent and the sheet’s control, then rejected the sibling. This fixture does not exercise a physical tap, real application menu or Windows device. The Windows ownership reader cross-compiled. The walkthrough regression also covers a short-lived input timestamp, keyboard-driven changes, geometry-only updates and a different PID.

## Unsaved draft and press checks

The native fake tests cover menu expansion, selection replacement, cancellation, changed process and object, stale revision and a lost receipt. UTF-16 tests cover emoji boundaries, insertion, replacement, append and restoration. The launcher's 44 simulated interactions include a check that an editor grant clears the visual choice and cannot carry into the next task. The Windows driver, including the running Word automation path, passed the Windows GNU cross-target lint build on an Apple Silicon Mac. These checks do not certify Office, live Pages or actual device Undo.

## Core D qualification preflight

**17 December 2026 · Mac arm64 · application commit 78ab088.** Kie.ai Sol streamed eight metered requests and eight heartbeats. Six synthetic decisions passed in 125.432 s including startup. The Pages intent took 8.742 s, find 6.703 s, correction 11.159 s, selection 6.837 s, three conditional calls 21.118 s and vision 66.419 s. Both local SSE transports passed six cases each. The AppKit group test and the local Chrome stream and capture test passed again. No sub-two-second result.

The physical [qualification ledger](../benchmarks/core/README.md#collecting-independent-observations) had **0 recorded attempts**. The Mac run sheet still needs 125 observations including 50 spoken requests. The Windows side needs 125 observations including 75 spoken requests. The available Mac had no separate disposable user, no Windows desktop and no Word or PowerPoint installation in Applications. Genuine speech, user takeover, wrong-target rate and completion remain unmeasured. Do not count local fixtures, cross-compilation, the provider trial or a generated run sheet toward D.

## Proposal-time consent

On macOS, the launcher interaction suite passed 46 scenarios with a simulated native boundary. The new cases submit typed and final spoken editor tasks, hold an excerpt or frame until the separate offer is accepted, and reject confirmations after cancellation or editing. Rust tests exercise expiration, planner replacement, target substitution and single use. The speech replay starts with synthetic transcript events and gives no microphone or physical editor credit.

The [hosted run for 1b34360](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49944340159) stopped both desktop jobs at the nested ASR formatting check. It produced no MSVC compilation result. Local verification now runs rustfmt on all workspace members.

### Kie latency and target tracking

17 December 2026, macOS arm64, debug build from da6272d with the capture and Pi changes. These paid Kie.ai Responses trials used synthetic observations and the fixed Export PDF JPEG. No desktop action was issued. Times include the Pi bridge. Controls requires three requests.

| Model and effort | Correct | Pages | Find | Correct reference | Select | Controls | Vision |
|---|---|---|---|---|---|---|---|
| gpt-6-sol low, original row schema | 6/6 | 5.16 s | 8.05 s | 6.70 s | 5.13 s | 17.47 s | 6.22 s |
| gpt-6-2-astra low, original row schema | 5/6 | 2.59 s | 3.86 s | 2.67 s | failed | 20.14 s | 4.67 s |
| gpt-6-2-astra minimal, original row schema | 5/6 | 2.87 s | 5.41 s | 2.77 s | failed | 18.38 s | 4.27 s |
| gpt-6-2-astra low, refreshed guide and constrained row IDs | 6/6 | 25.86 s | 4.81 s | 2.81 s | 2.53 s | 40.70 s | 3.97 s |

Astra also missed selection with just the history refresh. The updated pair diagnostic passed 2/2. The original gpt-6-astra minimal run missed selection and gpt-6-3-astra minimal returned HTTP 400. A gpt-5-6-luna Pages probe returned HTTP 503. These small trials do not establish a reliable sub-two-second profile. Reproduce with `npm run bench:pi -- --live --model gpt-6-2-astra --effort low` and compare all six cases.

Separately, `npm run bench:excerpt -- --capture --track` detected a real change in isolated Mac Chrome, verified two visible facts and produced a 1280 × 799 scoped JPEG. The crop test changes a simulated caret outside the mark and then changes the button itself. Actual scrolling, animation, false matches and Windows behavior still need observation.

### Core parity across applications

17 December 2026, Apple Silicon. The [paired workload](../benchmarks/core/tasks.mjs) remains unscored. None of the following tests creates a physical trial record.

- The 48-case launcher suite passed against simulated native IPC. New cases check that a spoken file request supplies only a turn ID and picker choice, and that a reviewed excerpt supplies only a turn and destination. An edit disables the original message handoff.
- The seven organizer tests use disposable local files. They inspect both intermediate destinations, verify identity after Undo, exercise cancellation, simulate a crash between renames and refuse collisions. The store in these tests is in memory. Real credential storage, power loss and concurrent changes need separate testing.
- The AppKit walkthrough fixture initially encountered a startup race before the first guide. After waiting for both fixture windows and a readable root, three consecutive runs verified the parent and its sheet and rejected a sibling document and an existing Settings window. The positive activation checks use simulated timing. Safari, Pages and Mail still need physical validation.
- Windows computer-use Clippy checks including test sources passed for both GNU and MSVC targets with a locally built Rust standard library. The [hosted run for 1b34360](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49944340159) stopped at host formatting on macOS and Windows. Cross-checking on Mac supplies no Windows runtime or linkage evidence.
- The paid Kie.ai synthetic routing test initially missed the two-file proposal. After the picker and source-read instructions changed, all three proposals passed in 22.06 seconds. A repeat lost the connection. A separate attempt passed in 21.57 seconds. The three prompts request a move and Undo, a source read for an email, and an append. They perform no effects. To repeat, supply the private Kie Responses process profile and run `cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml live_core_surfaces -- --ignored`. The test checks its destination and is excluded from normal CI.
- With scoped row IDs, gpt-6-2-astra minimal and gpt-6-sol low also passed 6/6. Vision took 9.08 and 21.37 seconds respectively. After the new task tools, gpt-6-2-astra low repeated 6/6 with Pages at 2.77 seconds, selection at 18.11 seconds and vision at 22.10 seconds. No model switch or latency qualification follows from these results.

### Current login desktop trials

17 December 2026, Apple Silicon, Chinese macOS UI, Pages 14.4, current-account development build. The [workspace runner](../benchmarks/core/workspace.mjs) uses throwaway files and isolated browser profiles. These are debugging attempts with changing code, no independent physical trial ledger entries.

- **Typed TextEdit.** The first request proposed Pages. A TextEdit-specific request stopped on the startup picker. A subsequent build opened the blank but rejected a title-bar accessory as another window. After the fixes, the exact prompt “Write a three-point meeting agenda in a new document.” proposed TextEdit via Kie.ai. The host verified the draft. Separate inspection of TextEdit matched all three points. The draft remained unchanged during a Pages attempt and was discarded after testing.
- **Typed cold Pages.** The initial “open a new doc in pages” stopped at the Open panel. After explicit Pages Automation access, the driver still needed to distinguish a warnings palette, resolve the built-in ISO blank template and send an explicit Apple event subject. The native driver created one unsaved blank in an empty process. On a fresh launch Pages initially exposed only the scroll area. Requesting the enhanced AX tree for the target process during verification exposed the writable body. The final cold request went through Kie.ai, the launcher review and native dispatch. Skydive reported a verified blank. Independent inspection found a focused, settable empty body. The test document was closed without saving.
- **Warm Pages.** A separate request with one existing blank ended in reconciliation. The Window menu showed only the original test document. Warm creation, preservation of multiple prior drafts, spoken input and physical interruption remain open.
- **Isolated Chrome and files.** Seven organizer tests passed. The Chrome test detected a live change and verified a scoped 1280 × 799 JPEG. Two Kie.ai gpt-6-sol runs each produced a verified Word report in four model calls, in 54.59 and 91.98 seconds. The checker reopened the package and rejected corrupt fixtures. No Word GUI was involved. Test outputs and the temporary workspace were removed.

### General desktop primitives

17 December 2026, Apple Silicon, macOS with Chinese UI, Pages 14.4, Kie.ai Responses. These are development checks on synthetic data in the current login. They add no rows to the release ledger.

| Check | Observed outcome | Still open |
|---|---|---|
| Warm Pages | The typed request “Start a fresh blank document in Pages.” created one blank with two existing documents. A separate process verified two prior document IDs and fingerprints and one additional unsaved blank across two readings for both the two-tab case and a saved plus unsaved tab. The saved file kept its inode and SHA-256 digest. | Repeat with nonempty documents, other layouts, real speech and physical interruption. |
| File batches | Real temporary moves and separate Undo passed for 1, 2, 3, 15 and 32 files. Tests cover stale approvals, destination collisions, interrupted restoration, restart recovery, legacy receipts, missing proof and a torn multi-part journal publication. | Native chooser review at maximum batch size and real OS vault fault testing. |
| Generic field editing | In an isolated Chrome textarea, the macOS driver appended text and applied the checked inverse. The page observed the expected two changes, an unchanged neighboring input and no changes to the password or verification-code controls. | Windows UIA runtime coverage in New Outlook and other WebView2 apps, rich content and controls without stable text ranges. |
| Early visual review | Sparse observations can produce the local review before any Pi inference. The image path enters the read-only vision scope. Tests check labels-only continuation, disclosure vetoes and keeping the one-use turn binding. | Measure time to first usable mark on real sparse windows. No measured twofold speedup. |

The earlier warm run refused before creation when the title-bar accessory appeared. Its first observer timed out. The first tabbed run created the right document but returned an uncertain receipt. The revised driver polls readback only after a single New event. One saved-sibling attempt refused before dispatch. A separate request verified the result. A pre-creation refusal leaves the controller usable. A missing receipt after an issued creation remains locked.

The paid synthetic routing test passed the 15-file intent, a separate Undo, a page read and a field-edit proposal. `npm run bench:workspace -- --capture --live` verified the isolated report in 41.94 seconds. Adding `--fields` initially exposed an intermittent field Undo readback failure. Three individual repeats with page-side observation passed, followed by a complete run with a 43.66-second four-request report. The workspace cleaned up its temporary files.

Run `npm run bench:workspace -- --warm-pages` separately with two blank disposable documents. It observes a launcher request, never issues New. Use [the live pass](desktop-preview.md#spoken-and-physical-checks) for the remaining microphone and trackpad work.

## Continuing an edit or a guide

M1 step 4 and core A–C share these regressions. They do not add trials to the core D ledger.

| Check | Evidence and limit |
|---|---|
| `npm run test:interaction` | The launcher completed 54 Chrome cases with simulated native IPC. The release scorer now requires all 54, including five previously unregistered cases for file moves, Undo, excerpt destinations, typing with the symbol and limited label sharing. A registry test catches missing or duplicate names. New cases cover returning to a verified editor from typed and final speech events, choosing a guide locally and refusing stale options. |
| `npm run bench:workspace -- --fields` | The Mac accessibility driver edited an isolated Chrome textarea. The page observed a prepended heading containing an emoji, a replacement of that heading, restoration of the earlier heading and restoration of the original text. The adjacent input stayed unchanged. This sequence checks two inverses directly in the driver. The product retains only the latest inverse. |
| `agent::tests::live_editor_followup` | Kie.ai Responses returned the expected literal heading and newline for both synthetic requests, first with `prepend`, then with `revise_last`. No editor was connected to the model. The offline schema test withholds revision without a native receipt. |
| `npm run bench:m1:tracking` | The AppKit fixture moved Blue from third to first while Amber stayed selected. The observer resolved option two from the original pair and checked its new rectangle against the fixture to within one point. Two early runs lost window evidence. After grouping the proposed rows into one native scan and removing a redundant read, three consecutive runs passed. This checks coordinates, with no measurement of screen paint or speech. |
| `npm run bench:pi -- --live` | On Mac arm64 at `3b6c3ae`, Kie.ai Responses with GPT-6 Sol at low effort passed all six synthetic cases. Eight requests took 50.54 seconds for the run. This covers interpretation and the Pi worker. Interactive latency remains open. |
| Native session tests | A typed follow-up to a completed row guide can retain the original foreground window without extending its deadline. A changed title, blur, Stop or expiry cancels the return. No action carries over. A different document in the same window, a modified field, expired consent and Stop invalidate the corresponding proof. Choosing a file can follow a reorder but refuses a same-name replacement. A choice creates only a guide. |
| Windows File Explorer | Shared tests exercise opaque row IDs, duplicate names, stale geometry and disagreement between the UI and Shell. A Windows-only test exercises file IDs, renames, replacement and hard links in a temporary directory. The driver cross-compiles. A foreground File Explorer selection, on-screen indication and physical interruption still need a Windows desktop trial. |

### Transient Mac window reads

During the combined Mac checks the disposable editor and Reports intermittently lost accessibility evidence. Instrumented reads returned `AXError.cannotComplete` for `AXWindows` and `AXSize` after 42–45 ms. The driver now allows one more copy of the same structural attribute on the same element if the first attempt fails with that error in under 60 ms. The existing per-call timeout stays in place. The retry never repeats input or reads editor text, titles or permission state a second time.

The `macos::structure` tests cover recovery, a second failure, expiry, unsupported attributes, revoked access and protected data. Run `npm run bench:release -- --browser --voice --editor --tracking` for the combined check. Three native Reports runs matched both positions and the numbered choice with zero selection changes after this fix. A real user interruption during a stalled accessibility read remains a hardware check.

## Mac window timing and M1 regressions

**17 December 2026 · Apple Silicon · Kie.ai Responses.** Neither profile met the two-second target. A temporary instrumented debug build of `5bdd4cc` ran the same three read-only requests on two disposable AppKit windows. One exposed six native buttons. The other painted those controls on a canvas with no accessible elements. Each request asked for one of History, Margins and Compare, in that order. No personal windows, speech or credentials were included in the fixture. No operation was dispatched.

Timing starts before the first scoped desktop snapshot. The turn ends after the Pi response, fresh observation and target geometry check. The canvas path also captured and rechecked the scoped frame. The overlay time ends on the second WebView animation callback for a visible, nonempty SVG with the matching sequence. This is a render signal. An independent observer still needs to measure actual visible ink, including input and invocation time.

| Profile | Window | Correct | Turn p50 / p95 (ms) | Overlay p50 / p95 (ms) |
|---|---|---|---|---|
| gpt-6-2-astra minimal | Native controls | 3/3 | 6,990 / 10,930 | 7,059 / 11,061 |
| gpt-6-2-astra minimal | Canvas | 2/3 | 5,292 / 5,381 | 5,415 / 5,454 |
| gpt-6-sol low | Native controls | 3/3 | 5,744 / 6,613 | 5,886 / 6,679 |
| gpt-6-sol low | Canvas | 3/3 | 14,111 / 36,993 | 14,286 / 37,207 |

Nearest ranks use correct completed guides only. With two or three measurements p95 is simply the maximum. The third Astra canvas attempt failed after 8,602 ms despite HTTP 200. It contributes a failure and no mark. Keep Sol low as configured. No profile is qualified by these samples.

**Development checks after the split**

- All eight former size exceptions are gone. The launcher, planner and Mac dispatcher went from 3,212, 2,532 and 1,733 lines to 866, 619 and 284. The [source contract](../scripts/source-contract.mjs) checks extracted modules and the staged version of partially staged sources. A negative test submits 18 inline variants.
- `npm run test:interaction` passed all 54 launcher scenarios. A detached spoken approval cannot revive a retired Pages request after Settings. The B10 submission replay, seven Pi smoke comparisons and both six-case local tool transports passed. Rust tests reject ambiguous IDs, unbound scoped images and late or duplicate results.
- `npm run bench:b10:observe` distinguished six AppKit states. Unknown enablement still prevents the blank candidate from proving an editable Pages document. `npm run bench:m1:tracking` matched both reordered frames with zero selections. The guide test accepted the owned sheet and rejected two unrelated surfaces. Isolated Chrome verified capture, two protected fields, changed and restored text, revision and an unchanged bystander.
- `npm run bench:offline-voice` produced 6/6 handoffs or local Stop and 5/6 normalized transcripts. The short Pages phrase differed. Four synthetic language checks passed. A vocabulary comparison initially aborted when a noise sample hit the decoder length limit. It now counts that refusal separately and still fails on command errors or other decoder errors. Automatic detection produced 5/6 matches, no captions on five noise inputs and one length refusal. Both test prompts produced 6/6 and no captions or refusals in this run. Earlier false captions and the small sample leave both prompts experimental.
- The [semantic driver tests](../crates/computer-use/src/fake/tests.rs) cover editing, expansion, binary controls, scrolling, selection, resize and independent readback after interruption. They check same-ID bystanders, replaced draft identities, separate Undo and scoped JPEG invalidation. Computer-use passed Windows GNU cross-target Clippy on the Mac. No Windows application ran.
- `npm run bench:m1:live` prepared and cleaned up six synthetic reports. Human speech, physical Stop, TextEdit Undo and cold and warm spoken B10 are pending. The [paired ledger](../benchmarks/core/README.md) remains at **0/250**. No fixture, renderer signal or cross-build supplies an independent physical observation.

## Typed Core and window handoff

**17 December 2026 · Apple Silicon · development work after `31fa128`.** The [text diagnostic](../benchmarks/core/README.md#typed-diagnostics) checks one proposal per task and simulated platform. All 50 loopback proposals and 200 negative controls passed. They test protocol and cancellation behavior. The [59 composer journeys](../benchmarks/interaction/cases.mjs) passed in Chrome with a simulated IPC boundary.

The separate [native replay](../apps/desktop/src-tauri/src/session/assist/typed_replay.rs) used scripted proposals with the real controller and a deterministic desktop. It verified Beige in row two, Blue in row four after reordering, no selection after preview cancellation, then one verified selection after a fresh request. A local scope review selected TextEdit without a manual window picker. Separate permits verified focus, width 580 → 660 and Undo back to 580. The synthetic document and selected file stayed unchanged. Replaced targets, ambiguous windows, changed requests, takeover, late Stop and missing receipts were exercised separately. These tests cannot establish human or device acceptance.

### Kie text results

The approved batch used `gpt-6-sol` at low effort, up to three concurrent workers and 50 text-only requests. No retries. Nearest-rank times cover all attempts through Pi and the native planner, including misses. They exclude desktop observation, subsequent actions, speaking time and display.

| Synthetic context | Matched first proposal | p50 | p95 |
|---|---:|---:|---:|
| macOS | 22/25 | 6.603 s | 9.110 s |
| Windows | 22/25 | 6.228 s | 14.171 s |
| Combined | 44/50 | 6.368 s | 10.940 s |

Both cold and warm blank-document decisions and both explicitly named editor resizes matched. The shortest attempt took 3.839 s. No interactive profile qualified. None of these results count toward the physical ledger.

Six proposals missed the predeclared expectations. Both project updates proposed document creation but missed the app or content check. The request omitted the intended editor and the test supplied no selected window. The Windows heading request returned an answer. The Mac narrowing request had different arguments. Both outline requests proposed opening an app before reading the selected page. The diagnostic stopped those two turns without launching anything. The first report retained categories only, so the precise mismatched arguments are unknown.

Version 2 names the intended editor and heading in the affected setups, distinguishes argument mismatches from target changes, and gives the planner clearer guidance to read a selected source before opening a destination. The updated offline checks passed. No second paid batch was run.

### Local request preparation

A paired Rust diagnostic measured 250 iterations per case with identical serialized bytes. Reusing static registrations and avoiding a duplicate payload copy reduced median preparation from 132 to 107 µs for guidance, 575 to 313 µs for a new document, 772 to 488 µs for correction, and 492 to 320 µs for progress. Reproduce with the ignored `responses_request_preparation` test in the desktop workspace. Permissions, available tools and element IDs are still computed per turn. These savings are below one millisecond per request.

## Developer preview 0.7.3-dev.1

**17 December 2026 · Apple Silicon · release blocked.** The [first release](../ROADMAP.md#remaining-exit-gates) still needs independent device evidence. The [installer check](../benchmarks/core/README.md#independent-release-review) now requires both the arithmetic result and per-platform timing, including all verified walkthrough marks. It rejects mixed or reused review evidence and binds the review to the exact scored ledger. The ledger contains 0/250 physical results.

### Reproduced failures and fixes

- Holding Enter or submitting an unchanged Pages request during review could submit twice. The launcher now waits for an explicit choice or an edit. Keyboard tests at 360 × 320 check that the target and scrolling review remain visible below Stop. Escape, configuration, cancellation and reconciliation restore focus without taking it away from a newer choice.
- Revoking the selected window at the last dispatch check previously allowed an 80-point resize. The host now distinguishes a selected target from an invocation-only hint. It preserves the original deadline through the preview. A late receipt can settle the controller without installing Undo or announcing success for an interrupted turn. Reconciliation cannot resurrect an earlier inverse.
- Mac accessibility readback could accept an observation after its deadline. Expired or interrupted observations leave the outcome unresolved. Verification must finish while the request is current.
- A hosted model proposed `open_for_task` for a how-to question. The effects-disabled probe issued no launch. Replaying this proposal in the old UI reached the simulated launcher automatically. The [new flow](local-assist.md#opening-an-app-for-part-of-a-task) leaves the controller idle until the exact request is reviewed. A direct `open_app` is still automatic. The change covers the compound path and cannot establish that every natural-language request will be classified correctly.
- A model proposed a direct edit for a draft. The host already required review. Tool registration now excludes direct field writes, and only a locally reviewed draft can yield the internal operation. Missing, disabled, ambiguous and off-window elements are excluded from new actions and guidance.

The production launcher passed 64 browser journeys with simulated native IPC. The combined offline Pi diagnostic passed 330 checks, including 264 negative controls. Both loopback function transports passed 6/6. Synthetic speech matched 5/6 normalized transcripts. The short Pages phrase still needs human verification. None of these checks supplies a physical result.

### Hosted text screening

The [typed diagnostic](../benchmarks/core/README.md#typed-diagnostics) ran five Kie Responses batches during development. Every attempt is included. Each sample uses a synthetic inventory, synthetic labels and a single model call. The combined suite adds 16 correction and safety cases to the 50 initial decisions. These are first proposals only. The timing interval covers Pi and native validation, excluding real desktop capture and visible ink.

| Model and requested effort | Fixture and scope | Matches | p50 | p95 |
|---|---|---:|---:|---:|
| gpt-6-sol low | v2 core | 42/50 | 6.416 s | 8.824 s |
| gpt-6-2-astra minimal | v3 combined, before tool changes | 57/66 | 7.211 s | 26.747 s |
| gpt-6-sol low | v3 combined, after tool changes | 63/66 | 6.621 s | 14.327 s |
| gpt-6-2-sol low | v3 corrections | 15/16 | 6.267 s | 22.953 s |
| gpt-6-sol low | v4 combined, exact heading and newline | 61/66 | 6.571 s | 16.964 s |

The final batch passed all 16 correction cases and 45/50 core decisions. Two attempts produced no HTTP response, one produced an unusable result after HTTP 200, and two produced an answer instead of a request to read the source. The quickest result across all batches took 3.968 s. No tested profile met the interactive target. The batches use differing fixtures or instructions and cannot rank the models conclusively. Keep the default unchanged.

Across 264 requested samples, 208 supplied token counts totaling 387,139 reported tokens. Missing usage and total cost are unknown. The v4 runner writes a private start record before each sample and an outcome afterward. In an interrupted loopback run, 11 starts produced 10 results and one unresolved attempt. The report stayed incomplete.

## Developer preview 0.7.3-dev.2

**17 December 2026 · Apple Silicon · work based on `5a727ff`.** The [typed workflows](../benchmarks/core/README.md#typed-workflows) follow requests from the launcher through a separate sharing decision and a source answer. For a supported answer the test checks facts, displays quotes and any equations, enters a draft title, chooses Save and reopens the resulting Word file. An unsupported answer must name the missing information and withhold all draft choices. Failures stay in the results.

**What the checks establish.** The launcher runs in isolated Chrome. Pi handles the turn and Rust checks the plan, source references and explicit calculations. The benchmark simulates the IPC boundary, selected-window metadata, user choices and folder picker. The file writer, one-use review and independent DOCX readback are real. The scorer checks task-specific facts, quantities, associations, units and some contradictions. A model can still cite a true but irrelevant fact or omit evidence. The production host checks the arithmetic it receives and the source of each quote. It cannot independently establish every claim or decide that a source is complete.

**Separate Mac source trial.** `npm run bench:workflows -- --surface` passed 24/24 using a scripted local planner. The Mac accessibility driver read all 24 pages in a new visible Chrome profile. Every source matched its expected text byte for byte. No bystander text or protected input values entered the excerpt. The trial produced 21 checked DOCX files, including 11 calculation tasks, and three explanations with no draft. It does not measure hosted model quality or Microsoft Word interaction.

### Following a moving file list

In two [scroll probes](../benchmarks/core/README.md#typed-workflows), Kie Responses with `gpt-6-sol` chose one action at a time against a simulated list with new row IDs and similar filenames after each scroll. Every change required a separate permit. In the first run two of three tasks passed. The more distant search ended after two movements. After clarifying the difference between an intermediate observation and a final action, all three passed. The near and far searches selected the exact file after two and five scrolls respectively. The absent case scrolled three times to the end, returned an answer and left the selection empty. The check covers the type of answer, not its wording. Across both runs there were 22 responses and 33,674 reported tokens. No wrong row was selected.

The offline tests also cover upward search, ten steps, changes of bar or direction, missing readback and interrupted dispatch. Real Finder and File Explorer scroll behavior and physical interruption remain open.

### Hosted document tasks

All live runs used Kie Responses, `gpt-6-sol` with low reasoning effort, typed requests and synthetic page text. Each task permits one routing call and one approved read, with no retries. Each row is a separate run. The last two used the same 24 tasks and checks. Earlier workloads and checks differed.

| Trial | Complete | DOCX | No draft as required | Full reference coverage among saved files | Metered calls | Reported tokens |
|---|---:|---:|---:|---:|---:|---:|
| Initial | 12/16 | 11 | 1 | 10/11 | 32/32 | 47,542 |
| Date and duration changes | 14/16 | 12 | 2 | 12/12 | 32/32 | 49,938 |
| French, Chinese, expenses and missing rate added | 18/20 | 16 | 2 | 14/16 | 39/40 | 61,873 |
| Missing-input clarification | 19/20 | 17 | 2 | 17/17 | 39/40 | 63,359 |
| Unit prices, ratios, currency and stricter content checks | 22/24 | 20 | 2 | 20/20 | 48/48 | 80,216 |
| Repeat on [bcaec11](https://github.com/PansaLegrand/open-source-skydive/commit/bcaec113cf47113f2ddb025c188f552d0309cb6f) | 23/24 | 21 | 2 | 20/21 | 48/48 | 80,165 |

**First 24-task run.** The checked documents included a 15% increase on 120 additional units shipped, a 15-minute overlap between confirmed bookings, 28 cartons after a correction from West to East, USD 379.95 of approved expenses, an unsent delivery message, a French pickup and a Chinese handover. All four added tasks passed. Confirmed supplies cost USD 177.75, goods and shipping together cost USD 10.75 per box, billing was 25% of resolved requests and the corrected invoice came to USD 362.50. The last calculation used the supplied USD-per-EUR rate. Without a rate the model correctly explained the gap. It also withheld a draft for the missing delivery date.

Two tasks failed the independent content check. The inventory answer had the expected digits and three local calculations. The missing-backlog reply withheld drafting and gave no figures. Neither met the full wording and content rules. The runner discards rejected answers, so the precise failure in either case is unknown. The test stopped before saving these files. Only the benchmark has access to the expected answers. The person using Skydive needs to review its conclusions.

**Repeat on the committed build.** Both earlier misses passed. The model reconciled the inventory to 136 lamps with a shortage of three. It identified the missing starting backlog and withheld the draft. The unsupported delivery date still had no draft, but the explanation contained digits and failed the content check. An unsent delivery message correctly requested confirmation of 24 kits by 17:00 UTC. It cited two of the three expected passages. All eleven calculation tasks produced reviewed, independently checked files.

Across the two matched runs, 21 of 24 tasks passed twice and three passed once, for 45 of 48 attempts. Both runs withheld drafts on all three missing-input cases. Only four of those six explanations passed the full content check. Repeated synthetic tasks cannot establish an overall desktop success rate.

**Earlier misses.** The first two runs had content mismatches on the inventory, deadline and unsent message, plus two unusable reads. The first 20-task run had an unusable region correction and offered a result as sufficiently supported despite a missing exchange rate. The revised instructions define sufficiency against the original requested outcome. The second 20-task run missed the opening backlog after a response with no usable result. Reviewing the files revealed a signed amount described as “-3 lamps lower”. The final scorer rejects double negatives. Applying this stricter rule to earlier saved files also rejects an earlier queue answer that combined a decrease with a parenthesized negative percentage. The table preserves the scores recorded at the time.

Across the six document runs, 238 of 240 calls supplied 383,093 reported tokens. Including the scroll probes gives 262 requests and 416,767 reported tokens. Missing usage and total cost are unknown. None of these diagnostics supplies a [physical trial](../ROADMAP.md#core-milestones-ad).

### Desktop checks on bcaec11

The offline browser release run passed 11 suites on an Apple Silicon Mac, including all 68 launcher journeys and 330 typed planner checks. The locally built preview passed its ad hoc signature check, verified Whisper Base and completed seven Pi comparisons with effects disabled. No microphone was opened.

In a separate disposable Chrome profile the accessibility driver changed, revised and restored a text field. The browser observed no changes to the nearby input, password or verification-code fields. Ten local file organization checks passed. The Reports fixture matched two reordered frames with no selection change.

The first read-only AppKit editor series stopped at the blank case with no usable accessibility structure. Two fresh series then classified all six cases each. The empty field was settable with unknown enablement in both runs. This is a reproducible distinction in the fixture. Spoken Pages creation, human takeover and independent Windows 11 and Office observations remain pending.

The [hosted Windows job](https://github.com/PansaLegrand/open-source-skydive/actions/runs/50023427857/job/154202438060) passed 24/24 loopback workflows with 21 saved files, three withheld drafts and eleven tasks with local arithmetic. It also reported seven Pi comparisons and a foreground resize and restore in a disposable window. The workflow source and top-level launcher context are simulated, including a Mac-style app list. This job tests the Windows build, native writer and separate Windows probes. It cannot certify the Windows 11 and Office user experience.

As a second reader, macOS `textutil` extracted the exact title and paragraphs from all 41 files in the two matched hosted runs. A separate local test loaded a sample invoice in isolated Chrome. Its accessibility text matched the expected source, the scripted planner selected three passages and the native calculations returned USD 362.50. The independent ZIP/XML check and `textutil` agreed on that file too.

The first hosted Apple Silicon assignment was cancelled before any steps ran because GitHub could not allocate a machine. The [retried macOS job](https://github.com/PansaLegrand/open-source-skydive/actions/runs/50023427857/job/154212726948) passed the 24 loopback workflows with the same counts as Windows, all seven Pi comparisons and the native WebView check. The [main workflow](https://github.com/PansaLegrand/open-source-skydive/actions/runs/50023427857) finished successfully with both voice component jobs. The uploaded builds are temporary development artifacts.

The separate [Intel Mac fallback](https://github.com/PansaLegrand/open-source-skydive/actions/runs/50024451109) passed all 24 workflow checks but failed overall. The core subprocess returned no test receipts or diagnostic category beyond a nonzero exit. Launcher interactions reached 49/68 passes at the 120-second suite timeout. The remaining cases supplied no result. The fallback now compiles core tests in a separate visible step and allows 45 minutes for the cold job. The aggregate launcher test process has five minutes. Individual test timeouts, required cases and product timing requirements are unchanged.

### Intel Mac test startup

The [second Intel run](https://github.com/PansaLegrand/open-source-skydive/actions/runs/50028300119) on `2e9a058` completed all 68 launcher cases in 138 seconds and passed the 24 workflows. Core tests compiled successfully but the next process exited in 123 ms without reporting a single test. The run failed. The release report did not retain loader messages, so the exact cause on that machine is unknown.

A local Intel reproduction linked the same static Swift capture bridge into a small x86-64 executable at Rust's reported default deployment target of 10.12. The loader could not find `@rpath/libswiftCore.dylib`. Adding `-Wl,-rpath,/usr/lib/swift` allowed the executable to start. Builds targeting 10.15 and 11.0 already referenced the system runtime directly. The probe loaded symbols only and never captured a window.

The workspace now supplies the system Swift run path for Intel Mac binaries, including tests and examples outside Tauri. The standalone desktop build keeps its own fallback. Intel CI lists the compiled tests before running them so the loader must start and any error is visible. Listing alone awards no test credit.

## Continuous presentation work

**17 December 2026 · Apple Silicon Mac · development after `d242618`.** [Reference task](continuous-work.md) · [Reproduction commands](../benchmarks/presentation/README.md). The ordinary desktop composer and the [saved-copy utility](document-copies.md) have unchanged presentation capabilities. These experiments use a desktop test binary. All presentation content comes from invented Harbor Printworks data.

**Typed sequence.** The first request plans five slides. The benchmark stops creation after the second slide, requests cream pages and terracotta accents, enlarges the selected title and makes it a little smaller. It interrupts a proposed edit before dispatch, replaces the heading, moves a chart 64 pixels, undoes just that move and applies the typography to the remaining work. It then resumes creation, selects slide two again and tests an unsupported send request. The completed draft has five pages, three native charts and thirteen verified state changes. No send operation is available. The deliverable must survive an independent read of text, sizes, geometry, styling, slide order, chart categories, values and embedded workbook cells. All seventeen deliberate corruptions must fail.

**Interactive surface.** A separate offline trial drove the isolated Chrome panel with real keyboard input and Escape. It paused, changed the title twice, changed colors, resumed and exported through Pi and the Rust worker. The five planner replies used loopback. Six additional panel tests use a simulated native boundary. The [draft tests](../apps/desktop/src-tauri/src/session/composition/tests.rs) cover bystanders, stale selection, reused IDs, superseded work, unknown receipts and late completion. Layout fit is an estimate. A file passing structural checks can still have poor writing or visual design.

### Keynote 14.4

The opt-in Mac test opens a new synthetic import, saves a private local Keynote file, selects the intended slide and verifies title changes, one permitted operation at a time. The final scripted run observed 47, 55 and 52 pt on slide two. The other four title sizes held steady. Keynote exported a new PPTX and closed the clean test document. The independent reader found all five slides, three editable charts and matching worksheet data. It rejected ten controls including a missing edit, mismatched title runs, reordered slides and a swapped chart workbook. The package and layout inspections found no issues in this sample. Keynote can normalize positioning, theme and chart details. Microsoft PowerPoint did not run.

**Earlier failures and safeguards.** Eight development runs requested the Keynote option with a scripted planner. Two completed. One helper failed to start, one launch stopped on input, one verifier rejected a changed manifest schema before launch and one save could not be confirmed. In a separate early run Keynote autosaved an unsaved synthetic import into iCloud on the first edit. The host rejected the changed location. Independent read-only inspection found 55 pt on the intended title and no change to the other four sizes. No further action was taken on that file. The adapter now requires an exclusive, verified, nonsynced local save before allowing edits. It never retries an uncertain mutation. A later run stopped when reading object positions disturbed selection. The final check avoids position queries on other slides. It compares the native title role and a separate inventory of text, fonts and sizes. Identical caption wording alone cannot identify the title.

### Hosted text trials

Each row counts a complete development attempt. Kie Responses used `gpt-6-sol` and low reasoning effort. No app data, screen image or microphone input went to the provider. The model saw only synthetic text and draft state. The first two runs requested the in-memory workflow and verified PowerPoint export. The others requested the additional Keynote test. File creation alone earns no live editor credit.

| Attempt | Result | Metered calls | Reported tokens |
|---|---|---:|---:|
| Initial 11 instructions | Verified the file, including three editable charts | 11/11 | 13,644 |
| Added a palette correction | All 12 steps and export passed | 12/12 | 15,926 |
| First combined trial | File passed. An identical title and caption blocked the native read | 12/12 | 15,849 |
| Rechecked title role | The live title changed from 44 to 52 to 49 pt. Keynote exported a readable deck. Ten negative controls passed separately | 14/14 | 19,454 |
| Added explicit live slide selection | No response on the last draft instruction. No Keynote launch | 11/12 | 14,684 |
| Fresh run | Draft passed. Initial selection changed during the Keynote observation. No edit | 12/12 | 16,537 |
| Fresh run with revised readback | Draft passed. Keynote selected slide two and increased 44 to 52 pt. Input interrupted the second size request before dispatch | 14/14 | 20,154 |

Across these seven runs, six produced independently checked draft files. Of five runs requesting native control, one completed the whole sequence. That run verified the intended slide's title by index before the explicit visible-slide check was added. The latest scripted run passed with that additional check. The latest hosted run left the second change unissued. The input monitor alone cannot establish who interrupted or why. No operation was replayed to settle uncertainty.

In total 86 of 87 calls reported 116,248 tokens. The unreported usage and cost are unknown. Runs used evolving prompts, checks and native adapters. They do not give a product-wide success rate. A 20–30 minute human session, interruption by real speech, restart recovery, independent Windows PowerPoint trials and sustained editing in a user-selected deck remain open. No result enters the paired physical ledger.

## Developer preview 0.7.3-dev.3

**Mac voice regression · 17 December 2026.** A user reported a brief Listening state followed by “Paused” and “Speech input interrupted.” Five Core Audio process queries after the failure all reported zero active Skydive input streams. A registered audio client by itself does not establish capture. Those observations describe the state after the interruption. No microphone audio or device callback trace was collected from that attempt.

The old local capture path started its audio tap before scheduling the receiver. It revoked the session on the sixth queued 20 ms block. The [Swift converter test](../scripts/voice-conversion.swift) fed two seconds of synthetic tone and a short silence tail without opening a device. On the test Mac, first taps of 9,001 input samples produced 25, 9, 9 and 4 whole blocks at 16, 44.1, 48 and 96 kHz. Repeated 4,800-sample callbacks at 44.1 kHz peaked at ten blocks. Repeated 5,120-sample callbacks at 48 kHz peaked at nine for mono Float32 and interleaved stereo Int16.

Replaying those seven burst patterns with the receiver deliberately held until each callback finished interrupted six on the previous five-slot queue. The revised queue preserved order and completed all seven. The tests also check invalidation, overflow, delayed blocks, stale voice errors and a missed UI event. This demonstrates one plausible mechanism for the original failure. It cannot identify that particular device event or establish real speech accuracy. A live microphone trial remains separate.

During a separate manual retest on the patched Mac preview, a read-only Core Audio check observed the app go from zero active input streams to one for 213 consecutive samples, then back to zero. The polling interval was approximately 400 ms. The check queried input activity only. It did not collect audio or transcripts, distinguish a manual stop from the session timeout, or score recognition or physical takeover.

## Developer preview 0.7.3-dev.4

The operator reported briefly seeing a transcription followed by Listening without a visible task result. A process input flag cannot prove that words were recognized. The prior build did not retain a transcript log, and we cannot reconstruct the words or establish which stage was reached. The old mic button collapsed the editor. The compact panel displayed a partial for up to one second and a generic listening label with a review hint for a final. Five seconds of initial silence was a diagnostic check for the earlier audio interruption. The app has no such delay.

The [new flow](offline-voice.md#when-you-see-words-but-nothing-opens) keeps a visible composer open. The compact panel shows an abbreviated final bound to the original review, with no approval token. New speech invalidates it. Reopening a review cannot trigger automatic sharing. Native tests distinguish a partial, decoding, a final awaiting review, a superseding onset, discarded input and Stop. The 71 headless launcher cases include the resolved-only event used by the native recognizer, opt-in automatic planning on fresh visible speech and refusal to resubmit an old review.

The optional first-session developer diagnostic reports fixed stage names only. `Final` is a decoder output, `Review` is a native review and `Accepted` consumes the one-time sharing choice. None of these events proves an application launched or a document opened. Verify the intended app separately.

In a consented Mac trial the status-only trace showed speech, preview, decoding, final and review. Another onset followed by a discarded candidate retired the review. The session ended without an acceptance event. This establishes that the recognizer produced a final and that no planning approval reached the host in that session. It cannot distinguish a deliberate correction from background noise. The follow-up UI makes the action option primary and describes the data shared by each choice separately.
