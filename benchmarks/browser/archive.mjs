// Local, disposable directory. Actual search, layout and scrolling take place
// in Chromium. No form, external scripts, cookies, or navigation on text entry.
import { createHash } from "node:crypto";

const filter = `
const field = document.querySelector('input');
const items = [...document.querySelectorAll('li')];
field.addEventListener('input', () => {
  const q = field.value.toLowerCase().trim();
  for(const item of items) item.hidden = !q || !item.textContent.toLowerCase().includes(q);
  const n=items.filter(item=>!item.hidden).length;
  document.querySelector('output').textContent=n+' matching reports';
  document.querySelector('section').hidden=n===0;
});`;
const digest = createHash("sha256").update(filter).digest("base64");

export function archive(rows) {
  return `<!doctype html><meta charset="utf-8"><title>Report archive</title>
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline';script-src 'sha256-${digest}'; form-action 'none'; base-uri 'none'">
<style>
*{box-sizing:border-box}body{font:20px system-ui;margin:0;color:#153c40;background:#f6f5ef}
header{background:#153c40;color:white;font-size:16px;letter-spacing:.14em;padding:22px 7%}
main,section{width:86%;margin:40px auto}h1{font:52px Georgia}label,small{display:block}
input{padding:18px;width:60%;font-size:24px;margin:12px 0;border-radius:6px;border:1px solid #66928e}
output{padding-left:24px}section{margin-top:540px;padding-bottom:100px}
li{border-top:1px solid #cbdfd8;padding:22px;background:white}a{color:#145e5a}
</style>
<header>NORTH PIER &nbsp; / &nbsp; TRAINING WORKSPACE</header>
<main><h1>Report archive</h1><label>Filter by category
<input type="search" autocomplete="off" placeholder="Sales, inventory or returns"></label>
<output></output><small>Search the local archive. Scroll down to view matches.</small></main>
<section hidden><h2>Matching reports</h2><ul>
${rows.map(([id, title]) => `<li hidden><a href="/${id}">${title}</a></li>`).join("")}
<li hidden>Inventory · December 16, 2026</li><li hidden>Returns · December 15, 2026</li>
</ul></section><script>${filter}</script>`;
}

export async function viewport(page) {
  return page.evaluate(() => {
    const el = document.querySelector("input");
    if (
      document.querySelectorAll("input").length !== 1 ||
      el.type !== "search" ||
      el.form ||
      el.disabled ||
      el.readOnly ||
      el.autocomplete !== "off"
    )
      throw Error("Filter changed");
    const offset = Math.round(window.scrollY);
    const end = document.documentElement.scrollHeight - innerHeight;
    return {
      filter_id: "category",
      query: el.value,
      offset,
      next: end > offset ? Math.min(end, offset + innerHeight) : null,
    };
  });
}

export async function move(page, before, command) {
  if (
    command.revision !== before.revision ||
    command.document !== before.document ||
    command.tab !== before.tab ||
    !before.viewport
  )
    throw Error("Stale control");
  const { query, filter_id, next, offset } = before.viewport;
  const f = command.tool;
  if (
    f.operation === "filter" &&
    f.element_id === filter_id &&
    query === "" &&
    typeof f.text === "string" &&
    f.text.trim() &&
    f.text.length <= 96 &&
    !/[\x00-\x1f\x7f]/u.test(f.text)
  ) {
    await page.getByRole("searchbox").fill(f.text);
    if ((await page.getByRole("searchbox").inputValue()) !== f.text) throw Error("Filter mismatch");
  } else if (f.operation === "scroll_down" && next > offset) {
    await page.mouse.move(1050, 530);
    await page.mouse.wheel(0, next - offset);
    await page.waitForFunction((y) => Math.round(window.scrollY) === y, next, { timeout: 2000 });
  } else throw Error("No eligible action");
}
