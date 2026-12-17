// A real Chrome DOM with offline responses. Route only the disposable context.
import { readFileSync } from "node:fs";
import assert from "node:assert/strict";

export async function searchForm(browser) {
  const page = await browser.newPage();
  const source = readFileSync(new URL("../../crates/computer-use/src/browser/search/chrome/control.js", import.meta.url), "utf8");
  const host = "www.example.org", query = "snow & ice";
  const field = '<form role="search" action="/lookup"><input type="search" name="term"></form>';
  const control = (op, pinned = false, results = false) =>
    page.evaluate(source + "(" + [host, query, op, pinned, results ? "/lookup" : null, results ? "term" : null].map(x => JSON.stringify(x)).join(",") + ")");
  let body = "";
  await page.route("**/*", route => route.fulfill({ contentType: "text/html", body }));
  const load = async (html, path = "/") => {
    body = html;
    await page.goto("https://" + host + path);
  };
  try {
    for (const bad of [
      field + field, field + '<input type="password">', field.replace("<form", '<form method="post"'),
      field.replace("/lookup", "https://other.example.org/lookup"),
      field.replace("<input", "<input disabled"), field.replace("<input", "<input hidden"),
      field + '<dialog open>Consent needed</dialog>', field.replace('type="search"', 'type="password"'),
      field.replace("<input", '<input value="existing"'),
    ]) {
      await load(bad);
      assert.equal(await control("observe"), null);
    }
    await load(field);
    assert.equal((await control("observe")).state, "home");
    assert.equal(await control("focus", true), true);
    assert.equal((await control("observe", true)).state, "focus");
    await page.evaluate(() => {
      const input = document.querySelector("input");
      input.replaceWith(input.cloneNode());
      document.querySelector("input").focus();
    });
    assert.equal(await control("fill", true), null);
    assert.equal(await page.locator("input").inputValue(), "");
    await load(field);
    await control("observe");
    assert.equal(await control("focus", true), true);
    assert.equal(await control("fill", true), true);
    assert.equal((await control("observe", true)).state, "fill");
    await load(field);
    await control("observe");
    assert.equal(await control("fill", true), true);
    assert.equal((await control("observe", true)).state, "fill");
    const populated = field.replace("<input", '<input value="snow &amp; ice"');
    const link = '<main><a href="/item">One result</a></main>';
    const path = "/lookup?term=snow+%26+ice";
    await load(populated, path);
    assert.equal(await control("observe", false, true), null);
    await page.evaluate(html => { document.body.innerHTML = html; }, populated + link);
    assert.equal((await control("observe", false, true)).state, "results");
    await load(populated + link, path + "&term=another");
    assert.equal(await control("observe", false, true), null);
    await load(populated + link, path);
    assert.equal((await control("observe", false, true)).state, "results");
  } finally {
    await page.close();
  }
}
