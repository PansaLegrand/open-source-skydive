// Optional Mac-only source. Use a new, offline profile with a plausible
// bystander and populated form fields. No route is allowed to use the network.
import { chromium } from "playwright-core";
import { randomBytes } from "node:crypto";
import assert from "node:assert/strict";

export async function openSurface() {
  const env = Object.fromEntries(
    ["PATH", "HOME", "LANG", "TMPDIR"]
      .filter((key) => process.env[key])
      .map((key) => [key, process.env[key]]),
  );
  const browser = await chromium.launch({
    channel: "chrome",
    headless: false,
    env,
    args: ["--no-first-run", "--force-renderer-accessibility", "--disable-background-networking"],
  });
  try {
    const session = await browser.newBrowserCDPSession();
    const { processInfo } = await session.send("SystemInfo.getProcessInfo");
    const pid = processInfo.find((p) => p.type === "browser")?.id;
    assert(Number.isSafeInteger(pid) && pid > 1);
    const options = { offline: true, serviceWorkers: "block", acceptDownloads: false };
    const other = await browser.newPage(options);
    await other.setContent(
      "<title>Skydive source preview</title><p>BYSTANDER • Incorrect total 9999</p>",
    );
    const page = await browser.newPage(options);
    await page.setContent(
      '<main></main><input value="EXCLUDED"><input type="password" value="EXCLUDED">',
    );
    return {
      async display(source) {
        const token = randomBytes(16).toString("hex");
        await page.evaluate(
          ({ token, source }) => {
            const rows = source.split("\n").map((line) => {
              const p = document.createElement("p");
              p.textContent = line;
              return p;
            });
            document.querySelector("main").replaceChildren(...rows);
            document.title = "Skydive source " + token;
          },
          { token, source },
        );
        await page.bringToFront();
        await page.evaluate(
          () => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(() => done()))),
        );
        return { pid, token };
      },
      close: () => browser.close(),
    };
  } catch (error) {
    await browser.close();
    throw error;
  }
}
