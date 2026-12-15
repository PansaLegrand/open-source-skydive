# Open Source Skydive

[![macOS and Windows benchmarks](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml/badge.svg)](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml) · [Apache 2.0](LICENSE) · [Roadmap](ROADMAP.md) · [Benchmark results](docs/benchmarks.md)

A desktop assistant for learning software and working by voice. Point to a control, follow a hand-drawn hint, then say “actually, square” or “finish this step” without starting over. The first targets are **macOS and Windows**.

**Today you can try the interaction in a private practice editor.** It accepts typed phrases and example commands, draws on its own window, changes the sample canvas and supports Stop and Undo. It works offline without an account. The practice app has no microphone, screen recording, external app control or connected AI. A separate developer benchmark tests real speech and language providers.

![Practice editor showing a yellow pencil mark around Portrait in an open menu](docs/assets/practice.png)

## Try it

**Quick preview.** Download the source and open [apps/desktop/ui/index.html](apps/desktop/ui/index.html) in a browser alongside its CSS and JavaScript. This file preview demonstrates the interaction without the native controller.

**Native practice build.** On [GitHub Actions](https://github.com/PansaLegrand/open-source-skydive/actions/workflows/benchmarks.yml), open a successful code run on main. Platform artifacts last seven days. The Mac artifact contains a second ZIP with the app. The Windows artifact includes open-source-skydive.exe. These are developer builds. macOS uses an ad-hoc signature without notarization and Windows builds lack a publisher signature. Use a local source build if your OS blocks a download.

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

The last command opens a test window, exercises guidance, interruption, a correction, a format change and undo, then exits. See the [developer guide](CONTRIBUTING.md) for individual checks and packaging.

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
