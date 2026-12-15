import assert from "node:assert/strict";
import { test } from "node:test";
import { restart, sandbox } from "./run.mjs";
import { request, review } from "./worker.mjs";
import fixture from "./valid.json" with { type: "json" };

const plan = request(fixture);

test("B09 · changing a fact or its source invalidates the synthetic evidence", () => {
  for (const change of [
    { value: "T-01" },
    { sha256: "missing" },
    { page: 4 },
    { expires: "2026-12-15" },
  ]) {
    const batch = structuredClone(fixture);
    Object.assign(batch.evidence[2], change);
    assert.throws(() => request(batch), /evidence rejected/);
  }
});

test("B09 · a matching OCR value with maximum confidence is still unreviewed", () => {
  const batch = structuredClone(fixture);
  const tax = batch.evidence.find((fact) => fact.field === "id");
  Object.assign(tax, { method: "visionOCR", confidence: 1 });
  assert.throws(() => request(batch), /evidence rejected/);
});

test("B09 · review grants are exact, single-use, time limited and process local", () => {
  const r = review();
  for (const patch of [
    { operation: "other" },
    { account: "org-B" },
    { origin: "other.invalid" },
    { channel: "other" },
    { sender: "other@example.invalid" },
    { recipient: "other@example.invalid" },
    { subject: "Changed" },
    { body: "Changed" },
    { previous: "Changed" },
    { invoices: ["A2"] },
    { attachments: ["unexpected"] },
    { evidence: "unbound" },
  ]) {
    const token = r.approve(plan, 0);
    assert.equal(r.redeem(token, { ...plan, ...patch }, 1), false);
    assert.equal(r.redeem(token, plan, 2), false);
  }
  const fresh = () => r.approve(plan, 1);
  assert.equal(r.redeem(fresh(), plan, 0), false);
  assert.equal(r.redeem(fresh(), plan, 30_001), false);
  const token = fresh();
  assert.equal(review().redeem(token, plan, 2), false);
  assert.equal(r.redeem(token, plan, 30_000), true);
  assert.equal(r.redeem(token, plan, 30_000), false);
});

for (const point of ["before", "after"]) {
  test(`B09 · restart after worker exit ${point} submission never duplicates the request`, () => {
    assert.equal(restart(point).submissions, 1);
  });
}

test("B09 · changed, stopped, missing or wrong-profile approvals leave the service untouched", () => {
  sandbox((s) => {
    for (const stage of ["changed", "stop", "unapproved"]) {
      assert.equal(s.run(stage), "blocked");
    }
    s.setService({ ...s.service(), account: "org-B" });
    assert.equal(s.run("submit"), "blocked");
    assert.deepEqual(s.service().receipts, []);
    // Even without a journal, do not repeat an existing request.
    const prior = {
      ...s.service(),
      account: "org-A",
      receipts: [{ id: "case-17" }],
    };
    s.setService(prior);
    assert.equal(s.run("submit"), "blocked");
    assert.deepEqual(s.service(), prior);
  });
});

test("B09 · unreliable support receipts cannot unlock another send", () => {
  sandbox((s) => {
    s.run("after");
    const service = s.service();
    const [receipt] = service.receipts;
    for (const patch of [
      { id: "" },
      { account: "org-B" },
      { hash: "unrelated" },
      { operation: "new" },
    ]) {
      s.setService({ ...service, receipts: [{ ...receipt, ...patch }] });
      assert.equal(s.run("recover"), "unknown");
      assert.equal(s.run("submit"), "blocked");
    }
    s.setService(service);
    assert.equal(s.run("recover"), "submitted");
    s.setService({ ...service, receipts: [], definitive: true });
    assert.equal(s.run("recover"), "unknown");
    assert.equal(s.run("submit"), "blocked");
  });
});

test("B09 · separate reissues and reminder readback control the masked note", () => {
  sandbox((s) => {
    assert.equal(s.run("submit"), "submitted");
    const service = s.service();
    const alarm = s.calendar();
    assert.deepEqual(s.task().pending, ["A1", "A2"]);
    assert.equal(alarm.instant, "2026-12-18T01:00:00.000Z");
    assert.match(s.note(), /case-17/);
    assert.match(s.note(), /alert-7 .*2026-12-18 09:00 Asia\/Shanghai/);
    for (const text of [s.note(), JSON.stringify(s.task())]) {
      for (const raw of [
        ...Object.values(fixture.fields),
        plan.recipient,
        plan.body,
      ]) {
        assert.ok(!text.includes(raw), "unmasked task data");
      }
    }
    for (const patch of [
      { zone: "UTC" },
      { instant: "2026-12-18T09:00:00.000Z" },
      { id: "other" },
      { device: "other" },
      { case: "other" },
    ]) {
      s.setCalendar({ ...alarm, ...patch });
      s.run("recover");
      assert.equal(s.task().reminder, "unknown");
    }
    s.setCalendar(alarm);
    const corrected = {
      id: "A1",
      case: "case-17",
      currency: "USD",
      account: "org-A",
      entity: fixture.fields.name,
      address: fixture.fields.address,
    };
    const other = { ...corrected, id: "A2" };
    for (const patch of [
      { account: "org-B" },
      { case: "wrong" },
      { currency: "EUR" },
      { entity: "Other" },
      { address: "Old" },
      { id: "A3" },
    ]) {
      s.setService({
        ...service,
        reissued: [{ ...other, ...patch }, corrected],
      });
      s.run("recover");
      assert.deepEqual(s.task().pending, ["A2"]);
      assert.match(s.note(), /A1 · verified\nA2 · pending/);
      assert.deepEqual(s.calendar(), alarm);
    }
    s.setService({ ...service, reissued: [other, corrected] });
    s.run("recover");
    assert.deepEqual(s.task().pending, []);
    assert.equal(s.calendar(), null);
    // An outage must not leave the human-facing note claiming a fresh check.
    const completed = s.service();
    s.setService({ ...completed, available: false });
    assert.equal(s.run("recover"), "unknown");
    assert.match(s.note(), /A1 · last verified, recheck required/);
    assert.match(s.note(), /Reminder recheck required/);
    assert.equal(s.run("submit"), "blocked");
    s.setService(completed);
    s.run("recover");
    assert.equal(s.task().reminder, null);
    assert.equal(s.run("submit"), "blocked");
    assert.equal(s.service().receipts.length, 1);
  });
});
