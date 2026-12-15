# Contributing

Start with a failing or incomplete fixture. Link each change to one [roadmap](ROADMAP.md) milestone and keep commits reviewable. Describe what changed from the user's perspective, which checks ran and what remains untested.

## Environment

- macOS development needs Apple's command line tools and Rust. Windows development needs the Microsoft C++ build tools, Rust MSVC toolchain and WebView2. Follow the [Tauri prerequisite guide](https://v2.tauri.app/start/prerequisites/). No global Tauri CLI is required.
- Use stable Rust including rustfmt and Clippy. Install Node 24 with npm for benchmark work. The default practice UI uses browser APIs and bundled assets. Do not load third-party scripts from a CDN.
- Two Cargo lockfiles are intentional. The root workspace keeps the policy crate dependency-free. The separate desktop manifest pins the native GUI dependency graph and references that crate by path. Commit both lockfiles when relevant.
- Run commands at repository root. Do not set CARGO_TARGET_DIR for the native smoke script. It expects Cargo's default debug output location.

## Prepare a change

~~~sh
npm ci --ignore-scripts --no-audit --no-fund
npm test
cargo fmt --all --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo fmt --manifest-path apps/desktop/src-tauri/Cargo.toml --check
cargo test --locked --manifest-path apps/desktop/src-tauri/Cargo.toml
npm run test:desktop
~~~

On Windows use npm.cmd if PowerShell prevents invoking the npm script wrapper. The native smoke test simulates the external launch and uses real launcher and practice windows and requires a desktop session. The script checks for an explicit pass receipt and fails on timeout. A web preview cannot replace this check. Run `npm run desktop` for manual use.

On macOS run `sh scripts/package-mac.sh` after the debug build. It creates a local ad-hoc app, includes the icon and checks the extracted signature. The Windows binary is under apps/desktop/src-tauri/target/debug. None of these steps signs for public distribution.

## What to change

| Path | Responsibility |
|---|---|
| benchmarks/interrupt.mjs | Scripted Pi ordering benchmark |
| benchmarks/provider.mjs | Explicitly enabled text and speech experiments |
| crates/controller | Transport-independent action validation |
| apps/desktop/ui | Local app launcher, sample editor, command grammar, drawing and native smoke sequence |
| apps/desktop/src-tauri | Window, native commands and in-process controller |
| scripts | Cross-platform smoke runner and local Mac packaging |

Add behavioral assertions to the closest suite. For an action add a positive control and cover a missing target, changed view, late cancellation and missing evidence. For rendering, provide an anonymized screenshot and test high DPI and reduced motion. For models, report both errors and successful cases. Avoid committing private inputs, provider credentials, endpoint values, user transcripts, model binaries, debug profiles or recordings.

GitHub Actions runs both platforms for code changes. Documentation-only pushes skip the native build. Release readiness additionally needs real-device checks in the roadmap. Report hosted runner evidence and physical-device evidence separately.
