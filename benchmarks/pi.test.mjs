import assert from "node:assert/strict";
import test from "node:test";
import { runFunctions } from "../apps/desktop/pi/functions.mjs";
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
    ["source", ["answer"]],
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

test("browser functions preserve provider call IDs and consume only verified results", async () => {
  const calls = [];
  const actions = [
    { kind: "function", id: "idA", name: "type_text", args: { element_id: "filter", text: "Sales" } },
    { kind: "function", id: "idB", name: "scroll", args: {} },
    { kind: "function", id: "idC", name: "click_element", args: { element_id: "link-2" } },
  ];
  let index = 0;
  await runFunctions(
    "Read the report.",
    async (call) => {
      calls.push(call);
      if (call.op === "model") return actions[index] ?? { kind: "summary" };
      if (call.op === "perform") return { kind: "tool_result", id: call.id, revision: ++index + 1 };
    },
    new AbortController().signal,
  );
  assert.deepEqual(
    calls.filter((c) => c.op === "perform"),
    actions.map(({ kind, ...fn }) => ({ op: "perform", ...fn })),
  );
  assert.deepEqual(calls.at(-2).results, [
    { id: "idA", revision: 2 },
    { id: "idB", revision: 3 },
    { id: "idC", revision: 4 },
  ]);
  assert.equal(calls.at(-1).op, "finish");
});

test("browser functions stop on takeover, missing or substituted receipts and replayed IDs", async () => {
  for (const mode of ["stop", "missing", "wrong", "duplicate", "unsupported"]) {
    const abort = new AbortController(),
      calls = [];
    await assert.rejects(
      runFunctions(
        "Find the report.",
        async (call) => {
          calls.push(call.op);
          if (call.op === "model")
            return {
              kind: "function",
              id: "single",
              name: mode === "unsupported" ? "send_mail" : "scroll",
              args: {},
            };
          if (mode === "stop") abort.abort();
          if (mode === "missing") return { kind: "unknown" };
          return { kind: "tool_result", id: mode === "wrong" ? "different" : "single", revision: 2 };
        },
        abort.signal,
      ),
    );
    assert.deepEqual(
      calls,
      mode === "unsupported"
        ? ["model"]
        : mode === "duplicate"
          ? ["model", "perform", "model"]
          : ["model", "perform"],
    );
  }
});

test("an app transition keeps one Pi conversation and waits for the new disclosure", async () => {
  for (const mode of ["allow", "cancel", "lost", "wrong"]) {
    const calls = [],
      gate = Promise.withResolvers(),
      waiting = Promise.withResolvers(),
      abort = new AbortController();
    const result = runDesktopTurn(
      {
        task: "Open my browser and find yesterday’s report.",
        scope: "task",
        canInspect: true,
        canStep: true,
      },
      async (call) => {
        calls.push(call);
        if (call.op === "await_step") {
          waiting.resolve();
          return gate.promise;
        }
        if (call.op === "observe") return { kind: "observed", stable: true };
        return {
          kind: "proposed",
          decision: call.after == null || mode === "wrong" ? "open_for_task" : "guide_element",
        };
      },
      abort.signal,
    );
    await waiting.promise;
    assert.deepEqual(
      calls.map((c) => c.op),
      ["infer", "await_step"],
    );
    if (mode === "cancel") abort.abort();
    gate.resolve(mode === "lost" ? { kind: "unknown" } : { kind: "verified", receipt: 3 });
    if (mode !== "allow") await assert.rejects(result);
    else await result;
    if (mode === "cancel" || mode === "lost") assert.equal(calls.length, 2);
    else {
      assert.deepEqual(calls[2].menu, {
        profile: "launch",
        decisions: ["answer", "guide_element", "clarify"],
      });
      assert.equal(calls[2].after, 3);
      assert.deepEqual(
        calls.map((c) => c.op),
        mode === "wrong"
          ? ["infer", "await_step", "infer"]
          : ["infer", "await_step", "infer", "observe", "finish"],
      );
    }
  }
});

test("Teach follows four updated views without offering an actuator", async () => {
  let calls = 0, clicks = 0;
  const trace = [];
  await runDesktopTurn({ task: "How do I export?", scope: "guide" }, async req => {
    trace.push(req.op);
    if (req.op === "infer") {
      assert.deepEqual(req.menu.decisions, ["answer", "guide_element"]);
      return ++calls < 4 ? {kind:"next_guide"} : proposed;
    }
    if (req.op === "observe") { clicks++; return {kind:"observed",stable:false}; }
    assert.equal(req.op,"finish");
  }, new AbortController().signal);
  assert.equal(clicks,3);
  assert.equal(calls,4);
  assert.deepEqual(trace,["infer","observe","infer","observe","infer","observe","infer","finish"]);
  await assert.rejects(runDesktopTurn({task,scope:"guide"},async()=>({kind:"window_step"}),new AbortController().signal));
});

test("a reviewed app can resume the same goal with verified window steps and fresh IDs", async () => {
  const calls = [];
  let receipt = 0;
  await runDesktopTurn({ task: "Open my editor, widen its window and select Layout.", canInspect: false, canStep: false },
    async call => {
      calls.push(call);
      if (call.op === "await_step") return { kind: "verified", receipt: ++receipt, window_actions: true, can_inspect: true };
      if (call.op === "finish") return;
      if (!call.after) return {kind:"proposed",decision:"open_for_task"};
      assert.equal(call.menu.profile, "progress");
      assert(call.menu.decisions.includes("window_step"));
      assert(call.menu.decisions.includes("inspect_control"));
      assert(call.menu.decisions.includes("edit_draft"));
      for (const forbidden of ["open_app","open_for_task","request_search_scope","move_files"])
        assert(!call.menu.decisions.includes(forbidden));
      if (call.after === 1) return {kind:"window_step"};
      return {kind:"proposed",decision:"window_action"};
    }, new AbortController().signal);
  assert.deepEqual(calls.map(c=>c.op),["infer","await_step","infer","await_step","infer","finish"]);
  assert.equal(calls.at(-1).decision,"window_action");
});

test("a public search can be proposed without a selected window and never schedules a generic app launch", async () => {
  const calls = [];
  await runDesktopTurn({ task:"search sport in youtube", canInspect:false, canStep:false }, async call => {
    calls.push(call);
    if (call.op === "infer") {
      assert(call.menu.decisions.includes("request_search_scope"));
      return {kind:"proposed",decision:"request_search_scope"};
    }
  }, new AbortController().signal);
  assert.deepEqual(calls.map(c => c.op), ["infer","finish"]);
  assert.equal(calls.at(-1).decision,"request_search_scope");
});

test("one Pi conversation reconsiders a partial proposal, executes, verifies and returns to the whole goal", async () => {
  const trace = [];
  const replies = [
    {kind:"reconsider"},
    {kind:"reviewed"},
    {kind:"await_tools", decision:"create_document"},
    {kind:"granted", turn:11},
    {kind:"function", name:"open_window", id:"open-1", args:{target:"control-1",activity:"Inspecting"}},
    {kind:"tool_result", id:"open-1", revision:1},
    {kind:"function", name:"new_document", id:"new-2", args:{target:"control-2",activity:"Inspecting"}},
    {kind:"tool_result", id:"new-2", revision:2},
    {kind:"return_task",id:"follow-3"},
    {kind:"granted",turn:12},
    {kind:"await_tools",decision:"request_search_scope"},
    {kind:"granted",turn:13},
    {kind:"function",name:"observe",id:"check-4",args:{target:"control-1",activity:"Inspecting"}},
    {kind:"tool_result",id:"check-4",revision:1},
    {kind:"summary"},
    {kind:"closed"},
  ];
  await runDesktopTurn({task:"Make a working draft, then look up a phrase."}, async call => {
    trace.push(call);
    return replies.shift();
  }, new AbortController().signal);
  assert.equal(replies.length,0);
  assert.deepEqual(trace.map(c=>c.op),["infer","review","infer","await_tools","model","perform",
    "model","perform","model","await_goal","infer","await_tools","model","perform","model","finish"]);
  assert.deepEqual(trace[8].results,[{id:"open-1",revision:1},{id:"new-2",revision:2}]);
  assert.deepEqual(trace[9],{op:"await_goal",id:"follow-3"});
  assert.deepEqual(trace[12].results,[]);
  assert.deepEqual(trace.at(-1),{op:"finish",decision:"answer"});
});

test("Stop, an invalid grant or a missing receipt cannot cause a fallback action",async()=>{
  for(const mode of ["abort","lost","bad-grant","repeat-check"]){
    const controller=new AbortController();
    const calls=[];
    await assert.rejects(runDesktopTurn({task:"An unrelated goal"},async call=>{
      calls.push(call.op);
      if(mode==="repeat-check") return call.op==="review"?{kind:"reviewed"}:{kind:"reconsider"};
      if(call.op==="infer") return {kind:"await_tools",decision:"create_document"};
      if(call.op==="await_tools"){
        if(mode==="abort") controller.abort();
        return {kind:"granted",turn:mode==="bad-grant"?0:1};
      }
      if(call.op==="model")return {kind:"function",name:"open_window",id:"x",args:{target:"control-1",activity:"Inspecting"}};
      return {kind:"tool_result",id:"other",revision:1};
    },controller.signal));
    assert.equal(calls.filter(op=>op==="perform").length,mode==="lost"?1:0);
  }
});

test("recoverable native tool diagnostics return to Pi for self-correction without bypassing receipt checks", async () => {
  const calls = [];
  const replies = [
    { kind: "function", id: "try-1", name: "click_element", args: { element_id: "stale-link" } },
    { kind: "tool_result", id: "try-1", revision: 2, failed: true },
    { kind: "function", id: "try-2", name: "click_element", args: { element_id: "fresh-link" } },
    { kind: "tool_result", id: "try-2", revision: 3 },
    { kind: "summary" },
    { kind: "closed" },
  ];
  await runFunctions(
    "Open the Red Bull video.",
    async (call) => {
      calls.push(call);
      return replies.shift();
    },
    new AbortController().signal,
  );
  assert.equal(replies.length, 0);
  const modelCalls = calls.filter((c) => c.op === "model");
  assert.deepEqual(modelCalls[1].results, [{ id: "try-1", revision: 2, failed: true }]);
  assert.deepEqual(modelCalls[2].results, [
    { id: "try-1", revision: 2, failed: true },
    { id: "try-2", revision: 3 },
  ]);
  assert.equal(calls.at(-1).op, "finish");
});

test("visual_task supports up to two Retina zoom_region inspections before proposing an action", async () => {
  const menus = [];
  const calls = [];
  const replies = [
    { kind: "zoom_region", rect: [100, 50, 300, 150] },
    { kind: "zoomed", detail: 'AXButton("Filter")' },
    { kind: "zoom_region", rect: [140, 70, 220, 120] },
    { kind: "zoomed", detail: 'AXButton("Sort Ascending")' },
    { kind: "proposed", decision: "window_action" },
    null,
  ];
  await runDesktopTurn(
    { task: "Click the sort icon", scope: "visual_task", canStep: true },
    async (call) => {
      calls.push(call);
      if (call.op === "infer") menus.push(call.menu);
      return replies.shift();
    },
    new AbortController().signal,
  );
  assert.equal(menus.length, 3);
  assert.ok(menus[0].decisions.includes("zoom_region"));
  assert.ok(menus[1].decisions.includes("zoom_region"));
  assert.ok(!menus[2].decisions.includes("zoom_region"));
  assert.deepEqual(
    calls.map((c) => c.op),
    ["infer", "zoom_region", "infer", "zoom_region", "infer", "finish"],
  );
  assert.equal(calls.at(-1).decision, "window_action");
});

test("three-strike circuit breaker halts consecutive failed steps while resetting on recovery", async () => {
  // 3 consecutive failed tool results in runFunctions trips the circuit breaker.
  const fnReplies = [
    { kind: "function", id: "f-1", name: "click_element", args: { element_id: "a" } },
    { kind: "tool_result", id: "f-1", revision: 2, failed: true },
    { kind: "function", id: "f-2", name: "click_element", args: { element_id: "b" } },
    { kind: "tool_result", id: "f-2", revision: 3, failed: true },
    { kind: "function", id: "f-3", name: "click_element", args: { element_id: "c" } },
    { kind: "tool_result", id: "f-3", revision: 4, failed: true },
  ];
  await assert.rejects(
    runFunctions("Open item", async () => fnReplies.shift(), new AbortController().signal),
    /3 consecutive failed steps/,
  );

  // 2 step_failed followed by a verified step resets the strike counter, whereas 3 consecutive halts.
  const recoverReplies = [
    { kind: "window_step" },
    { kind: "step_failed", receipt: 1, reason: "Transient modal" },
    { kind: "window_step" },
    { kind: "step_failed", receipt: 2, reason: "Stale target" },
    { kind: "window_step" },
    { kind: "verified", receipt: 3 },
    { kind: "window_step" },
    { kind: "step_failed", receipt: 4, reason: "Shift" },
    { kind: "proposed", decision: "answer" },
    null,
  ];
  await runDesktopTurn(
    { task: "Complete steps", canStep: true },
    async () => recoverReplies.shift(),
    new AbortController().signal,
  );

  const stuckReplies = [
    { kind: "window_step" },
    { kind: "step_failed", receipt: 1, reason: "Miss 1" },
    { kind: "window_step" },
    { kind: "step_failed", receipt: 2, reason: "Miss 2" },
    { kind: "window_step" },
    { kind: "step_failed", receipt: 3, reason: "Miss 3" },
  ];
  await assert.rejects(
    runDesktopTurn(
      { task: "Stuck loop", canStep: true },
      async () => stuckReplies.shift(),
      new AbortController().signal,
    ),
    /No verified observation|3 consecutive unverified steps/,
  );
});
