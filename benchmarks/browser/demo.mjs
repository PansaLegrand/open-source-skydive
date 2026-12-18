// Runs the actual bundled Pi worker, isolated Chrome and Word writer.
// Default provider is loopback. Only fixed native fixture observations are allowed.
import { spawn, spawnSync } from "node:child_process";
import { once } from "node:events";
import {
  lstatSync,
  readFileSync,
  rmdirSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { plannerProfile } from "../release/planner.mjs";
import { pythonCommand } from "../python.mjs";
process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
const {
  values: { live = false, show = false, model, temporary = false },
} = parseArgs({
  options: {
    temporary: { type: "boolean" },
    live: { type: "boolean" },
    show: { type: "boolean" },
    model: { type: "string" },
  },
});
if (show && live) throw Error("Use --show only with the local replay.");
if (model !== undefined && (!live || !/^[a-z0-9.-]{1,64}$/i.test(model)))
  throw Error("Use a model ID only for the approved live run.");
const env = Object.fromEntries(
  Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)),
);
function local(cmd, args) {
  const p = spawnSync(cmd, args, {
    env,
    encoding: "utf8",
    stdio: ["ignore", "pipe", "inherit"],
  });
  if (p.status !== 0) throw Error("Build or independent check failed.");
  return p.stdout.trim();
}
local("cargo", [
  "build",
  "--locked",
  "--manifest-path",
  "apps/desktop/src-tauri/Cargo.toml",
]);
const binary = resolve(
  "apps/desktop/src-tauri/target/debug/open-source-skydive" +
    (process.platform === "win32" ? ".exe" : ""),
);
const expected = ["type_text", "scroll", "click_element", "read_page"];
const summary =
  "December 15, 2026\nNet sales rose 20% to $30,000 from $25,000 on the previous day.\n300 orders generated $31,500 in gross sales. Refunds totaled $1,500.\nOnline led with $18,000 in net sales.";
let requests = 0,
  invalid = false;
const server = createServer(async (req, res) => {
  try {
    if (
      req.url !== "/responses" ||
      req.method !== "POST" ||
      req.headers.authorization
    )
      throw Error();
    const i = requests++;
    let raw = "";
    req.setEncoding("utf8");
    for await (const chunk of req) {
      raw += chunk;
      if (raw.length > 4000000) throw Error();
    }
    const { input, stream, tools, text, parallel_tool_calls } = JSON.parse(raw);
    if (stream !== false || i > 3) throw Error();
    const receipts = input.filter((e) => e.type === "function_call_output");
    const calls = input.filter((e) => e.type === "function_call");
    if (
      calls.length !== i ||
      receipts.length !== i ||
      receipts.some(
        (e, n) =>
          e.call_id !== "call_" + n ||
          calls[n].call_id !== e.call_id ||
          calls[n].name !== expected[n],
      )
    )
      throw Error();
    let output;
    if (i === 3) {
      if (
        tools ||
        text.format.type !== "json_schema" ||
        !input
          .at(-1)
          .content[1].image_url.startsWith("data:image/jpeg;base64,/9j/") ||
        !JSON.parse(receipts[2].output).text.includes("December 15, 2026")
      )
        throw Error();
      output = {
        type: "message",
        role: "assistant",
        status: "completed",
        content: [{ type: "output_text", text: JSON.stringify({ summary }) }],
      };
    } else {
      if (
        tools.length !== 1 ||
        tools[0].name !== expected[i] ||
        "tier" in tools[0] ||
        "executor" in tools[0] ||
        parallel_tool_calls !== false
      )
        throw Error();
      const view = i ? JSON.parse(receipts[i - 1].output) : null;
      if (
        i === 1 &&
        (view.local_search.value !== "Sales" ||
          !view.local_search.more_results_below ||
          view.visible_links.length)
      )
        throw Error();
      if (
        i === 2 &&
        (view.visible_links.length !== 3 ||
          !view.visible_links[1].label.includes("December 15"))
      )
        throw Error();
      const args =
        i === 0
          ? { element_id: "category", text: "Sales" }
          : i === 1
            ? {}
            : { element_id: view.visible_links[1].id };
      output = {
        type: "function_call",
        status: "completed",
        call_id: "call_" + i,
        name: expected[i],
        arguments: JSON.stringify(args),
      };
    }
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ status: "completed", output: [output] }));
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
} else {
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  profile = {
    SKY_LLM_PROTOCOL: "responses",
    SKY_LLM_MODEL: "loopback",
    SKY_LLM_BASE: "http://127.0.0.1:" + server.address().port,
  };
}
const started = performance.now();
let trace = "",
  status;
try {
  const child = spawn(
    binary,
    [live ? "--pi-report-live" : "--pi-report-local"],
    {
      env: { ...env, ...profile, SKY_SHOW_REPORT: show ? "1" : "0" },
      timeout: 330000,
      stdio: ["ignore", "pipe", "pipe"],
    },
  );
  child.stdout.setEncoding("utf8").on("data", (chunk) => {
    trace += chunk;
    for (const line of chunk.split(/\r?\n/))
      if (
        /^report_(inference=\d+|verified=[a-z_]+ revision=\d+|status=\d+|failure=[a-z_]+)$/.test(
          line,
        )
      )
        console.log(line);
  });
  child.stderr.resume();
  [status] = await once(child, "close");
} finally {
  if (!live) {
    server.close();
    server.closeAllConnections();
  }
}
const calls = trace.match(/^report_inference=/gm)?.length ?? 0;
const actions = [
  ...trace.matchAll(/^report_verified=([a-z_]+) revision=(\d+)\r?$/gm),
].map((m) => m[1] + "@" + m[2]);
const folder = trace.match(/^report_output=(run-[A-Za-z0-9_-]+)\r?$/m)?.[1];
// The debug host creates this unique directory with tempfile::tempdir_in.
// Only the two named artifacts of this invocation may be removed.
const dir = folder && resolve("local-results/report-demo", folder);
try {
  if (
    status !== 0 ||
    invalid ||
    (!live && requests !== 4) ||
    !folder ||
    calls !== 4 ||
    actions.join() !== "type_text@2,scroll@3,click_element@4,read_page@4" ||
    !trace.includes("practice smoke passed=true")
  )
    throw Error(
      "Report demo stopped without verified completion. Model attempts " +
        calls +
        ".",
    );
  const doc = join(dir, "North Pier daily sales.docx");
  const reviewed = readFileSync(join(dir, "reviewed.txt"), "utf8");
  const py = pythonCommand(env);
  console.log(
    local(py.bin, [
      ...py.prefix,
      "-I",
      "benchmarks/sales-report/check.py",
      doc,
      reviewed,
    ]),
  );
  const record = {
    commit: local("git", ["rev-parse", "HEAD"]),
    modified: !!local("git", ["status", "--porcelain", "--untracked-files=no"]),
    model: profile.SKY_LLM_MODEL,
    live,
    calls,
    actions,
    elapsedMs: Math.round(performance.now() - started),
  };
  if (!temporary)
    writeFileSync(
      join(dir, "verification.json"),
      JSON.stringify(record, null, 2) + "\n",
    );
  if (!temporary) console.log("Verified Word file · " + doc);
  console.log("pi_report=verified requests=4 actions=3 readback=1");
  if (temporary) console.log("Report timing · " + record.elapsedMs + " ms");
} finally {
  if (temporary && dir) {
    if (!lstatSync(dir).isDirectory()) throw Error("Report directory changed.");
    for (const name of ["North Pier daily sales.docx", "reviewed.txt"]) {
      const path = join(dir, name);
      const stat = lstatSync(path, { throwIfNoEntry: false });
      if (stat?.isFile() && stat.nlink === 1) unlinkSync(path);
    }
    rmdirSync(dir);
  }
}
