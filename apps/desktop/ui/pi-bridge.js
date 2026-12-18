// A disposable worker per request. The launcher relays a fixed protocol,
// never an IPC command name supplied by the worker.
export function runPi(start, exchange, signal) {
  return new Promise((resolve, reject) => {
    signal.throwIfAborted();
    const worker = new Worker(new URL("./pi-worker.js", import.meta.url));
    let waiting = false,
      closed = false;
    function close(success) {
      if (closed) return;
      closed = true;
      signal.removeEventListener("abort", cancel);
      worker.terminate();
      if (success) resolve();
      else reject(Error("Pi worker stopped."));
    }
    const cancel = () => close(false);
    signal.addEventListener("abort", cancel, { once: true });
    worker.onerror = worker.onmessageerror = cancel;
    worker.onmessage = async ({ data }) => {
      if (closed) return;
      if (waiting || !data?.call) return cancel();
      waiting = true;
      try {
        const reply = await exchange(data.call);
        if (closed) return;
        if (data.call.op === "finish") return close(true);
        waiting = false;
        worker.postMessage({ reply });
      } catch {
        cancel();
      }
    };
    worker.postMessage({ start });
  });
}

export async function connectPi(listen, invoke, onProgress = () => {}) {
  let active,
    latest = 0;
  await listen("pi:retire", ({ payload: ticket }) => {
    if (active?.ticket === ticket) active.controller.abort();
  });
  await listen("pi:start", ({ payload }) => {
    const { ticket, task, canInspect, canStep, scope, functions } = payload;
    let turn = payload.turn;
    let usingTools = functions === "tools" || functions === "browser";
    if (!Number.isSafeInteger(ticket) || ticket <= latest) return;
    latest = ticket;
    active?.controller.abort();
    const controller = new AbortController();
    active = { ticket, controller };
    let seq = 0;
    const exchange = async (call) => {
      if (usingTools && call.op === "model" && !controller.signal.aborted)
        onProgress(turn, call.results.length, null, ticket);
      const reply = await invoke("pi_exchange", { turn, ticket, seq: seq++, call });
      if (usingTools && call.op === "model" && reply.kind === "function" && typeof reply.args?.activity === "string" && !controller.signal.aborted)
        onProgress(turn, call.results.length, reply.args.activity, ticket);
      if (call.op === "await_step" && reply.kind === "verified") turn = reply.turn;
      if (call.op === "await_goal" && reply.kind === "granted") {
        turn = reply.turn;
        usingTools = false;
      }
      if (call.op === "await_tools" && reply.kind === "granted") {
        turn = reply.turn;
        usingTools = true;
      }
      return reply;
    };
    runPi({ task, canInspect, canStep, scope, functions }, exchange, controller.signal)
      .catch(async () => {
        if (!controller.signal.aborted) await exchange({ op: "abort" }).catch(() => {});
      })
      .finally(() => {
        if (active?.ticket === ticket) active = null;
      });
  });
}

// A local log of public progress labels. Neither the label nor the number
// of completed calls is evidence of success. Only the native receipt is.
export function taskActivity({ $, state, resize, status }) {
  const panel = $("activity");
  const log = $("activity-steps");
  let ticket = null;
  function clear() {
    ticket = null;
    panel.hidden = true;
    panel.open = false;
    log.replaceChildren();
  }
  panel.ontoggle = () => resize();
  function update(turn, count, label, worker) {
    if (!state.issuing || state.session.turn_id !== turn || state.session.private) return;
    if (ticket !== worker) {
      clear();
      ticket = worker;
    }
    if (label) {
      const item = document.createElement("li");
      item.dir = "auto";
      item.textContent = label;
      log.append(item);
      $("activity-heading").textContent = "Activity · " + log.childElementCount;
      panel.hidden = false;
      panel.open = true;
      log.scrollTop = log.scrollHeight;
    }
    status(label || (count ? "Checking the result…" : "Planning the next step…"));
    resize();
  }
  return { clear, update };
}
