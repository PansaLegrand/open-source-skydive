// Real AX/UIA against an isolated, network-blocked Chrome process. No model.
import { chromium } from "playwright-core";
import { randomBytes } from "node:crypto";
import { execFileSync, spawn } from "node:child_process";
import { once } from "node:events";
import assert from "node:assert/strict";
const env = Object.fromEntries(
  Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)),
);
const args = [
  "test",
  "--locked",
  "-p",
  "skydive-computer-use",
  "--lib",
  "focused_field_trial",
];
execFileSync("cargo", [...args, "--no-run"], { env, stdio: "inherit" });
const browser = await chromium.launch({
  channel: "chrome",
  headless: false,
  env,
  args: [
    "--no-first-run",
    "--force-renderer-accessibility",
    "--disable-background-networking",
  ],
});
try {
  const chrome = await browser.newBrowserCDPSession();
  const { processInfo } = await chrome.send("SystemInfo.getProcessInfo");
  const pid = processInfo.find((p) => p.type === "browser").id;
  const page = await browser.newPage();
  await page.route("**/*", (r) => r.abort());
  const nonce = randomBytes(16).toString("hex");
  const seed = "Draft " + nonce;
  for (const [test, markup] of [
    ["protected", '<input type="password" id="target">'],
    ["protected", '<input aria-label="Verification code" id="target">'],
    ["edit", '<textarea aria-label="Notes" id="target"></textarea>'],
    ["revise", '<textarea aria-label="Notes" id="target"></textarea>'],
  ]) {
    await page.setContent(
      "<title>Skydive field " +
        nonce +
        "</title>" +
        markup +
        '<input id="other" value="Unrelated">',
    );
    const field = page.locator("#target");
    await field.fill(seed);
    await field.evaluate((el, seed) => {
      window.edits = [];
      el.addEventListener("input", () =>
        window.edits.push(
          el.value === seed
            ? "original"
            : el.value === "Header 🪂: " + seed ? "header" : el.value === "New header: " + seed ? "revised"
            : el.value === seed + " · reviewed"
              ? "expected"
              : "mismatch",
        ),
      );
    }, seed);
    await page.bringToFront();
    await page.evaluate(
      () =>
        new Promise((resolve) =>
          requestAnimationFrame(() => requestAnimationFrame(resolve)),
        ),
    );
    const child = spawn("cargo", [...args, "--", "--ignored", "--nocapture"], {
      env: {
        ...env,
        SKY_TEST_FIELD_PID: String(pid),
        SKY_TEST_FIELD_NONCE: nonce,
        SKY_TEST_FIELD_CASE: test,
      },
      stdio: ["ignore", "inherit", "inherit"],
      timeout: 30000,
    });
    const [code] = await once(child, "close");
    const seen = await page.evaluate(() => window.edits);
    if (code !== 0) console.error("Fixture DOM observations", seen);
    assert.equal(code, 0);
    assert.deepEqual(seen, test === "edit" ? ["expected", "original"] : test === "revise" ? ["header","revised","header","original"] : []);
    assert.equal(await page.locator("#other").inputValue(), "Unrelated");
    assert.equal(await field.inputValue(), seed);
  }
  console.log(
    "field_fixture=verified protected=2 changed=1 restored=1 prepend=1 revised=1 bystander=unchanged",
  );
} finally {
  await browser.close();
}
