import { runFunctions } from "./functions.mjs";
import { runDesktopTurn } from "./loop.mjs";

// One worker per request across verified native steps. Only one outstanding request at a time.
const controller = new AbortController();
let started = false;
let pending;
function exchange(call) {
  if (pending) throw Error("Concurrent call");
  return new Promise((resolve, reject) => {
    pending = { resolve, reject };
    self.postMessage({ call });
  });
}
self.onmessage = ({ data }) => {
  if (!started && data?.start) {
    started = true;
    const running = data.start.functions
      ? runFunctions(data.start.task, exchange, controller.signal)
      : runDesktopTurn(data.start, exchange, controller.signal);
    running.catch(() => self.postMessage({ failed: true }));
  } else if (pending && data?.reply) {
    const { resolve } = pending;
    pending = null;
    resolve(data.reply);
  } else {
    controller.abort();
    pending?.reject(Error("Interrupted"));
    self.close();
  }
};
