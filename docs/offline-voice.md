# Use voice on this device

The 0.7.3 voice build includes local English transcription. Whisper runs on the CPU without an account, network connection or installed Apple speech asset.

## Try a useful request

1. Open Open Source Skydive. Click the symbol and the microphone. On Mac you can also hover over the symbol or press Command Shift Space when registered. On Windows keep the model file beside the executable.
2. Allow microphone access if you want to speak. Wait for **Listening**. Start in a quiet room. Use **Stop** on screen whenever possible if a spoken command is missed.
3. Say “Create a document titled Meeting Notes with text Review the July metrics.” Pause briefly so Skydive can transcribe the whole request.
4. Click the symbol when it offers a document review. Check the exact title and words. Use **Save document** to choose a folder. Choosing the folder ends local listening and writes a new editable Word document. Cancel or type a corrected request if the words are wrong.
5. Try “Replace Draft with Final in my presentation.” Check the capitalization of both words before choosing a file. [Replacement is case-sensitive](document-copies.md). The app never overwrites a source.

Say “Wait” to pause and continue. Saying “Stop” ends this session if recognized. Moving the pointer during a preview interrupts a pending window operation. A new speech onset revokes old work even before the next words are available. A change already sent to an app can still require inspection. Recognition can mishear background speech. It does not authenticate the speaker.

## What happens locally

Sessions last up to 90 seconds. The microphone is off at launch. The recognizer starts after the user requests voice. The detector processes 20 ms mono blocks, keeps 240 ms of leading audio and normally closes an utterance after 500 ms of quiet. Keep each request below 15 seconds. Overlong audio is discarded through the next quiet interval. Silence, a dropped block or an incomplete result does not authorize an action.

Whisper can show provisional words during a longer utterance. The first preview becomes eligible after one second. Later snapshots use the latest six seconds at most every 700 ms. When the utterance ends, a separate pass transcribes the complete command. This is incremental local decoding. Short commands may go straight to the final result.

Try saying “Show me the Save button, please” when a unique accessible Save button is visible. Provisional ink is local and read-only. It expires on correction, uncertain focus or missing evidence. It does not click, select, send a transcript or become a reference for a later action.

For an unresolved final question, **Share text only** sends only the reviewed transcript to your configured planner. If you explicitly selected an identifiable window, **Guide with labels** can include its title, app, geometry, cursor and accessible control metadata after separate approval. Both choices stop listening. Neither includes audio, images or prior turns. The hosted voice and screen guide is a separate opt-in. There is no automatic cloud fallback or spoken reply.

A Mac build without bundled weights uses Apple Speech when a supported offline English locale is available. That path also needs Speech Recognition permission. Windows without the local model supports typing. If a bundled file fails verification, restore the verified build. No failure silently starts a hosted recognition service.

## Build and verify

Node.js 22.19+, curl, CMake, LLVM with libclang and the [desktop prerequisites](../CONTRIBUTING.md#setup) are required for the developer commands below. The packaged app does not require those tools.

- Run `npm run build:voice:mac` on a Mac or `npm.cmd run build:voice:windows` on Windows. A one-time build step downloads the pinned [model](https://huggingface.co/ggerganov/whisper.cpp/blob/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.bin) over HTTPS and verifies its length and SHA-256. It is cached under ignored `models/`. The app never downloads a model by itself.
- On Mac, keep the application bundle intact. On Windows keep `open-source-skydive.exe`, `ggml-base.bin` and `whisper-license.txt` together in the same folder. See the [model and runtime notices](whisper-license.txt). Windows CPU builds target modern x64 hardware. Physical devices still need qualification.
- Run `npm run voice:check` to verify the cache offline. Running the app executable with `--verify-voice-model` checks the installed model and loads the decoder without a microphone. Model setup is separate from any paid service probe.
- Use `npm run test:vad` for the standalone activity detector and `npm run test:asr` for the separate decoder and model library. They can run concurrently in headless jobs. Use `npm run test:voice-host` for the integration with capture, queues, cancellation and device conversion. These checks require no weights or microphone.
- A Windows source build needs libclang on PATH or `LIBCLANG_PATH` pointing at its directory. Generate bindings for the target instead of setting `WHISPER_DONT_GENERATE_BINDINGS`. Cached bindings built with the latter option may require `cargo clean --manifest-path apps/desktop/src-tauri/Cargo.toml -p whisper-rs-sys` once.
- On a Mac with the Samantha system voice, run `npm run bench:offline-voice`. The six original synthetic requests retain separate scoring. A seventh, paced recording measures whether a semantic mark is ready while the person would still be speaking. This fixture has no actual screen or microphone.
- Run `npm run bench:vocabulary` for an isolated comparison with the proposed static prompts and five noise controls. The glossary variants are test-only. The separate `bench:voice` command uses external services.

[Results and outstanding hardware tests](benchmarks.md#offline-voice-replay) · [Roadmap](../ROADMAP.md#todos-for-human-and-hardware-review)
