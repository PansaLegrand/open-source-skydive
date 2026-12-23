// Stdio transport for the production unified Pi desktop worker (loop.mjs + functions.mjs).
// Mirrors apps/desktop/pi/worker.mjs without browser, network, or credential access.
import { createInterface } from "node:readline";
import { runFunctions, runTools } from "../../apps/desktop/pi/functions.mjs";
import { runDesktopTurn } from "../../apps/desktop/pi/loop.mjs";

const controller = new AbortController();
let started = false;
let pending = null;

function writeLine(payload) {
  process.stdout.write(JSON.stringify(payload) + "\n");
}

function abortWorker() {
  controller.abort();
  if (pending) {
    const { reject } = pending;
    pending = null;
    reject(Error("Interrupted"));
  }
  process.stdin.destroy();
}

function exchange(call) {
  if (pending) throw Error("Concurrent call");
  return new Promise((resolve, reject) => {
    pending = { resolve, reject };
    writeLine({ call });
  });
}

const rl = createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", (raw) => {
  if (!raw.trim()) return;
  let data;
  try {
    data = JSON.parse(raw);
  } catch {
    abortWorker();
    rl.close();
    return;
  }
  if (!started && data?.start) {
    started = true;
    const running = ["tools", "browser"].includes(data.start.functions)
      ? runTools(data.start.task, exchange, controller.signal)
      : data.start.functions === "report"
        ? runFunctions(data.start.task, exchange, controller.signal)
        : runDesktopTurn(data.start, exchange, controller.signal);
    running
      .then(() => {
        rl.close();
        process.stdin.destroy();
      })
      .catch(() => {
        if (!controller.signal.aborted) {
          writeLine({ failed: true });
        }
        rl.close();
        process.stdin.destroy();
      });
  } else if (pending && data?.reply) {
    const { resolve } = pending;
    pending = null;
    resolve(data.reply);
  } else {
    abortWorker();
    rl.close();
  }
});
