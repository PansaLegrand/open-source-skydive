import test from "node:test";
import assert from "node:assert/strict";
import {
  existsSync,
  readFileSync,
  renameSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { createWorkspace } from "./workspace.mjs";

test("each run has a private folder and verifies both drafts before and after Undo", () => {
  const a = createWorkspace(),
    b = createWorkspace();
  try {
    assert.notEqual(a.root, b.root);
    for (const color of ["Amber", "Beige", "Blue", "Red"])
      assert.equal(
        readFileSync(join(a.reports, color + " Report.txt"), "utf8"),
        "Synthetic " + color + " report.\n",
      );
    assert.equal(a.verify(), "home");
    const move = (src, dst, name) =>
      renameSync(join(src, name), join(dst, name));
    move(a.root, a.review, "Draft A.txt");
    assert.equal(a.verify(), "partial");
    move(a.root, a.review, "Draft B.txt");
    assert.equal(a.verify(), "moved");
    for (const name of ["Draft B.txt", "Draft A.txt"])
      move(a.review, a.root, name);
    assert.equal(a.verify(), "home");
    assert.equal(a.cleanup(), true);
    assert(!existsSync(a.root));
    assert.equal(b.verify(), "home");
  } finally {
    b.cleanup();
    if (existsSync(a.root)) a.cleanup();
  }
});

test("cleanup preserves modified files and unexpected additions", () => {
  const s = createWorkspace();
  try {
    const replaced = join(s.root, "Draft A.txt"),
      extra = join(s.root, "Extra.txt");
    writeFileSync(replaced, "changed");
    writeFileSync(extra, "other");
    assert.equal(s.verify(), "changed");
    assert.equal(s.cleanup(), false);
    assert.equal(readFileSync(replaced, "utf8"), "changed");
    assert.equal(readFileSync(extra, "utf8"), "other");
    assert(!existsSync(join(s.root, "Draft B.txt")));
  } finally {
    rmSync(s.root, { recursive: true, force: true });
  }
});

test("a substituted review directory cannot redirect cleanup", () => {
  const a = createWorkspace(),
    b = createWorkspace();
  try {
    renameSync(a.review, join(a.root, "Parked"));
    symlinkSync(
      b.root,
      a.review,
      process.platform === "win32" ? "junction" : "dir",
    );
    assert.equal(a.verify(), "changed");
    assert.equal(a.cleanup(), false);
    assert.equal(b.verify(), "home");
  } finally {
    rmSync(a.root, { recursive: true, force: true });
    b.cleanup();
  }
});
