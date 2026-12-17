# Use voice on this device

The development build uses automatic language detection for each Whisper utterance. Apple Speech remains an English fallback. Whisper runs on the CPU without an account, network connection or installed Apple speech asset.

## Try a useful request

1. Open Open Source Skydive. Click the symbol and the microphone. On Mac you can also hover over the symbol or press Command Shift Space when registered. On Windows keep the model file beside the executable.
2. Allow microphone access if you want to speak. Speak as soon as **Listening** appears. There is no five-second wait. Start in a quiet room. Use **Stop** on screen whenever possible if a spoken command is missed.
3. Say “Create a document titled Meeting Notes with text Review the July metrics.” Pause briefly so Skydive can transcribe the whole request.
4. Review the final words and choose **Plan task with app list**. If you started from the compact symbol on Mac, click **Heard · Click to review** to open the request first. This stops listening and shares the final transcript and app inventory with the configured model. Check the proposed title and words before saving a new file.
5. Try “Replace Draft with Final in my presentation.” Check the capitalization of both words before choosing a file. [Replacement is case-sensitive](document-copies.md). The app never overwrites a source.

Say “Wait” to pause and continue. Saying “Stop” ends this session if recognized. Moving the pointer during a preview interrupts a pending window operation. A new speech onset revokes old work even before the next words are available. A change already sent to an app can still require inspection. Recognition can mishear background speech. It does not authenticate the speaker.

## When you see words but nothing opens

Clicking the microphone in an open composer keeps it visible. The input cue distinguishes quiet, low input, sound, detected speech, decoding and unclear speech. A level is only feedback. A preview can change or disappear during decoding. After a complete request, look for **Mic on · Review your request**. The compact symbol also shows a shortened final for review. A fresh sound can invalidate that review immediately. If the app asks you to repeat, speak the entire request again.

By default **Plan task with app list** sends the reviewed words and app context to the configured planner. Use **Share text only** for a question. Neither simply speaking nor reopening an old review approves a request. The session option in Settings applies only to a fresh final while the composer is visible. The native review expires after 30 seconds. Stop and Mute retire it.

## When listening ends early

On Mac, **Starting microphone** covers device setup and waiting for the first audio block. **Listening** means local voice is active. **Stopping microphone** can appear briefly during shutdown. A failed session shows **Listening ended**. Open the symbol for details. The app retains the current failure message in memory until Stop or a new turn. Opening the details does not restart capture.

- For a microphone access message, review **System Settings → Privacy & Security → Microphone** for the copy you opened.
- For missing audio, check **System Settings → Sound → Input**. Try the built-in microphone and make sure another Skydive copy is not running.
- For delayed audio or an overrun, the app stops to avoid acting on an incomplete command. Start a fresh request or type. Note the exact message if it recurs.

**Mute** or **Stop** ends local listening. Collapsing the composer or saying “Wait” keeps the session available for a correction. If the system microphone indicator stays visible, check which application is using the input in Control Center. Voice and screen sharing and the optional interrupt monitor for spoken replies have separate controls.

## What happens locally

Sessions last up to 90 seconds. The microphone is off at launch. The recognizer starts after the user requests voice. The detector processes 20 ms mono blocks, keeps 240 ms of leading audio and normally closes an utterance after 500 ms of quiet. Keep each request below 15 seconds. Overlong audio is discarded through the next quiet interval. Silence, a dropped block or an incomplete result does not authorize an action.

Whisper can show provisional words during a longer utterance. The first preview becomes eligible after one second. Later snapshots use the latest six seconds at most every 700 ms. When the utterance ends, a separate pass transcribes the complete command. This is incremental local decoding. Short commands may go straight to the final result.

Interim words never choose a target. For a contextual task, **Plan in** the named window adds visible labels, row names, control states and recent turns. Review every proposed effect.

For an unresolved final question, **Share text only** sends only the reviewed transcript to your configured planner. If you explicitly selected an identifiable window, **Guide with labels** can include its title, app, geometry, cursor and accessible control metadata after separate approval. Both choices stop listening. Neither includes audio, images or prior turns. The hosted voice and screen guide is a separate opt-in. There is no automatic cloud fallback or spoken reply.

A Mac build without bundled weights uses Apple Speech when a supported offline English locale is available. That path also needs Speech Recognition permission. Windows without the local model supports typing. If a bundled file fails verification, restore the verified build. No failure silently starts a hosted recognition service.

## Build and verify

Node.js 22.19+, curl, CMake, LLVM with libclang and the [desktop prerequisites](../CONTRIBUTING.md#setup) are required for the developer commands below. The packaged app does not require those tools.

- Run `npm run build:voice:mac` on a Mac or `npm.cmd run build:voice:windows` on Windows. A one-time build step downloads the pinned [model](https://huggingface.co/ggerganov/whisper.cpp/blob/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.bin) over HTTPS and verifies its length and SHA-256. It is cached under ignored `models/`. The app can also install verified weights through the explicit [Settings download](desktop-preview.md#try-it-on-a-mac).
- On Mac, keep the application bundle intact. On Windows keep `open-source-skydive.exe`, `ggml-base.bin` and `whisper-license.txt` together in the same folder. See the [model and runtime notices](whisper-license.txt). Windows CPU builds target modern x64 hardware. Physical devices still need qualification.
- Run `npm run voice:check` to verify the cache offline. Running the app executable with `--verify-voice-model` checks the installed model and loads the decoder without a microphone. Model setup is separate from any paid service probe.
- Use `npm run test:vad` for the standalone activity detector and `npm run test:asr` for the separate decoder and model library. They can run concurrently in headless jobs. Use `npm run test:voice-host` for the integration with capture, queues, cancellation and device conversion. These checks require no weights or microphone.
- A Windows source build needs libclang on PATH or `LIBCLANG_PATH` pointing at its directory. Generate bindings for the target instead of setting `WHISPER_DONT_GENERATE_BINDINGS`. Cached bindings built with the latter option may require `cargo clean --manifest-path apps/desktop/src-tauri/Cargo.toml -p whisper-rs-sys` once.
- On a Mac with the Samantha system voice, run `npm run bench:offline-voice`. Six fixtures score transcription, handoff and interruption. The independent save check injects a fixed document proposal. It exercises no remote model or microphone.
- Run `npm run bench:vocabulary` for an isolated comparison with the proposed static prompts and five noise controls. The glossary variants are test-only. The separate `bench:voice` command uses external services.

[Results and outstanding hardware tests](benchmarks.md#offline-voice-replay) · [Roadmap](../ROADMAP.md#todos-for-human-and-hardware-review)
