# Open Source Skydive

[![macOS and Windows benchmarks](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml/badge.svg)](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml) · [Apache 2.0](LICENSE) · [Agent Charter](AGENT.md) · [Roadmap](ROADMAP.md) · [Benchmark results](docs/benchmarks.md)

**An open-source computer-use copilot for macOS and Windows.** The goal is to talk while the assistant works in the app you already use, see which control it means and take over at any moment.

**First task.** Type [“open a new doc in pages”](docs/first-task.md). If Pages is installed, the local router offers **Open Pages only** or **Cancel** and keeps the full request. No document is created by Skydive. See the [roadmap](ROADMAP.md) and [interaction design](docs/product.md).

## 0.7.0-dev.0 · Developer preview

**Open the app and look near the top of your desktop.** Click the small symbol to type. On macOS hover over it and click the microphone, or use **Command Shift Space** if available, to start a local hands-free session. Click the microphone again to mute. **Stop** retires the task. The app starts with microphone and screen capture off.

Use **…** for preferences, an explicit target, attachments or optional hosted guidance. **Help & examples** contains Practice and the paired Mac sample. Ordinary requests go in the same field. Voice is experimental. Skydive checks the available English regions in your preferred order and keeps one supported on-device recognizer for the session. There is no automatic upload when recognition is unavailable. Windows has a native symbol and text entry. Its microphone backend is pending.

| Feature | macOS | Windows |
|---|---|---|
| Local exact-name app launches, practice editor, window list, static image guidance | Available | Available |
| Optional typed planner | Chat Completions or OpenAI Responses (including Kie), SSE or JSON | Same |
| Verified launch | Check for a frontmost matching bundle with a visible window. | Check for a new or focused window with the expected process name. Uncertain matches require reconciliation. |
| Native accessibility and scoped capture | AX controls with permission. In-memory ScreenCaptureKit snapshots require macOS 14+. | Read-only UI Automation for selected controls. Native capture pending. |
| Local Assist | Window width and supported Finder or Reports row selection. Only the verified Reports companion allows changing Show details or choosing Compact or Comfortable. Typed commands and optional on-device English voice. | Experimental typed width change and Undo on supported standard windows. No voice or control invocation. |
| Live voice + selected window | Optional Gemini Live guidance. Adaptive voice detection, local pointer alignment and up to one frame per second. No control actions. | Native microphone and screen backend pending |
| Local Stop | On-screen Stop and double Escape when OS input monitoring is available | Stop and double Escape on an accessible desktop |

Questions like “Why is format not available?” and “Point to the Save button” can go to guidance after review. An action word in a control label does not authorize the action.

### Try it

**Mac voice preview.** On a supported Mac, say “wider” from a disposable window. Check the app name and click **Use** on the symbol. When a question needs an optional planner, **Share text only** stops listening and sends just the reviewed question. [See the checks and limitations](docs/benchmarks.md#07-compact-desktop-entry).

1. Click the symbol and type `open Calculator`. This local command needs no endpoint or microphone. If verification times out, check whether the app opened before resuming. Skydive issues the launch once.
2. Try `open a new doc in pages`. Check the offer and press **Cancel**. If you explicitly choose **Open Pages only**, the verified outcome is an application launch.
3. With window permissions already granted, focus a disposable window, click the symbol and type `wider`. Check the suggested app before choosing **Use**. The handoff is experimental. Skydive checks focus after dismissing the field. It pauses on a different window, lost focus or new input.
4. On Mac use **… → Help & examples → Try a task** to exercise the [paired Reports app](docs/local-assist.md). **Practice** opens a private sample editor and requires no global permissions.
5. To ask a configured model for guidance, use **… → Settings** and review the destination before sending. The separate **Voice & screen sharing** experiment sends microphone and window data with permission. It only guides.
6. Collapse with the up arrow. Choose **… → Quit Skydive** to exit. On Windows the optional Ctrl+Alt+Space shortcut opens typing or stops active work.

**Privacy.** Selected content and submitted images can contain sensitive text. Live sends microphone audio and images of the selected window to the chosen service after confirmation. The model has no input-posting permission. No endpoint, account, key or model weights are included. See [security](SECURITY.md), [architecture](docs/architecture.md) and [provider evidence](docs/model-selection.md).

### Build from source

Install [Tauri’s platform prerequisites](https://v2.tauri.app/start/prerequisites/) including stable Rust and the platform toolchain. Run from the repository root:

~~~sh
git clone https://github.com/PansaLegrand/open-source-skydive.git
cd open-source-skydive
cargo run --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
~~~

The UI is bundled from source; running the app requires no Node.js installation. For tests and benchmarks use Node.js 22.19+ (CI uses Node 24):

~~~sh
npm ci --ignore-scripts
npm test
npm run bench:replay
npm run bench:b10
cargo test --locked
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
npm run test:desktop
~~~

For macOS use Xcode with a macOS 14.2+ SDK. After building, run `sh scripts/package-mac.sh --apps-only` and open `dist/Open Source Skydive.app`. Keep both apps in the same folder. A bare development executable cannot verify the companion or request microphone access. [CI](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml) retains test builds for seven days. Developer builds lack release signing and notarization.

The [interruption replay](docs/benchmarks.md#assist-replay) checks 128 paired interruptions, changed targets and uncertain receipts without a microphone. The [0.5 build checks](https://github.com/PansaLegrand/open-source-skydive/actions/runs/49628331860) passed on hosted Apple Silicon and Windows x64, including the Windows foreground resize trial. [Benchmark evidence](docs/benchmarks.md) also covers a Mac selection and resize trial with an external synthetic app, simulated interruptions, platform contracts and a loopback voice protocol test. Paid synthetic image and two-turn correction checks cover the typed planner. A real hosted Gemini Live session, physical device parity and voice-driven native edits remain unqualified.

## Future supervised workflows

The [company billing acceptance case](docs/company-billing.md) exercises the proposed path from local documents to a reviewed change, private payment handoff, invoice corrections and a follow-up reminder. `npm run bench:billing` checks the synthetic rules and restarts a worker before and after a mock support submission. `npm run bench:recovery` prints both outcomes. Each leaves two invoices pending until independent reissue evidence arrives. On a Mac, `npm run bench:certificates` generates and reads synthetic PDFs locally. `npm run bench:ocr` tests image-only scans with Apple Vision. Scanned IDs require manual review even at maximum confidence. The development app does not accept a folder of company documents. **Do not use the current preview with real certificates, payment screens or billing credentials.** Secure handoff and long-running, resumable automation are not available.

## Design and development

| Document | Read it for |
|---|---|
| [Agent Charter](AGENT.md) | North star, hard anti-drift rules, layout, and required verification |
| [Skydive Deep Research](docs/skydive-research.md) | Full analysis of OpenAI Skydive, OSS alternatives, and modular real-time architecture |
| [OSWorld & Modularity](docs/osworld-and-modularity.md) | OSWorld / OSWorld 2.0–2.1 ecosystem, SOTA lessons, and per-component fine-tuning & upgrade blueprint |
| [Product decision](docs/product.md) | Compact desktop symbol, first minute, permissions, Stop and follow-up |
| [B10 · First task](docs/first-task.md) | Launch versus document creation, negative cases and acceptance criteria |
| [Architecture](docs/architecture.md) | Two-tier native/planner runtime, ADRs 01–04, per-window capabilities |
| [Models and voice](docs/models.md) | Local VAD/ASR/VLM candidates, streaming, interruption, provider contracts |
| [Memory and permissions](docs/memory-and-trust.md) | Retention, provenance, recovery, confirmation, and deletion |
| [Benchmarks](docs/benchmarks.md) | Reproduction, measured failures, and next evaluation |
| [Roadmap](ROADMAP.md) | Milestones, acceptance criteria, and platform gates |
| [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) | Test commands, changes, and responsible disclosure |

This is an independent project inspired by [OpenAI’s public Skydive announcement](https://openai.com/index/meet-skydive/). It is unaffiliated with OpenAI and contains none of its proprietary implementation. Original code is licensed under [Apache 2.0](LICENSE).
