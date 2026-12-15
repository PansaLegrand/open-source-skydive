# Open Source Skydive

An independent, open-source desktop assistant for macOS and Windows. The goal is to teach software with live annotations, accept corrections by voice and carry out scoped actions the user can verify.

**First milestone · interruption benchmark.** No desktop permissions, credentials, microphone or live model needed. Requires Node.js 22.19+ and npm.

~~~sh
npm ci --ignore-scripts
npm run bench
~~~

Pi Agent Core 1.10.0 receives two sequential simulated tool calls in a single response. After the first action, the harness tests an uninterrupted control, steering with “Stop”, aborting, and steering with a separate instruction version check. Each case runs 25 times. The test asserts which calls ran. Steering alone allows the second action. Abort and the version guard each suppress it. This is a deterministic ordering test. It cannot measure speech latency, real app behavior or model accuracy.

Independent project, unaffiliated with OpenAI. [Apache License 2.0](LICENSE).
