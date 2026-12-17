// Test transport for the production, scoped Pi loop. No page or model access.
import { createInterface } from "node:readline";
import { runBrowser } from "../../apps/desktop/pi/functions.mjs";
const lines = createInterface({input:process.stdin})[Symbol.asyncIterator]();
try {
  await runBrowser("Operate the reviewed browser scope", async request => {
    process.stdout.write(JSON.stringify(request) + "\n");
    const reply = await lines.next();
    if (reply.done) throw Error("Missing host reply");
    return JSON.parse(reply.value);
  }, new AbortController().signal);
} finally {
  process.stdin.destroy();
}
