// Test-only browser adapter. No user profile, external requests, arbitrary URLs,
// injected scripts or credentials. Only these in-memory navigations are served.
import { chromium } from "playwright-core";
import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";

const origin = "https://workspace.invalid";
const docs = new Map([
  [origin + "/", 1],
  [origin + "/d6", 2],
  [origin + "/a3", 3],
  [origin + "/b2", 4],
]);
const reports = [
  ["a3", "Daily sales · December 16, 2026"],
  ["d6", "Daily sales · December 15, 2026"],
  ["b2", "Daily sales · December 14, 2026"],
];
const report = readFileSync(new URL("../sales-report/index.html",import.meta.url),"utf8");
const browser = await chromium.launch({ channel: "chrome", headless: true, timeout: 20000 });
const watchdog = setTimeout(() => process.exit(1), 180000);
try {
  const context = await browser.newContext({ javaScriptEnabled:false, serviceWorkers:"block",
    acceptDownloads:false, viewport:{width:1220,height:758}, deviceScaleFactor:1 });
  let revision = 1;
  await context.route("**/*", async route => {
    const req = route.request();
    const doc = docs.get(req.url());
    if (!doc || req.method() !== "GET" || !req.isNavigationRequest()) return route.abort();
    const order = revision === 1 ? reports : [reports[1], reports[0], reports[2]];
    const body = doc === 1
      ? '<meta charset="utf-8"><title>Daily reports</title><h1>Sales archive</h1>' +
        order.map(([href,label]) => `<p><a href="/${href}">${label}</a></p>`).join("")
      : doc === 2 ? report : "<title>Different period</title><h1>Wrong reporting day</h1>";
    return route.fulfill({contentType:"text/html; charset=utf-8",body});
  });
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  await page.goto(origin + "/");
  async function observe() {
    if (context.pages().length !== 1 || !docs.has(page.url())) throw Error("Scope lost");
    const links = [];
    for (const link of await page.getByRole("link").all()) {
      if (!await link.isVisible()) continue;
      const target = new URL(await link.getAttribute("href"), page.url());
      const destination = docs.get(target.href);
      if (!destination || target.origin !== origin) throw Error("Outside fixture");
      links.push({id:`r${revision}-${links.length}`, label:await link.innerText(), destination});
    }
    return {tab:1, revision, document:docs.get(page.url()), links};
  }
  let dispatched = false;
  for await (const line of createInterface({ input:process.stdin })) {
    const message = JSON.parse(line);
    switch (message.kind) {
    case "observe":
      console.log(JSON.stringify(await observe()));
      break;
    case "reorder":
      if (revision !== 1 || dispatched) throw Error("Invalid reset");
      revision++;
      await page.reload();
      console.log(JSON.stringify(await observe()));
      break;
    case "follow": {
      if (dispatched) throw Error("Repeated dispatch");
      const current = await observe();
      const index = current.links.findIndex(link => link.id === message.id);
      const link = current.links[index];
      if (!link || link.destination !== message.destination || link.label !== message.label)
        throw Error("Stale link");
      dispatched = true;
      await page.getByRole("link").nth(index).click();
      await page.waitForLoadState("load");
      revision++;
      console.log(JSON.stringify(await observe()));
      break;
    }
    case "capture":
      if (!dispatched || !docs.has(page.url()) || context.pages().length !== 1)
        throw Error("Missing page");
      console.log(JSON.stringify({image:"data:image/jpeg;base64," +
        (await page.screenshot({type:"jpeg",quality:95})).toString("base64")}));
      break;
    default:
      throw Error("Unsupported test action");
    }
  }
} finally {
  clearTimeout(watchdog);
  await browser.close();
}
