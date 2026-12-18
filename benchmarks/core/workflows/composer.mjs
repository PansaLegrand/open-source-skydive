// Exercise the real launcher. Only the caller owns provider access, the
// synthetic source, the simulated folder picker and the DOCX readback.
import { readFileSync } from "node:fs";
import { chromium } from "playwright-core";

const origin = "https://composer.invalid/";
const assets = new Map(
  [
    "launcher.html",
    "launcher.css",
    "launcher.js",
    "align.js",
    "speech-output.js",
    "pi-bridge.js",
    "pi-worker.js",
    "assist-panel.js",
    "live-panel.js",
    "voice-ui.js",
    "voice-continuous.js",
    "sources-panel.js",
    "settings-panel.js",
    "consent-cards.js",
    "answer-review.js", "editor-recovery.js",
    "search-review.js", "access-checks.js",
  ].map((name) => [origin + name, new URL("../../../apps/desktop/ui/" + name, import.meta.url)]),
);

function check(ok, reason) {
  if (!ok) throw Error("Composer: " + reason);
}

function only(args, fields) {
  return Object.keys(args).length === fields.length && fields.every((k) => Object.hasOwn(args, k));
}

// Arm only the IPC call corresponding to the user gesture under test.
// An unsolicited or duplicated request cannot advance the script.
function host(task, exchange, failure) {
  const session = {
    turn_id: 1,
    planner_connected: true,
    model: "Workflow planner",
    protocol: "responses",
    selected_window: { id: 99, pid: 88, app_name: "Chrome", title: "Workspace" },
    capabilities: { platform: "macos", accessibility: true, global_stop: true, window_listing: true },
    listening: false,
    assisting: false,
    controller_state: "idle",
    active_mark_count: 0,
  };
  const phases = [];
  let pending;
  async function invoke(command, args = {}) {
    switch (command) {
      case "expand_launcher":
        return;
      case "shell_ready":
        return { symbol: true, open: true };
      case "is_smoke":
        return false;
      case "session_status":
        return { ...session };
      case "live_status":
        return { active: false, configured: false, supported: false };
    }
    const ticket = pending;
    pending = null;
    try {
      check(ticket, "unexpected IPC");
      const { phase } = ticket;
      const id = session.turn_id;
      let payload;
      if (phase === "route" || phase === "read") {
        const keys = ["task", "image", "continueTurn", "taskTurn", "expectedTurn", "previewId"];
        if (phase === "read") keys.push("reviewTurn");
        check(
          command === "propose" &&
            only(args, keys) &&
            args.task === task &&
            args.expectedTurn === id &&
            args.image === null &&
            args.taskTurn === null &&
            args.continueTurn === null &&
            Number.isSafeInteger(args.previewId),
          "unexpected proposal scope",
        );
        if (phase === "read") check(args.reviewTurn === id, "stale excerpt review");
        payload = phase === "route" ? args.task : { task: args.task, reviewTurn: args.reviewTurn };
      } else if (phase === "draft") {
        check(
          command === "review_answer_draft" &&
            only(args, ["id", "title"]) &&
            args.id === id &&
            typeof args.title === "string" &&
            args.title.trim(),
          "unbound draft",
        );
        payload = args;
      } else {
        check(
          phase === "save" && command === "save_document_copy" && only(args, ["id"]) && args.id === id,
          "unbound save",
        );
        payload = args;
      }
      phases.push(phase);
      const result = await exchange(phase, payload);
      if (phase === "save") check(result === "Verified document saved.", "no save receipt");
      else {
        check(
          Number.isSafeInteger(result?.id) && result.id > 0 && (phase === "route" || result.id > id),
          "stale result",
        );
        session.turn_id = result.id;
      }
      ticket.resolve(result);
      return result;
    } catch {
      // Keep provider errors, document text and local paths out of browser diagnostics.
      failure.reject(Error("Composer: " + (ticket?.phase ?? "unexpected") + " IPC failed"));
      throw Error("Workflow IPC unavailable");
    }
  }

  async function step(phase, gesture) {
    const receipt = Promise.withResolvers();
    pending = { phase, resolve: receipt.resolve };
    await gesture();
    // A provider call can outlive the short DOM timeouts. Never repeat
    // the gesture on a missing receipt or a failed native exchange.
    let timer;
    const deadline = new Promise((_, reject) => {
      timer = setTimeout(() => reject(Error("Composer: " + phase + " timeout")), 60000);
    });
    try {
      return await Promise.race([receipt.promise, failure.promise, deadline]);
    } finally {
      clearTimeout(timer);
    }
  }
  return { invoke, step, phases };
}

async function drive(page, { task, source, missing = false, title: requestedTitle }, { step, phases }) {
  const button = (name) => page.getByRole("button", { name, exact: true });
  const input = page.getByRole("textbox", { name: "Ask Skydive" });
  await page.goto(origin + "launcher.html");
  await page.waitForFunction(() => document.activeElement?.id === "request");
  await page.keyboard.type(task);
  check((await input.inputValue()) === task, "typing changed the request");
  const route = await step("route", () => page.keyboard.press("Enter"));
  check(
    route.plan?.kind === "read_window" &&
      route.plan.source === "excerpt" &&
      route.review?.kind === "excerpt" &&
      !route.automatic,
    "missing read-only proposal",
  );
  const share = button("Share page text once");
  await share.waitFor();
  check(
    (await page.locator("#body").textContent()) === route.review.detail &&
      (await page.locator("#details").textContent()).includes("local task date"),
    "incomplete disclosure",
  );

  const read = await step("read", () => share.click());
  const { quotes, partial, calculated = 0, workings } = read.source_evidence ?? {};
  check(
    read.plan?.kind === "answer" &&
      read.excerpt_answer === true &&
      !read.automatic &&
      Array.isArray(quotes) &&
      typeof partial === "boolean" &&
      (quotes.length === 0) === missing &&
      Number.isSafeInteger(calculated) &&
      calculated >= 0 &&
      (workings === undefined ||
        (Array.isArray(workings) &&
          workings.length === calculated &&
          workings.every((line) => typeof line === "string" && line.trim()))),
    "incorrect evidence state",
  );
  await button("Clear").waitFor();
  const body = page.locator("#body");
  check(
    (await body.textContent()) === read.plan.text && (await body.locator("*").count()) === 0,
    "answer changed in review",
  );
  const evidence = page.locator("#source-evidence");
  if (missing) {
    const actions = await page.locator("#actions button").allTextContents();
    check(
      actions.length === 1 &&
        actions[0] === "Clear" &&
        !(await evidence.isVisible()) &&
        !(await page.locator("#draft-title").isVisible()) &&
        (await input.isEditable()) &&
        (await input.inputValue()) === task &&
        calculated === 0,
      "unsupported answer offered a draft",
    );
  } else {
    check(
      quotes.every((q) => typeof q === "string" && q.trim() && source.includes(q)),
      "unmatched quote",
    );
    const summary = evidence.locator("summary");
    check((await summary.innerText()).includes("partial excerpt") === partial, "wrong excerpt scope");
    await summary.click();
    const list = evidence.getByRole("list", { name: "Quoted source text" });
    await list.waitFor();
    const displayed = await list.getByRole("listitem").allTextContents();
    check(
      displayed.length === quotes.length &&
        displayed.every((q, i) => q === quotes[i]) &&
        (await list.locator("li *").count()) === 0,
      "quoted text changed in review",
    );
    const calculations = evidence.getByRole("list", { name: "Local calculations" });
    if (workings?.length) {
      const lines = await calculations.getByRole("listitem").allTextContents();
      check(
        lines.length === workings.length &&
          lines.every((line, i) => line === workings[i]) &&
          (await calculations.locator("li *").count()) === 0,
        "calculation changed in review",
      );
    } else check(!(await calculations.isVisible()), "unexpected calculation list");

    const titleField = page.getByRole("textbox", { name: "Document title" });
    if (requestedTitle !== undefined) {
      await titleField.selectText();
      await page.keyboard.type(requestedTitle);
      check((await titleField.inputValue()) === requestedTitle, "typing changed the title");
    }
    const title = await titleField.inputValue();
    const draft = await step("draft", () => button("Review as Word draft").click());
    const save = button("Save document…");
    await save.waitFor();
    check(
      draft.title === title &&
        draft.body === read.plan.text &&
        !(await evidence.isVisible()) &&
        (await body.textContent()) === draft.title + "\n" + draft.body &&
        (await page.locator("#heading").textContent()).includes("Choose a folder"),
      "draft changed before save",
    );
    const receipt = await step("save", () => save.click());
    await page.waitForFunction(
      (value) => document.getElementById("result").textContent === "Saved “" + value + "”.",
      receipt,
    );
    check(!(await page.locator("#review").isVisible()), "save choice remained active");
  }
  check(phases.join(",") === (missing ? "route,read" : "route,read,draft,save"), "out-of-order workflow");
  return { ok: true, phases, saved: !missing, quoteCount: quotes.length, calculated };
}

export async function openComposer() {
  const allowed = [
    "PATH",
    "HOME",
    "LANG",
    "TMPDIR",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "LOCALAPPDATA",
    "SystemRoot",
    "WINDIR",
  ];
  const env = Object.fromEntries(allowed.filter((k) => process.env[k]).map((k) => [k, process.env[k]]));
  const browser = await chromium.launch({ channel: "chrome", headless: true, env });
  async function run(options) {
    const { task, source, exchange, title } = options;
    check(
      typeof task === "string" &&
        task.trim() &&
        !/[\r\n]/.test(task) &&
        (title === undefined || (typeof title === "string" && title.trim() && !/[\r\n]/.test(title))) &&
        typeof source === "string" &&
        typeof exchange === "function",
      "invalid workflow",
    );
    const context = await browser.newContext({
      offline: true,
      serviceWorkers: "block",
      acceptDownloads: false,
      viewport: { width: 514, height: 680 },
    });
    const failure = Promise.withResolvers();
    const fail = failure.reject;
    const bridge = host(task.trim(), exchange, failure);
    try {
      await context.route("**/*", (route) => {
        const req = route.request();
        const asset = assets.get(req.url());
        if (!asset || req.method() !== "GET") {
          fail(Error("Composer: blocked network request"));
          return route.abort();
        }
        const contentType = asset.pathname.endsWith(".js")
          ? "text/javascript"
          : asset.pathname.endsWith(".css")
            ? "text/css"
            : "text/html";
        return route.fulfill({ contentType: contentType + "; charset=utf-8", body: readFileSync(asset) });
      });
      await context.routeWebSocket("**/*", (socket) => {
        fail(Error("Composer: blocked socket"));
        return socket.close();
      });
      const page = await context.newPage();
      page.setDefaultTimeout(8000);
      page.on("pageerror", () => fail(Error("Composer: launcher error")));
      await page.exposeFunction("workflowIPC", bridge.invoke);
      await page.addInitScript(() => {
        window.__TAURI__ = { core: { invoke: window.workflowIPC }, event: { listen: async () => {} } };
      });
      return await Promise.race([drive(page, options, bridge), failure.promise]);
    } finally {
      await context.close();
    }
  }
  return { run, close: () => browser.close() };
}
