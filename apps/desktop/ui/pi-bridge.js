// A disposable worker per request. The launcher relays a fixed protocol,
// never an IPC command name supplied by the worker.
export function runPi(start, exchange, signal) {
  return new Promise((resolve, reject) => {
    signal.throwIfAborted();
    const worker = new Worker(new URL("./pi-worker.js", import.meta.url));
    let waiting = false, closed = false;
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
