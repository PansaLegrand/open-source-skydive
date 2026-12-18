# Contributing

Read [AGENT.md](AGENT.md) and the [roadmap](ROADMAP.md) first. Start with a reproducible failure. Keep each change tied to an outcome a user can see in a real desktop session.

- **M1 · Integrated session.** Start with the [Pages request and acceptance matrix](docs/first-task.md). Use one [compact interface](docs/product.md) for both input methods. Connect voice, scoped observation, a real reversible action, user takeover, independent verification and a live overlay in one flow. A guide-only demo or simulated actuator covers part of this milestone.
- **M2 · Generalization.** Repeat on unrelated software, both target platforms and varied layouts. Identify application-specific dependencies.
- **M3 · Performance.** Record timing, failures and cost for the complete session. Preserve independent readback and immediate local cancellation.
- **M4 · Consumer delivery.** Qualify offline operation, onboarding, installation and signed updates on clean systems.

Track missing human or device evidence in the [roadmap TODOs](ROADMAP.md#todos-for-human-and-hardware-review). Keep automated results and manual acceptance separate. Commit tested steps independently and move on to the next reproducible task.

## Setup

Use stable Rust with rustfmt and Clippy, CMake, libclang and the platform C++ toolchain. Node.js 22.19 or newer and npm are needed for the benchmark and smoke scripts. CI uses Node 24. Follow the [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/). macOS needs Xcode developer tools with Swift and an SDK containing ScreenCaptureKit. Windows needs MSVC C++ build tools, the Rust MSVC toolchain and WebView2. No global Tauri CLI is needed.

Desktop builds run `scripts/build-pi.mjs` through Cargo. Use Node 22.19 or later and install the locked npm dependencies first. Run `npm run test:pi` to exercise the loop offline. The generated worker is ignored by Git. Keep the Pi MIT and TypeBox notices in the bundle.

The [root workspace](Cargo.toml) builds three Rust crates. The [desktop workspace](apps/desktop/src-tauri/Cargo.toml) contains the app, the [offline ASR library](apps/desktop/src-tauri/asr/Cargo.toml) and the isolated [saved-file utility](apps/desktop/src-tauri/office/Cargo.toml). Update the corresponding lockfiles when dependencies change. Run these commands from the repository root with the default Cargo target directory.

~~~sh
npm ci --ignore-scripts --no-audit --no-fund
npm test
cargo fmt --all --check
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --manifest-path apps/desktop/src-tauri/Cargo.toml --all-targets -- -D warnings
cargo test --locked
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
npm run test:desktop
~~~

Use npm.cmd on Windows if PowerShell blocks the wrapper. The native smoke test needs a graphical session. It checks simulated launches, cross-window command rejection, the unconfigured Live setup, scripted guidance, Stop and the practice sequence. It checks for an explicit success receipt and fails on timeout. It does not require real provider credentials, a microphone grant or an actual desktop edit.

Run `node scripts/check-contract.mjs --staged` after staging. It checks the source limits against the index, including partially staged files. CI runs the same source checks on the committed revision with `--head`. The default `npm test` check also covers new, unignored source files before staging. To enable the local check on a fresh clone, add `node scripts/check-contract.mjs --staged` to your existing Git pre-commit hook or create an executable hook with that command. Keep the [full verification list](AGENT.md#4-verify-before-committing) for every commit.

### Focused checks

Run `npm run test:vad` and `npm run test:asr` independently. Neither requires weights or microphone access. The [synthetic voice replay](docs/offline-voice.md) runs separately after model setup. Never commit weights or recordings.

~~~sh
cargo test --locked -p skydive-computer-use
cargo test --locked -p skydive-realtime-session --test replay
cargo test --locked -p skydive-controller --test scenarios
~~~

On macOS, exercise the Swift PCM converter with generated samples. This command does not start a microphone.

~~~sh
mkdir -p .local
xcrun swiftc -swift-version 5 -parse-as-library apps/desktop/src-tauri/src/voice/Microphone.swift scripts/voice-conversion.swift -o .local/voice-check
.local/voice-check
~~~

Use `npm run desktop` for raw typed debugging. For repeatable Mac testing, follow the [one-time signing setup](docs/desktop-preview.md#try-it-on-a-mac) and use `npm run dev:mac`. Save any unsent draft before restarting. Run `npm run check:access:mac` and `npm run check:chrome-ax:mac` against the installed signed preview whenever modifying macOS focus handoff, Accessibility traversal, browser actuation, or Quartz input synthesis (`cargo test` runs unsigned with `AXIsProcessTrusted() == false` and cannot catch WindowServer cooperative-activation or `CGEventTapLocation` regressions). The unqualified ZIP from `sh scripts/package-mac.sh` remains an ad-hoc CI artifact with a separate build identity.

For a manual Live test use a trusted development shell with SKY_LIVE_URL, SKY_LIVE_KEY and SKY_LIVE_MODEL already set. Launch the packaged binary from that shell so it inherits those values.

~~~sh
"$HOME/Applications/Skydive Preview/Open Source Skydive.app/Contents/MacOS/open-source-skydive"
~~~

Choose one disposable window on macOS 14 or newer with Screen Recording access. Select **Live**, verify the named window and sharing disclosure, then choose **Start sharing**. The service can incur charges. Check the microphone and screen indicators, ask for a visible control, interrupt, move the window and end the session. Confirm that capture and the guide stop. Report the actual device and provider coverage without publishing private endpoint values. On Windows, test that unavailable capture and Live features are clearly identified.

## Ownership

| Path | Responsibility |
|---|---|
| [crates/controller](crates/controller/) | Single-use authorization and reconciliation |
| [crates/computer-use](crates/computer-use/) | Window scope, coordinate handling, platform adapters, observation and fake execution |
| [crates/realtime-session](crates/realtime-session/) | Media timing, interruption, sampling and provider protocol |
| [session.rs](apps/desktop/src-tauri/src/session.rs) · [session/](apps/desktop/src-tauri/src/session/) | Native session owners, proposal/consent routing, file-move receipts, vision proofs, history and cancellation. Extend focused sub-modules rather than growing `session.rs` or `proposal.rs`. |
| [agent.rs](apps/desktop/src-tauri/src/agent.rs) · [agent/](apps/desktop/src-tauri/src/agent/) | Shared tool registry, streamed Responses/Chat function-call decoders and domain validation. Extend `WindowTool` or sub-modules rather than adding top-level `Plan` variants. |
| [listening.rs](apps/desktop/src-tauri/src/listening.rs) · [live.rs](apps/desktop/src-tauri/src/live.rs) · [voice](apps/desktop/src-tauri/src/voice/) | Explicit Live session, transport and macOS microphone bridge |
| [overlay.rs](apps/desktop/src-tauri/src/overlay.rs) · [UI](apps/desktop/ui/) | Native window behavior, visual marks and practice |
| [capabilities](apps/desktop/src-tauri/capabilities/) · [build.rs](apps/desktop/src-tauri/build.rs) | Per-window permissions and command manifest |
| [benchmarks](benchmarks/) · [scripts](scripts/) | Offline fixtures, optional provider probes, packaging and smoke runner |

Keep secrets, private endpoints, media and user transcripts out of version control. Add regression tests for stale proposals, input takeover, ambiguous outcomes and permission failures. Update the user-facing capability matrix and affected docs in the same commit. Distinguish a local check, a hosted runner result and an actual hardware/provider trial. See [Security](SECURITY.md).
