// Real signed-app macOS Accessibility + Chrome search verification.
// Spawns an isolated, disposable Google Chrome instance (--user-data-dir in tmp,
// NEVER touching the user's personal Chrome profile) on a local 250-video-link
// SPA page modeled after YouTube's DOM (<header role="banner"> with French
// placeholder="Rechercher" + <main role="main"> with 250 video links & headings),
// and runs the signed Skydive Preview app's exact macOS AX search driver on it.
import { execFileSync, spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as delay } from "node:timers/promises";

const CHROME_BIN = "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const PREVIEW_APP = join(
  homedir(),
  "Applications",
  "Skydive Preview",
  "Open Source Skydive.app",
);

function buildYoutubeScaleSpaHtml() {
  const cards = Array.from({ length: 220 }, (_, i) => {
    const n = i + 1;
    return `<article class="card">
      <h3><a href="#watch-${n}">Trending Clip #${n} · Highlights</a></h3>
      <ul><li><a href="#chan-${n}">Channel ${n}</a></li></ul>
      <button type="button" aria-label="Action menu ${n}">⋮</button>
    </article>`;
  }).join("\n");

  return `<!doctype html>
<html lang="fr">
<head>
  <meta charset="utf-8" />
  <title>(5) YouTube</title>
  <style>
    body { margin: 0; font-family: system-ui, sans-serif; }
    header { display: flex; align-items: center; padding: 14px 24px; background: #fff; border-bottom: 1px solid #ddd; }
    #search-box { width: 420px; height: 36px; font-size: 16px; padding: 4px 12px; border-radius: 18px; border: 1px solid #aaa; }
    main { display: grid; grid-template-columns: repeat(3, 1fr); gap: 12px; padding: 16px; }
  </style>
</head>
<body>
  <header role="banner" id="masthead">
    <strong style="margin-right:24px">VideoHub</strong>
    <form id="search-form">
      <input id="search-box" type="text" role="combobox" placeholder="Rechercher" autocomplete="off" />
    </form>
  </header>
  <main role="main" id="feed">
    ${cards}
  </main>
  <script>
    // Simulate SPA masthead hydration replacing the input node after initial paint.
    setTimeout(() => {
      const form = document.getElementById("search-form");
      const old = document.getElementById("search-box");
      const fresh = old.cloneNode(true);
      fresh.value = old.value;
      old.replaceWith(fresh);
      form.addEventListener("submit", (e) => {
        e.preventDefault();
        const q = fresh.value.trim();
        if (!q) return;
        fresh.blur();
        history.pushState({}, "", "/results?search_query=" + encodeURIComponent(q));
        document.title = "(5) " + q + " - YouTube";
        document.getElementById("feed").style.display = "block";
        document.getElementById("feed").innerHTML = [
          '<h2 style="margin:24px 0"><a href="#res-1">' + q + ' Boxing Championship Highlights</a></h2>',
          '<h2 style="margin:24px 0"><a href="#res-2">Live ' + q + ' Daily Recap</a></h2>',
          '<div style="height:820px;background:#fafafa;padding:16px">Featured shelf (scroll down for more results)</div>',
          '<h2 style="margin:24px 0"><a id="redbull-link" href="/watch?v=redbull123">Red Bull Extreme ' + q + ' Compilation</a></h2>'
        ].join("");
        document.getElementById("redbull-link").addEventListener("click", (ce) => {
          ce.preventDefault();
          history.pushState({}, "", "/watch?v=redbull123");
          setTimeout(() => {
            document.title = "Red Bull Extreme " + q + " Compilation - YouTube";
          }, 1100);
        });
      });
    }, 120);
  </script>
</body>
</html>`;
}

const scratch = mkdtempSync(join(tmpdir(), "skydive-chrome-ax-"));
const profileDir = join(scratch, "profile");
const outPath = join(scratch, "result.json");
writeFileSync(outPath, "", { flag: "wx", mode: 0o600 });

const html = buildYoutubeScaleSpaHtml();
const server = createServer((req, res) => {
  res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
  res.end(html);
});

let chrome = null;
try {
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  const { port } = server.address();
  const url = `http://127.0.0.1:${port}/`;

  // Launch real Cocoa Google Chrome WITHOUT --headless and WITHOUT --force-renderer-accessibility
  // so Skydive must activate Chromium accessibility via AXManualAccessibility / AXEnhancedUserInterface
  // just like on the user's real Chrome window.
  chrome = spawn(
    CHROME_BIN,
    [
      `--user-data-dir=${profileDir}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--window-size=1280,860",
      url,
    ],
    { stdio: "ignore" },
  );

  if (!chrome.pid) throw new Error("Could not spawn disposable Google Chrome.");
  await delay(800);

  execFileSync(
    "/usr/bin/open",
    [
      "-n",
      "-g",
      "--stdout",
      outPath,
      PREVIEW_APP,
      "--args",
      "--verify-chrome-ax",
      String(chrome.pid),
      "sports",
    ],
    { timeout: 25000 },
  );

  let line = "";
  for (let i = 0; i < 300; i++) {
    line = readFileSync(outPath, "utf8");
    if (line.endsWith("\n")) break;
    await delay(50);
  }
  if (!line.endsWith("\n")) {
    throw new Error("Signed Skydive Preview did not return a Chrome AX verification result.");
  }
  const report = JSON.parse(line.trim());
  console.log("chrome_ax_verify=" + JSON.stringify(report));
  if (!report.ok) {
    process.exitCode = 1;
  }
} finally {
  if (chrome?.pid) {
    try {
      process.kill(chrome.pid, "SIGTERM");
    } catch {}
    await delay(250);
    try {
      process.kill(chrome.pid, "SIGKILL");
    } catch {}
  }
  server.close();
  rmSync(scratch, { recursive: true, force: true });
}
