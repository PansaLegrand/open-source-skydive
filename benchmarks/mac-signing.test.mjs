import assert from "node:assert/strict";
import { test } from "node:test";
import { selectIdentity } from "../scripts/mac-preview/signing.mjs";

const local = "Open Source Skydive Local Preview";
const sha = "ABC1237890".repeat(4);
const alternate = "1234567890".repeat(4);
const listing = (id, label = local, reason = "") => '  1) ' + id + ' "' + label + '" ' + reason;

test("the local certificate is selected only by setup, and updates require its pin", () => {
  const found = listing(sha, local, "(CSSMERR_TP_NOT_TRUSTED)");
  const apple = listing(alternate, "Apple Development");
  assert.equal(selectIdentity(apple), undefined);
  assert.equal(selectIdentity(found), sha);
  assert.equal(selectIdentity(found + "\n" + apple, alternate), alternate);
  assert.equal(selectIdentity(found, sha.toLowerCase()), sha);
  assert.throws(() => selectIdentity(apple, sha));
  assert.throws(() => selectIdentity("", sha));
});

test("never silently replace the developer identity or fall back to ad hoc", () => {
  const listingPair = listing(sha) + "\n" + listing(alternate);
  assert.throws(() => selectIdentity(listingPair));
  assert.equal(selectIdentity(listingPair, sha), sha);
  for (const bad of ["-", "", "Apple Development", sha + "0"])
    assert.throws(() => selectIdentity(listingPair, bad));
  assert.throws(() => selectIdentity(listing(sha, local, "(CSSMERR_TP_CERT_EXPIRED)"), sha));
  assert.throws(() => selectIdentity(listing(sha, "Other", "(CSSMERR_TP_NOT_TRUSTED)"), sha));
});
