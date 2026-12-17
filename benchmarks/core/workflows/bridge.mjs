// Reuse the bundled Pi loop and the locked, test-only native worker. The
// production desktop has no input path for test jobs or arbitrary file paths.
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import assert from "node:assert/strict";
import { runDesktopTurn } from "../../../apps/desktop/pi/loop.mjs";
import { plannerProfile, testBinary } from "../../release/planner.mjs";
import { offline } from "./transport.mjs";

const clean = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)));

export function build() {
  const result = spawnSync(
    "cargo",
    [
      "test",
      "--locked",
      "--manifest-path",
      "apps/desktop/src-tauri/Cargo.toml",
      "-p",
      "open-source-skydive",
      "--no-run",
      "--message-format=json",
    ],
    { env: clean, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"], maxBuffer: 32 * 1024 * 1024 },
  );
  const binary = testBinary({ code: result.status, output: result.stdout });
  assert(binary, "Cannot build the native diagnostic.");
  return binary;
}
export async function openBridge(binary, live) {
  const local = live ? null : await offline();
  const settings = live ? plannerProfile() : local.settings;
  if (live) {
    let allowed = false;
    try {
      const u = new URL(settings.SKY_LLM_BASE);
      allowed = u.protocol === "https:" && /(^|\.)kie\.ai$/i.test(u.hostname);
    } catch {}
    assert(
      allowed && settings.SKY_LLM_PROTOCOL === "responses",
      "Use the authorized Kie Responses configuration.",
    );
  }
  const worker = spawn(
    binary,
    [
      "--ignored",
      "--exact",
      "session::proposal::publish::tests::workflows::source_documents",
      "--nocapture",
    ],
    {
      stdio: ["pipe", "pipe", "ignore"],
      env: { ...clean, ...settings, SKY_TYPED_MODE: live ? "live" : "offline" },
    },
  );
  const ended = once(worker, "close");
  worker.stdin.on("error", () => {});
  const reader = createInterface({ input: worker.stdout, crlfDelay: Infinity })[Symbol.asyncIterator]();
  let busy = false;
  async function send(payload) {
    assert(!busy, "Cannot reuse a pending request");
    busy = true;
    const timer = setTimeout(() => worker.kill(), live ? 55000 : 10000);
    try {
      worker.stdin.write(JSON.stringify(payload) + "\n");
      for (;;) {
        const line = await reader.next();
        assert(!line.done, "Missing native receipt");
        if (line.value.startsWith("WORKFLOW ")) return JSON.parse(line.value.slice(9));
      }
    } finally {
      busy = false;
      clearTimeout(timer);
    }
  }
  return {
    model: settings.SKY_LLM_MODEL,
    async infer(phase, f, task, review, onReceipt, surface) {
      assert(!surface || !live);
      assert(phase === "route" || phase === "read");
      const routing = phase === "route";
      const controller = new AbortController();
      let proposal,
        asked = false,
        finished = false;
      local?.begin(f, task, phase);
      await runDesktopTurn(
        { task, scope: routing ? "task" : "source", canStep: routing, canInspect: false },
        async (call) => {
          if (call.op === "infer" && !asked) {
            asked = true;
            const result = await send({
              phase,
              task,
              menu: call.menu,
              ...(!routing && { review, source: f.source, surface }),
            });
            proposal = result.result;
            onReceipt(
              result.status,
              result.tokens,
              proposal?.unexpected ?? proposal?.plan?.kind ?? "none",
            );
            local?.check();
            if (!proposal?.plan) throw Error("No matching proposal");
            return { kind: "proposed", decision: proposal.plan.kind };
          }
          if (
            call.op !== "finish" ||
            finished ||
            !proposal?.plan ||
            proposal.plan.kind !== call.decision
          )
            throw Error("Unverified turn");
          finished = true;
        },
        controller.signal,
      );
      assert(asked && finished && !proposal.automatic);
      return proposal;
    },
    async local(phase, data) {
      assert(phase === "draft" || phase === "save");
      const receipt = await send({ ...data, phase });
      assert(receipt.result && !receipt.status);
      return receipt.result;
    },
    async close() {
      local?.close();
      worker.stdin.end();
      assert.equal((await ended)[0], 0, "Workflow probe failed");
    },
    stop() {
      worker.kill();
      local?.close();
    },
  };
}
