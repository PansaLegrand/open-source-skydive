# Open Source Skydive

[![macOS and Windows benchmarks](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml/badge.svg)](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml) · [Apache 2.0](LICENSE) · [Agent Charter](AGENT.md) · [Roadmap](ROADMAP.md) · [Benchmark results](docs/benchmarks.md)

**An open-source computer-use copilot for macOS and Windows.** The goal is to talk while the assistant works in the app you already use, see which control it means and take over at any moment.

**Next design · planned.** One small symbol at the top of the desktop opens a single conversation for typing, speaking and interrupting. The [roadmap](ROADMAP.md) starts with [“open a new doc in pages”](docs/first-task.md). Today `open Pages` can launch the app. Creating and verifying the document is still planned. [See the proposed interaction](docs/product.md).

## 0.6.0-dev.0 · Developer preview

**On a Mac, open Open Source Skydive and click Try sample.** Keep the matching Skydive Reports app beside it. On first use you may see **Sample setup**. Choose **Open Practice** to try the private editor without permissions, or review the two Mac access requests and click **Check again**. With both permissions, the sample opens in a separate window and Assist prepares `Toggle Show details`. Click **Run once**, switch to Reports and hold still. Check the bottom line for “Row 1 of 4”. Try **Undo toggle or resize** the same way. [Manual test guide](docs/local-assist.md). No account or API key is needed.

On either platform, choose an ordinary disposable window, click **Assist**, choose **Wider +80** and return to that window. After it changes, try **Undo resize**. Use **Stop** to interrupt pending work.

Try a correction in **Assist**. Ask “Find the second report”, change the order in Skydive Reports, then say or type “Wait, the blue one”. Check the corrected guide. “Select it” requests one selection. Finder checks the matched item’s local file identity before selection. A second match prompts for the full name. Voice references are valid only for the next utterance.

**Live is experimental and guide-only.** It cannot click, type into applications or edit documents. The first complete voice-controlled task is still [M1](ROADMAP.md). The former Notion and document-specific workflows were removed from the core. Start with a disposable test window and no personal data.

| Feature | macOS | Windows |
|---|---|---|
| Local exact-name app launches, practice editor, window list, static image guidance | Available | Available |
| Optional typed planner | Chat Completions or OpenAI Responses (including Kie), SSE or JSON | Same |
| Verified launch | Check for a frontmost matching bundle with a visible window. | Check for a new or focused window with the expected process name. Uncertain matches require reconciliation. |
| Native accessibility and scoped capture | AX controls with permission. In-memory ScreenCaptureKit snapshots require macOS 14+. | Read-only UI Automation for selected controls. Native capture pending. |
| Local Assist | Window width and supported Finder or Reports row selection. Only the verified Reports companion allows changing Show details or choosing Compact or Comfortable. Typed commands and optional on-device English voice. | Experimental typed width change and Undo on supported standard windows. No voice or control invocation. |
| Live voice + selected window | Optional Gemini Live guidance. Adaptive voice detection, local pointer alignment and up to one frame per second. No control actions. | Native microphone and screen backend pending |
| Local Stop | On-screen Stop and double Escape when OS input monitoring is available | Stop and double Escape on an accessible desktop |

### Try it

1. Type `open Calculator` using the installed name on your machine. No model required. The local matcher checks visible app bundles on Mac or AppsFolder names on Windows. It rejects paths, URLs, arguments and ambiguous matches.
2. For a typed guide, choose Chat Completions or [OpenAI Responses](docs/models.md#responses-planner) in Settings and enter your trusted service root, model and key if required. Select one window and ask “Where is the format control?” Review the data disclosure. A semantic mark can follow an accessible control after you return to the target. A static image mark stays on the image.
3. On a Mac, use the app bundle and [Live setup](docs/models.md#live-setup) for the opt-in microphone experiment. You must provide a separate supported Gemini Live connection. Selecting a window or launching the app alone starts no transmission.
4. Use Stop to discard pending work. Stop cannot recall an OS operation already dispatched. Check unresolved outcomes before continuing. Practice is a separate offline rehearsal with its own controller.

On Windows, choose a standard, unmaximized disposable window fully on one display. Open **Assist**, choose **Wider +80**, return to the selected window and hold still. Try **Undo resize** after checking the result. See [supported window types](docs/local-assist.md#windows-resize).

Windows Guide can index supported buttons, checkboxes, radio buttons, menu items and tabs in a selected window. It does not operate those controls. See the [Windows test](docs/benchmarks.md#windows-control-discovery) and hardware TODOs.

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
