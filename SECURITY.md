# Security and privacy

The current desktop binary changes only a bundled sample editor. It has no global input injector, screen capture service, microphone listener, cloud authentication or external plugin loading. The web interface can call only the practice commands implemented by the host. The optional ink color lives in local web storage. Clear it by unchecking Remember.

The opt-in benchmark scripts send fixed synthetic text and generated audio to providers you select. Configure secrets as private process environment variables. Only use trusted providers. Do not share credentials or custom endpoints in issues, screenshots, logs, crash reports, build artifacts or recordings. There is no remote service needed to run the offline suite.

## Reporting

Use GitHub's private vulnerability reporting option under Security when available. Otherwise contact the repository owner through a private channel before sharing technical details. Include the tested commit, OS, affected component and a minimal synthetic reproduction. Omit secrets and personal data. If a credential was exposed, revoke it with its issuer immediately.

## Scope

Treat sample UI events as untrusted if porting to external control. WebView assertions are sufficient only for a contained demonstration. A production host must independently validate target scope, consent, revision, outcome and the local stop signal. See [memory and trust](docs/memory-and-trust.md). The current builds are development previews without publisher certification.
