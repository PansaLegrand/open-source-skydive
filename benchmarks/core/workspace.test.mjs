import test from "node:test";
import assert from "node:assert/strict";
import {
  existsSync,
  linkSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { join } from "node:path";
import { createWorkspace, m1Instructions } from "./workspace.mjs";

test("each run has a private folder and verifies both drafts before and after Undo", () => {
  const a = createWorkspace(),
    b = createWorkspace();
  try {
    assert.notEqual(a.root, b.root);
    for (const color of ["Amber", "Beige", "Blue", "Coral", "Olive", "Red"])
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

test("the spoken sequence exercises a moving target, physical Stop and a separate Undo", () => {
  const s = createWorkspace();
  try {
    const rows = readdirSync(s.reports)
      .filter((name) => name.endsWith(".txt"))
      .sort();
    assert.equal(rows[1], "Beige Report.txt");
    assert.equal(rows[2], "Blue Report.txt");
    assert.equal(rows.reverse()[3], "Blue Report.txt");
    const steps = m1Instructions("test-model");
    let cursor = 0;
    for (const marker of [
      "open a new doc in pages",
      "--warm-pages",
      "warm_baseline=2",
      "open a new doc in pages",
      "warm_after=3",
      "Find the second report",
      "descending",
      "Wait, the blue one",
      "Blue in row four",
      "Select it",
      "trackpad during the preview",
      "Make the TextEdit window wider",
      "Undo",
      "No score is assigned",
    ]) {
      const found = steps.indexOf(marker, cursor);
      assert.ok(found !== -1, "Missing or out of order · " + marker);
      cursor = found + marker.length;
    }
  } finally {
    s.cleanup();
  }
});

const finder = { skip: process.platform !== "darwin" };
const header = Buffer.from("0000000142756431", "hex");
test(
  "Finder metadata in the original trial folders does not prevent cleanup",
  finder,
  () => {
    const s = createWorkspace();
    try {
      for (const dir of [s.reports, s.review, s.root])
        writeFileSync(join(dir, ".DS_Store"), header, { flag: "wx" });
      assert.equal(s.verify(), "home");
      assert.equal(s.cleanup(), true);
      assert(!existsSync(s.root));
    } finally {
      rmSync(s.root, { recursive: true, force: true });
    }
  },
);

test(
  "cleanup refuses ordinary files, symlinks, hard links and folders named .DS_Store",
  finder,
  () => {
    for (const kind of ["other", "symlink", "hardlink", "directory"]) {
      const s = createWorkspace();
      try {
        const path = join(s.reports, ".DS_Store");
        const extra = join(s.root, "Keep");
        writeFileSync(extra, header, { flag: "wx" });
        if (kind === "other")
          writeFileSync(path, "ordinary file", { flag: "wx" });
        if (kind === "symlink") symlinkSync(extra, path);
        if (kind === "hardlink") linkSync(extra, path);
        if (kind === "directory") mkdirSync(path);
        const before = lstatSync(path).ino;
        assert.equal(s.cleanup(), false);
        assert.equal(lstatSync(path).ino, before);
        assert.deepEqual(readFileSync(extra), header);
      } finally {
        rmSync(s.root, { recursive: true, force: true });
      }
    }
  },
);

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
