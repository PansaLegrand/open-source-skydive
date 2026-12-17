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

export async function connectPi(listen, invoke, onBrowserProgress = () => {}) {
  let active,
    latest = 0;
  await listen("pi:retire", ({ payload: ticket }) => {
    if (active?.ticket === ticket) active.controller.abort();
  });
  await listen("pi:start", ({ payload }) => {
    const { ticket, task, canInspect, canStep, scope, functions } = payload;
    let turn = payload.turn;
    if (!Number.isSafeInteger(ticket) || ticket <= latest) return;
    latest = ticket;
    active?.controller.abort();
    const controller = new AbortController();
    active = { ticket, controller };
    let seq = 0;
    const exchange = async (call) => {
      if (functions === "browser" && call.op === "model" && !controller.signal.aborted)
        onBrowserProgress(turn, call.results.length);
      const reply = await invoke("pi_exchange", { turn, ticket, seq: seq++, call });
      if (call.op === "await_step" && reply.kind === "verified") turn = reply.turn;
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
