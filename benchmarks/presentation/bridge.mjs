// The test worker owns all planner credentials, staged arguments and write paths.
// Pi can ask to apply only an opaque token. No user window enters this bridge.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { createInterface } from "node:readline";
import { setTimeout as delay } from "node:timers/promises";
import { runScopedFunctions } from "../../apps/desktop/pi/functions.mjs";
import { plannerProfile } from "../release/planner.mjs";
import { build } from "../core/workflows/bridge.mjs";
import { loopback } from "./offline.mjs";

const registrations = [
  {
    schema: {
      name: "apply_reviewed_change",
      description: "Apply one native, already validated change.",
      parameters: { type: "object", properties: {}, additionalProperties: false },
    },
  },
];

export async function connect({ live, journal, interactive = false, keynote = false }) {
  const binary = build();
  const server = live ? null : await loopback();
  const profile = live ? plannerProfile() : server.profile;
  if (live) {
    const url = new URL(profile.SKY_LLM_BASE);
    assert(
      url.protocol === "https:" &&
        /(^|\.)kie\.ai$/i.test(url.hostname) &&
        profile.SKY_LLM_PROTOCOL === "responses",
      "Use the authorized Kie Responses text profile.",
    );
  }
  const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)));
  const worker = spawn(
    binary,
    ["--ignored", "--exact", "session::studio::conversation", "--nocapture"],
    {
      stdio: ["pipe", "pipe", "inherit"],
      env: {
        ...env,
        ...profile,
        ...(keynote && { SKY_PRESENT_KEYNOTE: "1" }),
        SKY_TYPED_MODE: live ? "live" : "offline",
      },
    },
  );
  const exited = once(worker, "close");
  const pending = [];
  worker.stdin.on("error", () => {});
  const lines = createInterface({ input: worker.stdout, crlfDelay: Infinity });
  lines.on("line", (line) => {
    if (keynote && line.startsWith("KEYNOTE ")) {
      const observation = JSON.parse(line.slice(8));
      console.log("Keynote", observation.action, observation.status);
      journal({ event: "keynote", ...observation });
      return;
    }
    if (!line.startsWith("STUDIO ")) return;
    const next = pending.shift();
    if (!next) {
      worker.kill();
      return;
    }
    clearTimeout(next.timer);
    try {
      next.resolve(JSON.parse(line.slice(7)));
    } catch {
      next.reject(Error("Invalid host receipt"));
    }
  });
  worker.once("close", () => {
    for (const item of pending.splice(0)) {
      clearTimeout(item.timer);
      item.reject(Error("The native process exited before readback."));
    }
  });
  function send(input) {
    return new Promise((resolve, reject) => {
      if (worker.exitCode !== null || worker.killed) {
        reject(Error("Session unavailable."));
        return;
      }
      const timer = setTimeout(() => worker.kill(), keynote ? 150000 : live ? 65000 : 18000);
      pending.push({ resolve, reject, timer });
      worker.stdin.write(JSON.stringify(input) + "\n");
    });
  }
  let active, stopping;
  async function stop() {
    if (stopping) return stopping;
    active?.abort();
    stopping = send({ op: "stop" })
      .then((r) => r.result.state)
      .finally(() => {
        stopping = null;
      });
    return stopping;
  }
  const calls = [];
  return {
    model: profile.SKY_LLM_MODEL,
    calls,
    stop,
    async snapshot() {
      return (await send({ op: "snapshot" })).result.state;
    },
    async mirror(phase, revision) {
      assert(keynote && !interactive);
      const row = await send({ op: "mirror", phase, revision });
      if (!row.result?.verified)
        throw Error(
          row.failure ||
            "Could not verify the live Keynote step. Inspect the original trial before proceeding.",
        );
      return row.result;
    },
    async publish(revision) {
      return (await send({ op: "publish", revision })).result;
    },
    async request(
      task,
      script,
      { observe = () => {}, interruptAt, interruptBefore = false, stepDelay = 0 } = {},
    ) {
      if (active || stopping) throw Error("Another instruction is pending.");
      const controller = new AbortController();
      active = controller;
      let started = false,
        done,
        paused,
        steps = 0,
        revision;
      server?.arm(task, script);
      const exchange = async (call) => {
        const first = call.op === "model" && !started;
        if (first) {
          started = true;
          journal({ event: "request", index: calls.length + 1 });
        }
        const response = await send(first ? { ...call, task } : call);
        if (first) {
          const { status, tokens } = response;
          calls.push({ status, tokens });
          journal({ event: "response", index: calls.length, status, tokens });
          server?.check();
        }
        const reply = response.result;
        if (!reply) throw Error(response.failure || "No proposal was received.");
        if (first && interruptBefore && reply.kind === "function") paused = await stop();
        if (call.op === "perform") {
          assert.equal(reply.id, call.id);
          assert.equal(reply.state.revision, reply.revision);
          assert.equal(reply.state.unresolved, false);
          if (revision !== undefined) assert.equal(reply.revision, revision + 1);
          revision = reply.revision;
          steps++;
          await observe(reply);
          if (steps === interruptAt) paused = await stop();
          else if (stepDelay && reply.state.pending && !reply.state.paused)
            await delay(stepDelay, undefined, { signal: controller.signal });
        } else if (call.op === "finish") {
          assert.equal(done, undefined);
          done = reply;
        }
        return reply;
      };
      try {
        await runScopedFunctions(task, exchange, controller.signal, registrations);
        assert(done && started && (steps > 0 || done.clarification));
        return { ...done, steps, interrupted: false };
      } catch (error) {
        if (paused) return { state: paused, steps, interrupted: true };
        if (controller.signal.aborted && interactive) {
          if (stopping) await stopping;
          return { state: (await send({ op: "snapshot" })).result.state, steps, interrupted: true };
        }
        await stop();
        throw error;
      } finally {
        active = null;
      }
    },
    async close() {
      worker.stdin.end();
      try {
        assert.equal((await exited)[0], 0);
      } finally {
        server?.close();
      }
    },
  };
}
