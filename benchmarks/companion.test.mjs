import {test} from "node:test";
import assert from "node:assert/strict";
import {chromium} from "playwright-core";
import {inspectPage} from "../apps/companion/inspect.js";
import {readFileSync} from "node:fs";

test("real Chrome DOM read excludes form data and refuses authentication pages",async t=>{
  const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>!/^SKY_/i.test(k)));
  const browser=await chromium.launch({channel:"chrome",headless:true,env});
  t.after(()=>browser.close());
  const p=await browser.newPage();
  await p.route("**/*",route=>route.fulfill({contentType:"text/html",body:'<main><h1>Quarterly review</h1><p>Orders 312</p><input value="PRIVATE"><form><p>HIDDEN</p></form><p hidden>DECOY</p></main>'}));
  await p.goto("https://test.invalid/report");
  const result=await p.evaluate(inspectPage);
  assert.equal(result.origin,"https://test.invalid");
  assert.equal(result.text,"Quarterly review\nOrders 312");
  await p.evaluate(()=>document.querySelector("input").type="password");
  assert.equal(await p.evaluate(inspectPage),null);
  await p.goto("https://test.invalid/checkout");
  assert.equal(await p.evaluate(inspectPage),null);
  const manifest=JSON.parse(readFileSync("apps/companion/manifest.json","utf8"));
  assert.deepEqual(manifest.permissions,["activeTab","scripting"]);
  assert.equal(manifest.host_permissions,undefined);
});
