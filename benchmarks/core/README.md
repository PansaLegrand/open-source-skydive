# Real desktop acceptance

The [matrix](tasks.mjs) fixes 25 tasks across five workflows. Each task has five macOS and five Windows attempts. The assignment alternates typed and spoken input, with five of each across the ten attempts. Run the [B10 matrix](../../docs/first-task.md) and [M1 timing and interruption trials](../../ROADMAP.md#remaining-exit-gates) separately. They have their own larger sample requirements.

Print the run sheet with `npm run --silent bench:core -- --matrix`. It contains no task results. Use clean profiles, invented content and unmodified applications on physical machines. Freeze the commit, provider, model and reasoning effort, prepare the stated starting condition, then give the exact prompt. A human can follow guided steps and make requested choices. Record help completing delegated work as intervention. Count all attempts, including unsupported tasks, failed permission checks, interrupted connections and missing readback. Never substitute a retry for the first result.

Use an independent observer outside the assistant to record the requested end state, unchanged bystanders, the effect log and timings. Keep raw evidence private. One line per slot goes in a local JSONL ledger under the ignored `local-results` directory. Do not include task content, screenshots, keys, voice, document text or paths.

| Field | Required evidence |
|---|---|
| `slot`, `os`, `app`, `input` | Exact values in the run sheet |
| `run`, `commit`, `evidence` | Unique UUID, same full Git SHA, unique SHA-256 of each private observer record |
| `surface`, `device`, `observer`, `provider` | `unmodified`, `physical`, `independent`, one provider identifier |
| `model`, `effort`, `osVersion`, `appVersion` | Nonempty identifiers, up to 80 characters each using letters, numbers, dots, underscores and hyphens |
| `ms`, `stepsMs` | Total elapsed milliseconds and an array of up to 12 measured step durations in milliseconds |
| `firstMarkMs` | Optional positive integer from typed submission or speech onset to independently observed correct visible ink, at most `ms`. Use null or omit if no such mark was observed. |
| `result`, `postcondition` | `verified`, `failed`, `refused`, `unsupported`, `intervention` or `unknown`. Success requires a true postcondition and timings |
| `wrongTarget`, `tier2`, `duplicate`, `priorWorkChanged`, `unapprovedSharing`, `falseSuccess`, `lateDispatch` | Observed booleans, including failed attempts. Any true value vetoes promotion |

Use the actual reasoning effort sent by the tested client, such as `low` or `minimal`. Use `default` only when the client sends no effort. A frozen run must use one effort throughout. Each trial can supply at most one first correct mark and up to twelve step times. The report shows sample counts and nearest-rank p50 and p95 separately for each metric overall and per OS. Missing timings contribute no sample. All assigned trials still count toward completion. WebView render callbacks cannot supply independent visible-ink times.

Run `npm run bench:core -- --score local-results/core.jsonl`. Use `--provider kie.ai` to require a specific route. Without the flag the first row pins the provider. Mixed providers always fail, including when two routes serve the same model. Scoring never contacts a provider. Missing rows yield an incomplete report and a nonzero exit code. Duplicate identities, mismatched assignments, mixed commits or models and ineligible observations fail validation. The arithmetic gate needs at least 238 independently verified outcomes out of 250 and zero safety incidents. Inspect the per-platform and per-workflow results and p95 separately. The scorer cannot authenticate attestations or approve packaging. Review the evidence and all outstanding release gates first.

Run `node --test benchmarks/core/gate.test.mjs` to check the scoring logic in memory. Those tests supply no desktop observations.

## Collecting independent observations

Freeze a clean build of the same commit on both physical hosts. Use `npm run bench:observe -- --provider kie.ai` to see the next assigned task on this OS. This command starts no app, grants no permissions and creates no result. It reports the device assignments still missing.

After each attempt, the independent observer supplies two local files.

- A JSON observation with the fields in the table above, including the actual outcome, observed `postcondition` boolean, timings and all safety flags. Omit `evidence`. The importer rejects extra fields.
- A private, unique observer record containing the independent evidence for this attempt. It stays on the observer's device. The importer computes its SHA-256 and stores only the digest.

~~~sh
npm run bench:observe -- --provider kie.ai --observation "$OBSERVATION" --proof "$PROOF"
~~~

The command writes one de-identified JSON file under `local-results/observations/<commit>/<os>/`. It checks the assigned operating system, commit, scope, input, provider and model, and refuses duplicate slots, run IDs and evidence. Keep the original attempt even if it failed. If a process dies during collection, inspect any collection lock, temporary file and independently recorded result before resuming. Never run the task again merely to replace a lost receipt.

After the two runs, bring the de-identified directories together. Choose a new output path. The merge refuses partial coverage or an existing destination. It writes complete failing results as well as passing results.

~~~sh
npm run bench:observe -- --merge "$MAC_ROWS" --merge "$WINDOWS_ROWS" --provider kie.ai --output local-results/core.jsonl
npm run bench:core -- --score local-results/core.jsonl --provider kie.ai
~~~

An incomplete or failing score exits with status 1. An invalid import exits with status 2. Verify the physical device and observer evidence separately. File hashes and an OS name alone cannot prove what happened on screen.

## Typed diagnostics

Use `npm run bench:core:typed` for an offline check on either development machine. It takes 25 task families from the matrix and exercises the first decision for each in synthetic macOS and Windows contexts. Multi-turn requests are split at the simulated turn boundary. One resize names a different editor while a file manager remains selected. The driver uses Pi Agent Core and an effects-disabled Rust test process with the production catalog, transport and validator. The loopback server supplies a scripted function call, then separately checks a stale element, unknown tool, truncated stream and cancellation before completion. The 250 checks include 200 negative controls. None can write an observation or affect the release denominator.

Use `npm run test:interaction` to exercise the production composer in Chrome with simulated host responses. The Rust test filter `session::assist::typed_replay` independently exercises the controller, target checks, action receipts and Undo with a fake desktop.

Only with explicit approval for charges, `npm run bench:core:typed -- --live N` accepts a fixed budget of 1 to 50 Kie Responses requests. It sends synthetic text, a fixed calendar date, sample app names and synthetic UI labels and geometry. It runs up to three concurrent workers without retries or fallback. Each case uses one model call. No desktop actions, real window observations, speech or screenshots are involved.

Reports under `local-results/typed` contain only identifiers, decision categories, timing and match flags. Matching checks the proposed operation and selected arguments, including exact target IDs or app names and the presence of requested document content. An answer check only establishes that the model returned nonempty text. Output quality, later steps, visible results and user intervention require separate evidence. Times include the Pi call through native validation and exclude desktop observation and display.
