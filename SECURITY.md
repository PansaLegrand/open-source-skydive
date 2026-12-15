# Security and privacy

The compact native launcher opens an installed application in response to a typed command. That application may use its own account, permissions, network and startup behavior. Use trusted installed apps. The launcher matches the full name, rejects ambiguous results and does not accept arbitrary paths, shell command lines, URLs or arguments. It has no access to the opened application's contents.

On macOS the launcher passes a resolved installed bundle path to the OS. On Windows a fixed PowerShell script matches the application name as data in the local AppsFolder and invokes its default verb. The typed command is never inserted into script source. A managed device that prohibits this integration may report a launch failure. Do not weaken device policies.

The separate practice editor is excluded from the launcher IPC by a native window and page check. It stores only the optional ink color locally. Uncheck Remember to remove it. The current app has no global input injector, screen capture service, microphone listener, cloud authentication or external plugin loading.

The opt-in benchmark scripts send fixed synthetic text and generated audio to providers you select. Configure secrets as private process environment variables. Only use trusted providers. Do not share credentials or custom endpoints in issues, screenshots, logs, crash reports, build artifacts or recordings. There is no remote service needed to run the offline suite.

## Reporting

Use GitHub's private vulnerability reporting option under Security when available. Otherwise contact the repository owner through a private channel before sharing technical details. Include the tested commit, OS, affected component and a minimal synthetic reproduction. Omit secrets and personal data. If a credential was exposed, revoke it with its issuer immediately.

## Scope

Treat sample UI events as untrusted if porting to external control. WebView assertions are sufficient only for a contained demonstration. A production host must independently validate target scope, consent, revision, outcome and the local stop signal. See [memory and trust](docs/memory-and-trust.md). The current builds are development previews without publisher certification.
