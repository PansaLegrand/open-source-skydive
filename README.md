# Open Source Skydive

[![macOS and Windows benchmarks](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml/badge.svg)](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml) · [Apache 2.0](LICENSE) · [Roadmap](ROADMAP.md) · [Benchmark results](docs/benchmarks.md)

**A compact macOS and Windows assistant for opening apps, reviewing AI drafts and getting screenshot guidance.** Start with `open notion` in the native launcher. It uses the operating system and needs no account or model.

## What's in 0.2.1

| Try this | What happens |
|---|---|
| **Plan a project in Notion** | A configured planner drafts the title and body. Review the result before saving or transferring it. |
| **Save in Documents** | The app writes a new text file and compares its contents after reading it back. |
| **Open Notion** | Open the installed app and use the copy controls. Automatic private-page creation is a separate, confirmed action requiring a Notion personal access token. |
| **+ Screenshot** | Attach an image and ask where to click. A vision model proposes a control and the app draws a yellow mark on the preview. |
| **Practice** | Follow the pencil in a sample editor and test pause, correction and undo offline. |

**[Setup, privacy and walkthrough](docs/agent-preview.md)** · [Synthetic screenshot to try](benchmarks/fixtures/export.jpg)

The current build handles typed requests and one screenshot at a time. Live voice, marks on other applications and arbitrary desktop control remain future work. App launches run locally. With a configured planner, other submitted requests and selected images are sent to your chosen service. Use Settings to connect for the session. No provider credential or language-model endpoint is bundled.

## Try it

**Native launcher.** Download a `launcher-` artifact from a successful [GitHub Actions run](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml) on main. Artifacts last seven days. Extract the archive. On macOS extract the inner ZIP as well. Open the app on Mac or run open-source-skydive.exe on Windows. These developer builds use ad-hoc signing on macOS without notarization, and lack Windows publisher signatures. You can also [build locally](#build-from-source).

| Example | What it does |
|---|---|
| `open Notion` | Requests launch of a matching local app |
| `launch Visual Studio Code` | Matches a multiword name if installed |
| `start Calculator` | Works where the installed app has that display name |

Mac searches top-level .app bundles in /Applications, /System/Applications, their Utilities folders and the user's Applications directory. Windows matches the local AppsFolder display name. Use the name on your machine. Matching is case-insensitive. Partial matches, multiple matching entries, paths, URLs and command lines are unsupported. No app store search or web fallback. A launch request does not confirm the app has finished loading.

### Optional practice editor

The large editor is a guided simulation. The **Practice editor** button in the native launcher opens it separately. The older practice-only ZIP contains no launcher. If you only see Format and the colored pencil, switch back to the Local launcher or download 0.1.1.

![Practice editor showing a yellow pencil mark around Portrait in an open menu](docs/assets/practice.png)

For a browser preview open [apps/desktop/ui/index.html](apps/desktop/ui/index.html) from a local checkout beside its assets. Browser and practice commands never open installed apps.

1. Click **Format** and follow the pencil. Move the toolbar to see the highlight follow the control.
2. Type **Actually, square**. Choose **Do it** to hand over the remaining practice steps.
3. Press **Esc** mid-action, check the current state, then choose **Do it** again.
4. Use **Undo** after a completed change. The ink preference is stored only if you check the box. Uncheck it to forget.

## Build from source

Install [Tauri's platform prerequisites](https://v2.tauri.app/start/prerequisites/) including stable Rust and the platform toolchain. Run these commands in a terminal. The Windows commands also work in PowerShell.

~~~sh
git clone https://github.com/PansaLegrand/open-source-skydive.git
cd open-source-skydive
cargo run --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
~~~

The UI is bundled from source. The app itself needs no Node.js installation. For benchmark development use Node.js 22.19 or newer. CI uses Node 24.

~~~sh
npm ci --ignore-scripts
npm test
cargo test --locked
npm run test:desktop
~~~

The last command simulates a launch, rejects an invalid request, checks a scripted draft preview, opens the practice window, exercises guidance, interruption, a correction, a format change and undo, then exits without launching third-party software. See the [developer guide](CONTRIBUTING.md) for individual checks and packaging.

## What did testing find?

| Test | Observation |
|---|---|
| Two simulated actions, interrupt after the first | Pi steering let the second run 25/25 times. Abort and a separate instruction check each suppressed it 25/25 times. |
| Rust policy | Seven tests including 10,000 deterministic iterations cover stale targets, cancellations, unknown results and mismatches. |
| Opt-in live probes | The revised planner classified 10/10 short text cases. A voice correction still failed once despite an exact normalized transcript. |

These results concern narrow fixtures. They do not establish desktop task accuracy or a speed advantage. [Methods, configurations and failure data](docs/benchmarks.md) include instructions for choosing your own LLM base URL. No endpoint or key is required for the default suite.

## Design and development

| Document | Read it for |
|---|---|
| [Product RFC](docs/product.md) | Target users, first minute, interaction rules, explicit exclusions |
| [Architecture](docs/architecture.md) | Runtime boundaries, Pi, Codex, action checks, native adapters |
| [Models and voice](docs/models.md) | Local packages, streaming, interruption, provider contracts |
| [Memory and permissions](docs/memory-and-trust.md) | Retention, provenance, recovery, confirmation and deletion |
| [Benchmarks](docs/benchmarks.md) | Reproduction, measured failures and next evaluation |
| [Roadmap](ROADMAP.md) | Milestones, acceptance criteria and platform gates |
| [Contributing](CONTRIBUTING.md) · [Security](SECURITY.md) | Test commands, changes, responsible reporting |

This is an independent project inspired by [OpenAI's public Skydive announcement](https://openai.com/index/meet-skydive/). It is unaffiliated with OpenAI and does not include its proprietary implementation. Original code is licensed under [Apache 2.0](LICENSE). Dependencies and optional models retain their own licenses.
