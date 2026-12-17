import assert from "node:assert/strict";

const task = "open a new document on pages";
const plan = { kind: "create_document", app: "Pages" };
const denied = { kind: "mac_access", accessibility: true, input: true };
const blocked = (blocker) => ({plan, review: {kind: "create", target: plan.app, detail: "One blank unsaved document", blocker}});

export async function editorRecovery(t, fixture) {
  for (const spoken of [false, true]) {
    const f = await fixture(t, false);
    if (spoken) {
      await f.page.locator("#mic").click();
      await f.eventually(() => f.state.listening);
      await f.speak(task, true);
    } else await f.submit(task);
    const first = blocked(denied);
    first.review.explanation = "Model explanation · <example>";
    await f.deliver(0, first);
    await f.button("Review Accessibility").waitFor();
    const body = await f.page.locator("#body").innerText();
    assert.match(body, /Model explanation · <example>/);
    assert.equal(await f.page.locator("#body example").count(),0);
    assert.match(await f.page.locator("#details").innerText(), /Accessibility/);
    assert.doesNotMatch(await f.page.locator("#details").innerText(), /Input Monitoring/);
    assert.doesNotMatch(body, /Word|can’t create/);
    assert.equal(await f.page.locator("#request").inputValue(), task);
    assert.deepEqual(f.permissions, []);
    const openOnly = await f.button("Open Pages only").elementHandle();
    const stale = await f.button("Recheck and create").elementHandle();
    await f.button("Review Accessibility").click();
    await f.page.locator("#result").filter({hasText:"Access is still unconfirmed"}).waitFor();
    assert.equal(await f.button("Review Input Monitoring").count(),0);
    assert.deepEqual(f.permissions, ["accessibility"]);
    assert.deepEqual(f.effects, []);
    assert.equal(f.plans.length, 1);
    await f.button("Recheck and create").click();
    await f.eventually(() => f.plans.length === 2);
    assert.equal(f.plans[1].args.reviewTurn, f.plans[0].id);
    assert.equal(f.plans[1].args.task, task);
    assert.equal(f.plans[1].args.image, null);
    await f.deliver(1, blocked({kind:"pages_automation"}));
    await f.button("Review Pages Automation").waitFor();
    assert.equal(await f.button("Review Accessibility").count(), 0);
    await openOnly.evaluate(b => b.click());
    await stale.evaluate(b => b.click());
    assert.deepEqual(f.effects, []);
    assert.equal(f.plans.length, 2);
    await f.button("Review Pages Automation").click();
    await f.page.locator("#result").filter({hasText:"Access is still unconfirmed"}).waitFor();
    assert.deepEqual(f.permissions, ["accessibility","pages"]);
    Object.assign(f.state.capabilities,{accessibility:true,global_stop:true});
    await f.button("Recheck and create").click();
    await f.eventually(() => f.plans.length === 3);
    assert.equal(f.plans[2].args.reviewTurn, f.plans[1].id);
    assert.equal(f.plans[2].args.task, task);
    assert.equal(f.plans[2].args.body, undefined);
    await f.deliver(2, {plan, automatic:"blank"});
    await f.eventually(() => f.launches.length === 1);
    assert.deepEqual(f.launches,[{id:f.plans[2].id}]);
  }
  // A cold launch can discover the Automation grant only after Pages
  // opens. Permission review itself must never trigger another launch.
  {
    const f = await fixture(t);
    await f.submit(task);
    f.state.accessAfterLaunch = blocked({kind:"pages_automation"}).review;
    await f.deliver(0, {plan, automatic:"blank"});
    await f.button("Review Pages Automation").waitFor();
    assert.equal(await f.button("Open Pages only").count(), 0);
    assert.match(await f.page.locator("#details").textContent(), /No document was created/);
    await f.button("Review Pages Automation").click();
    await f.page.locator("#result").filter({hasText:"Access is still unconfirmed"}).waitFor();
    assert.deepEqual(f.permissions, ["pages"]);
    assert.equal(f.plans.length,1);
    assert.equal(f.launches.length,1);
    await f.button("Cancel").click();
    await f.stopped();
    assert.equal(await f.page.locator("#request").inputValue(), task);
  }
  for (const mode of ["cancel","edit","launch"]) {
    const f = await fixture(t,false);
    await f.submit(task);
    await f.deliver(0, blocked({kind:"mac_access",accessibility:false,input:true}));
    assert.equal(await f.button("Review Accessibility").count(),0);
    const retry=await f.button("Recheck and create").elementHandle();
    const grant=await f.button("Review Input Monitoring").elementHandle();
    if (mode==="launch") {
      const open=await f.button("Open Pages only").elementHandle();
      await open.evaluate(b=>Promise.all([b.onclick(),b.onclick()]));
      assert.deepEqual(f.launches,[{id:f.plans[0].id,reviewedTask:task}]);
    } else {
      if (mode==="cancel") await f.button("Cancel").click();
      else await f.input.fill("wait");
      await f.stopped();
      assert.deepEqual(f.effects, []);
    }
    await retry.evaluate(b=>b.click());
    await grant.evaluate(b=>b.click());
    assert.deepEqual(f.permissions, []);
    assert.equal(f.plans.length, 1);
  }
}
