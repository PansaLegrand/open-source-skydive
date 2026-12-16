import assert from "node:assert/strict";
import test from "node:test";
import { runDesktopTurn } from "../apps/desktop/pi/loop.mjs";

const task = "Check Comfortable view first. Only then inspect details.";
const run = (exchange, canInspect = true, signal = new AbortController().signal) =>
  runDesktopTurn({ task, canInspect }, exchange, signal);
const inspect = (element_id) => ({ kind: "inspect_control", element_id });
const proposed = { kind: "proposed", decision: "answer" };

test("Pi carries ordered native tool results into each model turn", async () => {
  const calls = [];
  const replies = [
    inspect("view"),
    { kind: "state", on: true },
    inspect("details"),
    { kind: "state", on: false },
    proposed,
    null,
  ];
  await run(async (request) => {
    calls.push(request);
    return replies.shift();
  });
  const view = { element_id: "view", on: true };
  assert.deepEqual(
    calls.filter((c) => c.menu).map((c) => c.menu.profile),
    ["task", "checked", "checked"],
  );
  assert.deepEqual(
    calls.map(({ menu, ...rest }) => rest),
    [
      { op: "infer", checks: [] },
      { op: "inspect", element_id: "view" },
      { op: "infer", checks: [view] },
      { op: "inspect", element_id: "details" },
      { op: "infer", checks: [view, { element_id: "details", on: false }] },
      { op: "finish", decision: "answer" },
    ],
  );
});

test("Pi ends a one-shot answer with no tools", async () => {
  const trace = [];
  await run(async (call) => {
    trace.push(call.op);
    return proposed;
  }, false);
  assert.deepEqual(trace, ["infer", "finish"]);
});

test("Pi never retries a missing read or expands a read-only request", async () => {
  for (const [allowed, first, expected] of [
    [true, inspect("view"), ["infer", "inspect"]],
    [false, inspect("view"), ["infer"]],
    [true, { kind: "execute", command: "anything" }, ["infer"]],
  ]) {
    const trace = [];
    await assert.rejects(
      run(async (call) => {
        trace.push(call.op);
        return trace.length === 1 ? first : { kind: "state", on: null };
      }, allowed),
    );
    assert.deepEqual(trace, expected);
  }
});

test("Pi drops a delayed provider or observation after interruption", async () => {
  for (const phase of ["infer", "inspect"]) {
    const abort = new AbortController(),
      calls = [];
    const gate = Promise.withResolvers(),
      reached = Promise.withResolvers();
    const running = run(
      async (call) => {
        calls.push(call.op);
        if (call.op === phase) {
          reached.resolve();
          await gate.promise;
        }
        return call.op === "infer" ? inspect("view") : { kind: "state", on: true };
      },
      true,
      abort.signal,
    );
    await reached.promise;
    abort.abort();
    gate.resolve();
    await assert.rejects(running);
    assert.equal(calls.at(-1), phase);
  }
});

test("Pi waits for verification and scopes reads to the new window state", async () => {
  const seen = [],
    waiting = Promise.withResolvers(),
    receipt = Promise.withResolvers();
  const replies = [
    inspect("before"),
    { kind: "state", on: true },
    { kind: "window_step" },
    receipt.promise,
    inspect("after"),
    { kind: "state", on: false },
    proposed,
    null,
  ];
  const run = runDesktopTurn(
    { task, canInspect: true, canStep: true },
    async (call) => {
      seen.push(call);
      if (call.op === "await_step") waiting.resolve();
      return replies.shift();
    },
    new AbortController().signal,
  );
  await waiting.promise;
  assert.deepEqual(
    seen.map((c) => c.op),
    ["infer", "inspect", "infer", "await_step"],
  );
  receipt.resolve({ kind: "verified", receipt: 9 });
  await run;
  assert.deepEqual(
    seen
      .slice(4)
      .filter((c) => c.menu)
      .map((c) => c.menu.profile),
    ["progress", "checked"],
  );
  assert.deepEqual(
    seen.slice(4).map(({ menu, ...rest }) => rest),
    [
      { op: "infer", checks: [], after: 9 },
      { op: "inspect", element_id: "after" },
      { op: "infer", checks: [{ element_id: "after", on: false }], after: 9 },
      { op: "finish", decision: "answer" },
    ],
  );
});

test("unknown steps, denial and Stop never trigger another Pi request", async () => {
  for (const outcome of ["missing", "stop", "disallowed"]) {
    const seen = [],
      abort = new AbortController();
    await assert.rejects(
      runDesktopTurn(
        { task, canStep: outcome !== "disallowed" },
        async (call) => {
          seen.push(call.op);
          if (call.op === "infer") return { kind: "window_step" };
          if (outcome === "stop") abort.abort();
          return outcome === "missing" ? { kind: "unknown" } : { kind: "verified", receipt: 10 };
        },
        abort.signal,
      ),
    );
    assert.deepEqual(seen, outcome === "disallowed" ? ["infer"] : ["infer", "await_step"]);
  }
});

test("Pi scopes answers, visual guidance and launch follow-ups independently of phrasing", async () => {
  for (const [scope, names] of [
    ["text", ["answer"]],
    ["guide", ["answer", "guide_element"]],
    ["vision", ["answer", "guide_element", "guide_region", "clarify"]],
    ["launch", ["answer", "guide_element", "clarify"]],
    ["links", ["answer", "follow_link"]],
  ]) {
    for (const phrase of ["open Pages", "别打开应用，只告诉我怎么做。", "Select it."]) {
      const calls = [];
      await runDesktopTurn(
        { task: phrase, scope },
        async (call) => {
          calls.push(call);
          return call.op === "observe" ? { kind: "observed", stable: true } : proposed;
        },
        new AbortController().signal,
      );
      assert.deepEqual(calls[0].menu, { profile: scope, decisions: names });
      assert.deepEqual(calls.at(-1), { op: "finish", decision: "answer" });
    }
    await assert.rejects(
      runDesktopTurn(
        { task, scope },
        async () => ({ kind: "proposed", decision: "open_app" }),
        new AbortController().signal,
      ),
    );
  }
});

test("Pi removes unrelated decisions after inspecting a control and retires reads at the limit", async () => {
  const menus = [];
  const replies = [
    inspect("a"),
    { kind: "state", on: true },
    inspect("b"),
    { kind: "state", on: true },
    inspect("c"),
    { kind: "state", on: false },
    proposed,
    null,
  ];
  await run(async (call) => {
    if (call.op === "infer") menus.push(call.menu);
    return replies.shift();
  });
  assert.equal(menus.length, 4);
  assert.ok(menus[0].decisions.includes("draft_message"));
  for (const m of menus.slice(1)) {
    assert.equal(m.profile, "checked");
    assert.ok(!m.decisions.includes("open_app") && !m.decisions.includes("draft_message"));
  }
  assert.deepEqual(menus[3].decisions, ["answer", "window_action"]);
});

test("Pi discards a superseded guide and resolves one fresh view", async () => {
  for (const mode of ["changed", "drift", "lost", "cancel", "stable"]) {
    const abort = new AbortController(),
      trace = [];
    let observed = 0;
    const result = runDesktopTurn(
      { task: "Find yesterday's report", scope: "launch" },
      async (call) => {
        trace.push(call);
        if (call.op === "infer")
          return { kind: "proposed", decision: observed === 0 ? "guide_element" : "clarify" };
        if (call.op === "observe") {
          observed++;
          if (mode === "cancel") abort.abort();
          if (mode === "lost") throw Error("Window lost");
          return {
            kind: "observed",
            stable: mode === "stable" || (mode === "changed" && observed === 2),
          };
        }
      },
      abort.signal,
    );
    if (mode === "stable" || mode === "changed") {
      await result;
      assert.deepEqual(trace.at(-1), {
        op: "finish",
        decision: mode === "stable" ? "guide_element" : "clarify",
      });
    } else {
      await assert.rejects(result);
      assert.equal(trace.at(-1).op, "observe");
    }
    const expected = mode === "changed" || mode === "drift" ? 2 : 1;
    assert.equal(observed, expected);
    assert.equal(trace.filter((c) => c.op === "infer").length, expected);
    for (const call of trace.filter((c) => c.op === "infer")) {
      assert.deepEqual(call.checks, []);
      assert.equal(call.menu.profile, "launch");
    }
  }
});
