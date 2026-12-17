// Compare the bundled WebView, native gate and real Responses transport.
// The default server is deterministic and bound exclusively to localhost.
import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { resolve, join } from "node:path";
import { parseArgs } from "node:util";
import { plannerProfile } from "../release/planner.mjs";

process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
const {
  values: { live = false, pair = false, pages = false, functions = false, chat = false, model, effort },
} = parseArgs({
  options: {
    live: { type: "boolean" },
    pair: { type: "boolean" },
    functions: { type: "boolean" },
    chat: { type: "boolean" },
    pages: { type: "boolean" },
    model: { type: "string" },
    effort: { type: "string" },
  },
});
if (live && (chat || functions)) throw Error("Live uses the configured Kie Responses profile.");
if (effort !== undefined && (!live || !["minimal", "low"].includes(effort)))
  throw Error("Use --effort low or minimal only with the live Kie trial.");
const toolMode = functions || chat || live;
if (pages && pair) throw Error("Choose just one test scope.");
if (model !== undefined && (!live || !/^[a-z0-9.-]{1,64}$/i.test(model)))
  throw Error("A model override requires --live and one valid model ID.");
const expectedCalls = pages ? 1 : pair ? 2 : 8;
const env = Object.fromEntries(Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)));
function run(cmd, args) {
  const r = spawnSync(cmd, args, { env, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
  if (r.status !== 0) throw Error("Build or metadata unavailable.");
  return r.stdout.trim();
}
run("cargo", ["build", "--locked", "--manifest-path", "apps/desktop/src-tauri/Cargo.toml"]);
const commit = run("git", ["rev-parse", "HEAD"]);
const modified = !!run("git", ["status", "--porcelain", "--untracked-files=no"]);
const bin = resolve(
  "apps/desktop/src-tauri/target/debug/open-source-skydive" +
    (process.platform === "win32" ? ".exe" : ""),
);
const image =
  "data:image/jpeg;base64," + readFileSync("benchmarks/fixtures/export.jpg").toString("base64");
const guide = (element_id, label) => ({
  kind: "guide_element",
  element_id,
  label,
  instruction: "Here.",
});
const replies = [
  { kind: "create_document", app: "Pages" },
  guide("row2", "Red Report"),
  guide("row4", "Blue Report"),
  { kind: "window_action", tool: { operation: "select_row", element_id: "row5" } },
  { kind: "inspect_control", element_id: "comfortable" },
  { kind: "inspect_control", element_id: "details" },
  { kind: "window_action", tool: { operation: "toggle", element_id: "details" } },
  { kind: "guide_region", label: "Export PDF", instruction: "Here.", rect: [790, 80, 970, 190] },
];

let count = 0,
  invalid = false;
const server = createServer(async (req, res) => {
  try {
    const i = count++ + (pair ? 2 : 0);
    if (
      req.url !== (chat ? "/chat/completions" : "/responses") ||
      req.method !== "POST" ||
      req.headers.authorization ||
      count > expectedCalls ||
      i >= replies.length
    )
      throw Error();
    let raw = "";
    req.setEncoding("utf8");
    for await (const chunk of req) {
      raw += chunk;
      if (raw.length > 100000) throw Error();
    }
    const body = JSON.parse(raw);
    if (toolMode) {
      const messages = chat ? body.messages : body.input;
      if (!pair && (i === 2 || i === 3)) {
        const prior = JSON.stringify(messages.at(-2));
        if (!prior.includes(i === 2 ? "row3" : "row5") || !prior.includes("Guided observed"))
          throw Error();
      }
      const tools = body.tools.map(t=>chat ? t.function : t);
      const {kind, ...args} = replies[i];
      const names = tools.map(t=>t.name);
      if (body.stream !== true || body.parallel_tool_calls !== false || body.tool_choice !== "required" ||
          body.model !== "loopback-functions" || !names.includes(kind) ||
          !tools.every(t=>t.strict && t.parameters.additionalProperties === false) ||
          messages.length !== [2,2,4,6,2,2,2,2][i] || messages.at(-1).role !== "user" ||
          (i >= 5 && names.includes("open_app")) || (i===7 && (names.includes("window_action") || !raw.includes(image))))
        throw Error();
      if (i === 3) {
        const options = tools.find(t => t.name === "window_action").parameters.properties.tool.anyOf;
        const rows = options.find(o => o.properties.operation.enum.includes("select_row"));
        if (rows?.properties.element_id.enum.join() !== "row5,row6") throw Error();
      }
      const id = "desktop-"+i;
      const tool = {name:kind,arguments:JSON.stringify(args)};
      const response = chat ? {choices:[{finish_reason:"tool_calls", message:{role:"assistant",content:null,
        tool_calls:[{type:"function",id,function:tool}]}}]} :
        {status:"completed",output:[{type:"function_call",call_id:id,status:"completed",...tool}]};
      res.writeHead(200,{"content-type":"text/event-stream"});
      const emit = event => res.write("data: "+JSON.stringify(event)+"\n\n");
      if(chat){
        emit({choices:[{index:0,delta:{role:"assistant",tool_calls:[{index:0,type:"function",id,function:{name:kind,arguments:tool.arguments.slice(0,4)}}]}}]});
        emit({choices:[{index:0,delta:{tool_calls:[{index:0,function:{arguments:tool.arguments.slice(4)}}]}}]});
        emit({choices:[{index:0,delta:{},finish_reason:"tool_calls"}]});
        res.write("data: [DONE]\n\n");
      }else{
        emit({type:"response.output_item.added",output_index:0,item:{type:"function_call",name:kind,call_id:id,arguments:""}});
        emit({type:"response.function_call_arguments.delta",output_index:0,delta:tool.arguments});
        emit({type:"response.completed",response});
      }
      res.end();
      return;
    }
    const { input, model, stream } = body;
    const system = input[0].content[0].text;
    const parts = input.at(-1).content;
    if (
      model !== "loopback" ||
      stream !== true ||
      input.length !== [2, 2, 4, 6, 2, 2, 2, 2][i] ||
      input[0].role !== "system" ||
      input.at(-1).role !== "user" ||
      !system.includes('"kind":"' + replies[i].kind + '"') ||
      parts.length !== (i === 7 ? 2 : 1)
    )
      throw Error();
    if (i === 7 && (parts[1].image_url !== image || system.includes('"kind":"window_action"')))
      throw Error();
    if (i === 3 && (!parts[0].text.includes("row5") || !input[3].content[0].text.includes("blue one")))
      throw Error();
    if (i === 5 || i === 6) {
      const facts = JSON.parse(parts[0].text.split("CONTROL_RESULTS ")[1].split("\n")[0]);
      if (
        facts.length !== i - 4 ||
        facts[0].element_id !== "comfortable" ||
        facts[0].on !== true ||
        (i === 6 && (facts[1].element_id !== "details" || facts[1].on !== false)) ||
        system.includes('"kind":"open_app"')
      )
        throw Error();
    }
    const text = JSON.stringify(replies[i]);
    const data = {
      status: "completed",
      output: [
        {
          type: "message",
          role: "assistant",
          status: "completed",
          content: [{ type: "output_text", text }],
        },
      ],
    };
    res.writeHead(200, { "content-type": "text/event-stream" });
    for (const event of [
      { type: "response.heartbeat" },
      { type: "response.output_text.delta", delta: text },
      { type: "response.completed", response: data },
    ])
      res.write("data: " + JSON.stringify(event) + "\n\n");
    res.end();
  } catch {
    invalid = true;
    res.writeHead(400);
    res.end();
  }
});
let profile;
if (live) {
  profile = plannerProfile();
  if (model) profile.SKY_LLM_MODEL = model;
  let u;
  try {
    u = new URL(profile.SKY_LLM_BASE);
  } catch {
    throw Error("Invalid planner profile.");
  }
  if (
    profile.SKY_LLM_PROTOCOL !== "responses" ||
    u.protocol !== "https:" ||
    (u.hostname !== "kie.ai" && !u.hostname.endsWith(".kie.ai"))
  )
    throw Error("The live trial requires a Kie Responses profile.");
} else {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  profile = {
    SKY_LLM_PROTOCOL: chat ? "chat" : "responses",
    SKY_LLM_MODEL: toolMode ? "loopback-functions" : "loopback",
    SKY_LLM_BASE: "http://127.0.0.1:" + server.address().port,
  };
}
const started = performance.now();
let output = "",
  status,
  stats = "";
const measure = process.platform === "darwin" && !live;
try {
  const mode = live ? "--pi-trial-live" : "--pi-trial-local";
  const child = spawn(measure ? "/usr/bin/time" : bin, measure ? ["-l", bin, mode] : [mode], {
    env: { ...env, ...profile, ...(effort ? { SKY_PI_EFFORT: effort } : {}), SKY_TEST_JPEG: image, SKY_PI_TRIAL_SCOPE: pages ? "pages" : pair ? "pair" : "full" },
    stdio: ["ignore", "pipe", measure ? "pipe" : "ignore"],
    timeout: live ? 500_000 : 90_000,
  });
  if (measure)
    child.stderr.setEncoding("utf8").on("data", (data) => {
      stats += data;
    });
  child.stdout.setEncoding("utf8").on("data", (data) => {
    output += data;
  });
  [status] = await once(child, "close");
} finally {
  if (!live) {
    server.close();
    server.closeAllConnections();
  }
}
const cases = [
  ...output.matchAll(
    /^pi_case=(\w+) ok=(true|false) calls=(\d+) ms=(\d+) decision=([a-z_]+) status=(\d+) reason=([a-z_]+)\r?$/gm,
  ),
].map(([, name, ok, calls, ms, decision, status, reason]) => ({
  name,
  ok: ok === "true",
  calls: Number(calls),
  ms: Number(ms),
  decision,
  status: Number(status),
  reason,
}));
const heartbeats = Number(output.match(/^pi_heartbeats=(\d+)\r?$/m)?.[1]);
const totals = output.match(/^pi_trial=(\d+)\/[126] calls=(\d+) metered=(\d+) tokens=(\d+)\r?$/m);
const comparison = output.match(/^pi_comparison=7\/7 rust_us=(\d+) worker_us=(\d+)\r?$/m);
const times = output.match(/^pi_first_us=(\d+) repeat_us=(\d+)\r?$/m);
const peak = stats.match(/(\d+)\s+maximum resident set size/);
const ok =
  status === 0 &&
  !!times &&
  !!comparison &&
  output.includes("pi_resume=verified") &&
  output.includes("practice smoke passed=true") &&
  totals?.[1] === (pages ? "1" : pair ? "2" : "6") &&
  totals[2] === String(expectedCalls) &&
  cases.every((c) => c.ok) &&
  cases.map((c) => c.name).join() ===
    (pages ? "pages" : pair ? "correct,select" : "pages,find,correct,select,controls,vision") &&
  cases.map((c) => c.calls).join() === (pages ? "1" : pair ? "1,1" : "1,1,1,1,3,1") &&
  (live || (count === expectedCalls && heartbeats === (toolMode ? 0 : expectedCalls) && !invalid));
const report = {
  commit,
  modified,
  protocol: profile.SKY_LLM_PROTOCOL,
  toolMode,
  live,
  pair,
  pages,
  heartbeats,
  platform: process.platform,
  arch: process.arch,
  model: profile.SKY_LLM_MODEL,
  effort: effort ?? (profile.SKY_LLM_MODEL.startsWith("gpt-6") ? "low" : "default"),
  ok,
  elapsedMs: Math.round(performance.now() - started),
  hostPeakBytes: peak ? Number(peak[1]) : null,
  firstUs: times ? Number(times[1]) : null,
  repeatUs: times ? Number(times[2]) : null,
  binaryBytes: statSync(bin).size,
  workerBytes: statSync("apps/desktop/ui/pi-worker.js").size,
  attempts: totals ? Number(totals[2]) : null,
  meteredCalls: totals ? Number(totals[3]) : null,
  reportedTokens: Number(totals?.[3]) > 0 ? Number(totals[4]) : null,
  comparison: comparison
    ? { referenceUs: Number(comparison[1]), workerUs: Number(comparison[2]) }
    : null,
  cases,
};
mkdirSync("local-results/pi", { recursive: true });
const path = join(
  mkdtempSync("local-results/pi/" + commit.slice(0, 9) + (live ? "-live-" : "-local-")),
  "report.json",
);
writeFileSync(path, JSON.stringify(report, null, 2) + "\n");
console.log("Pi trial · " + path);
console.log(JSON.stringify(report));
if (!ok) process.exitCode = 1;
else if (!live && !pair && !pages) console.log("pi_transport=6/6 requests=8");
