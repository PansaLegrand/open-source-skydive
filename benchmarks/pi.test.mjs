import assert from "node:assert/strict";
import test from "node:test";
import { runDesktopTurn } from "../apps/desktop/pi/loop.mjs";

const task = "Check Comfortable view first. Only then inspect details.";
const run = (exchange, canInspect = true, signal = new AbortController().signal) =>
  runDesktopTurn({task, canInspect}, exchange, signal);
const inspect = element_id => ({kind:"inspect_control", element_id});
const proposed = {kind:"proposed"};

test("Pi carries ordered native tool results into each model turn", async () => {
  const calls = [];
  const replies = [inspect("view"), {kind:"state",on:true},
    inspect("details"), {kind:"state",on:false}, proposed, null];
  await run(async request => {
    calls.push(request);
    return replies.shift();
  });
  const view = {element_id:"view",on:true};
  assert.deepEqual(calls, [
    {op:"infer",checks:[]}, {op:"inspect",element_id:"view"},
    {op:"infer",checks:[view]}, {op:"inspect",element_id:"details"},
    {op:"infer",checks:[view,{element_id:"details",on:false}]}, {op:"finish"},
  ]);
});

test("Pi ends a one-shot answer with no tools", async () => {
  const trace = [];
  await run(async call => { trace.push(call.op); return proposed; },false);
  assert.deepEqual(trace,["infer","finish"]);
});

test("Pi never retries a missing read or expands a read-only request", async () => {
  for (const [allowed, first, expected] of [
    [true, inspect("view"), ["infer","inspect"]],
    [false, inspect("view"), ["infer"]],
    [true, {kind:"execute",command:"anything"}, ["infer"]],
  ]) {
    const trace = [];
    await assert.rejects(run(async call => {
      trace.push(call.op);
      return trace.length === 1 ? first : {kind:"state",on:null};
    }, allowed));
    assert.deepEqual(trace,expected);
  }
});

test("Pi drops a delayed provider or observation after interruption", async () => {
  for (const phase of ["infer","inspect"]) {
    const abort = new AbortController(), calls = [];
    const gate = Promise.withResolvers(), reached = Promise.withResolvers();
    const running = run(async call => {
      calls.push(call.op);
      if (call.op === phase) { reached.resolve(); await gate.promise; }
      return call.op === "infer" ? inspect("view") : {kind:"state",on:true};
    },true,abort.signal);
    await reached.promise;
    abort.abort();
    gate.resolve();
    await assert.rejects(running);
    assert.equal(calls.at(-1),phase);
  }
});
