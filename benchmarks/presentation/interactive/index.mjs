// A disposable, serverless test window. Chrome has no account, provider
// settings or network. Only the supplied native host can interpret tasks.
import { readFileSync } from "node:fs";
import { chromium } from "playwright-core";
import { brief } from "../scenario.mjs";
import { createSession } from "./session.mjs";

const origin = "https://presentation.invalid/";
const entry = origin + "index.html";
const palettes = JSON.parse(readFileSync(new URL("../palettes.json", import.meta.url), "utf8"));
const assets = new Map(
  ["index.html", "style.css", "panel.js", "preview.js"].map((name) => [
    origin + name,
    {
      body: readFileSync(new URL(name, import.meta.url)),
      contentType:
        (name.endsWith(".js") ? "text/javascript" : name.endsWith(".css") ? "text/css" : "text/html") +
        "; charset=utf-8",
    },
  ]),
);
const policy =
  "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'none'; " +
  "img-src data:; object-src 'none'; form-action 'none'; frame-ancestors 'none'; base-uri 'none'";

export async function openPanel(host, save, { model }, { headless = false } = {}) {
  const initial = await host.snapshot();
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
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
  ];
  const env = Object.fromEntries(
    allowed.filter((name) => process.env[name]).map((name) => [name, process.env[name]]),
  );
  const browser = await chromium.launch({
    channel: "chrome",
    headless,
    env,
    handleSIGINT: false,
    handleSIGTERM: false,
    args: ["--window-size=1320,910", "--disable-background-networking", "--disable-sync"],
  });
  let session;
  try {
    const context = await browser.newContext({
      viewport: headless ? { width: 1280, height: 840 } : null,
      offline: true,
      serviceWorkers: "block",
      acceptDownloads: false,
    });
    await context.clearPermissions();
    await context.route("**/*", (route) => {
      const req = route.request(),
        file = assets.get(req.url());
      if (!file || req.method() !== "GET") return route.abort();
      return route.fulfill({
        ...file,
        headers: {
          "Content-Security-Policy": policy,
          "Permissions-Policy":
            "camera=(), microphone=(), geolocation=(), display-capture=(), clipboard-read=(), clipboard-write=()",
          "Referrer-Policy": "no-referrer",
        },
      });
    });
    await context.routeWebSocket("**/*", (socket) => socket.close());
    const page = await context.newPage();
    const ended = Promise.withResolvers();
    let closing;
    function close() {
      if (!closing) {
        closing = (async () => {
          await session?.close();
          await browser.close().catch(() => {});
        })();
        closing.then(ended.resolve, ended.reject);
      }
      return closing;
    }
    page.once("close", close);
    page.once("crash", close);
    browser.once("disconnected", close);
    page.on("popup", (popup) => void popup.close().catch(() => {}));
    page.on("framenavigated", (frame) => {
      if (frame === page.mainFrame() && (initialized || frame.url() !== entry)) void close();
    });
    let initialized = false;
    await page.exposeBinding("presentation", ({ frame, page: source }, payload) => {
      if (!initialized || closing || source !== page || frame !== page.mainFrame() || frame.url() !== entry)
        return false;
      if (payload?.type === "quit" && Object.keys(payload).length === 1) {
        void close();
        return true;
      }
      return session.dispatch(payload);
    });
    await page.goto(entry);
    session = createSession(host, save, initial, palettes, async (view) => {
      if (closing || page.isClosed() || page.url() !== entry) return;
      try {
        await page.evaluate((message) => window.renderDraft(message), view);
      } catch {
        void close();
      }
    });
    const label = typeof model === "string" && /^[\w./-]{1,96}$/.test(model) ? model : "configured model";
    await page.evaluate((data) => window.initializeDraft(data), { model: label, brief, palettes });
    initialized = true;
    await session.publish();
    return { page, close, closed: ended.promise };
  } catch {
    await session?.close();
    await browser.close().catch(() => {});
    throw Error("Could not open the isolated presentation preview.");
  }
}

export async function runInteractive(host, save, options) {
  const panel = await openPanel(host, save, options);
  const stop = () => {
    void panel.close();
  };
  process.once("SIGINT", stop);
  process.once("SIGTERM", stop);
  try {
    await panel.closed;
  } finally {
    process.off("SIGINT", stop);
    process.off("SIGTERM", stop);
    await panel.close();
  }
}
