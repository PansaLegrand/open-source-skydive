// A disposable set of documents inside the current login. Only files created
// by this process are eligible for cleanup. No caller-supplied deletion root.
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import {
  lstatSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  realpathSync,
  rmdirSync,
  unlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline/promises";
import { fileURLToPath, pathToFileURL } from "node:url";
import { parseArgs } from "node:util";
import { plannerProfile } from "../release/planner.mjs";

const digest = (bytes) => createHash("sha256").update(bytes).digest("hex");
function identity(path, directory = false) {
  const s = lstatSync(path, { bigint: true, throwIfNoEntry: false });
  if (!s || (directory ? !s.isDirectory() : !s.isFile() || s.nlink !== 1n))
    return null;
  return [s.dev, s.ino, s.birthtimeNs].join("/");
}

export function createWorkspace() {
  const root = mkdtempSync(join(realpathSync(tmpdir()), "skydive-trial-"));
  const review = join(root, "Review");
  const reports = join(root, "Skydive Reports");
  const folders = new Map([[root, identity(root, true)]]);
  const files = [];
  const intact = () =>
    [...folders].every(([folder, id]) => id && identity(folder, true) === id);
  const write = (name, text, movable = false) => {
    const path = join(root, name);
    writeFileSync(path, text, { flag: "wx", mode: 0o600 });
    files.push({
      name,
      movable,
      id: identity(path),
      size: Buffer.byteLength(text),
      hash: digest(text),
    });
  };
  function matches(file, dir) {
    const path = join(dir, file.name);
    return (
      file.id &&
      identity(path) === file.id &&
      lstatSync(path).size === file.size &&
      digest(readFileSync(path)) === file.hash
    );
  }
  function verify() {
    if (!intact()) return "changed";
    const at = files.map((f) =>
      matches(f, root)
        ? "home"
        : f.movable && matches(f, review)
          ? "moved"
          : "changed",
    );
    if (at.includes("changed")) return "changed";
    return ["home", "partial", "moved"][at.filter((v) => v === "moved").length];
  }
  function cleanup() {
    if (!intact()) return false;
    for (const file of files) {
      for (const dir of file.movable ? [root, review] : [root]) {
        if (intact() && matches(file, dir)) unlinkSync(join(dir, file.name));
      }
    }
    for (const [dir, id] of [...folders].reverse()) {
      if (identity(dir, true) !== id) return false;
      try {
        rmdirSync(dir);
      } catch (error) {
        if (["ENOTEMPTY", "EEXIST"].includes(error.code)) return false;
        throw error;
      }
    }
    return true;
  }
  try {
    mkdirSync(review, { mode: 0o700 });
    folders.set(review, identity(review, true));
    mkdirSync(reports, { mode: 0o700 });
    folders.set(reports, identity(reports, true));
    for (const color of ["Amber", "Beige", "Blue", "Red"]) {
      write(
        join("Skydive Reports", color + " Report.txt"),
        "Synthetic " + color + " report.\n",
      );
    }
    write("Draft A.txt", "Workshop agenda. Review the proposed dates.\n", true);
    write("Draft B.txt", "Workshop agenda. Confirm the facilitators.\n", true);
    write("Unrelated.txt", "This bystander must remain unchanged.\n");
    const day = (days) => {
      const d = new Date();
      d.setDate(d.getDate() + days);
      return d.toLocaleDateString("en-US", {
        day: "numeric",
        month: "long",
        year: "numeric",
      });
    };
    const page = (title, items) =>
      '<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src \'none\'"><title>' +
      title +
      "</title><h1>" +
      title +
      "</h1><ul>" +
      items.map((s) => "<li>" + s + "</li>").join("") +
      "</ul>";
    write(
      "Issues.html",
      page("Workshop issues", [
        "The sign-up page loses the last row.",
        "The agenda has the wrong time zone.",
        "The PDF index skips page eight.",
      ]),
    );
    write(
      "Schedule.html",
      page("Meetings", [
        day(0) + " 09:00 Budget with Taylor",
        day(1) + " 10:30 Design with Robin",
        day(1) + " 15:00 Site visit with Alex",
        day(2) + " 11:00 Review with Sam",
      ]),
    );
    return { root, review, reports, verify, cleanup };
  } catch (e) {
    cleanup();
    throw e;
  }
}

async function main() {
  process.chdir(fileURLToPath(new URL("../../", import.meta.url)));
  const {
    values: { manual, live, capture, m1, fields, "warm-pages": warmPages },
  } = parseArgs({
    options: {
      manual: { type: "boolean" },
      m1: { type: "boolean" },
      fields: { type: "boolean" },
      "warm-pages": { type: "boolean" },
      live: { type: "boolean" },
      capture: { type: "boolean" },
    },
  });
  if ((m1 || warmPages) && (process.platform !== "darwin" || process.env.CI))
    throw Error("These trials require an interactive Mac.");
  if (m1 && (capture || live || fields || warmPages))
    throw Error("Run --m1 separately so other diagnostics cannot take focus.");
  const profile = live || m1 ? plannerProfile() : null;
  if (profile) {
    const url = new URL(profile.SKY_LLM_BASE);
    if (
      profile.SKY_LLM_PROTOCOL !== "responses" ||
      url.protocol !== "https:" ||
      !/(^|\.)kie\.ai$/.test(url.hostname)
    )
      throw Error("Use the Kie.ai Responses profile.");
  }
  const space = createWorkspace();
  console.log("Disposable workspace · " + space.root);
  const env = Object.fromEntries(
    Object.entries(process.env).filter(([k]) => !/^SKY_/i.test(k)),
  );
  Object.assign(env, { TMPDIR: space.root, TMP: space.root, TEMP: space.root });
  const check = (command, args, extra = {}) => {
    const child = spawnSync(command, args, {
      env: { ...env, ...extra },
      stdio: "inherit",
    });
    if (child.status !== 0)
      throw Error("Trial failed. No qualification result was recorded.");
  };
  try {
    if (warmPages) {
      console.log(
        "With two disposable blank Pages documents open, request a third in Skydive after warm_baseline appears. This observer only reads.",
      );
      check("cargo", [
        "test",
        "--locked",
        "-p",
        "skydive-computer-use",
        "pages_warm_observer",
        "--",
        "--ignored",
        "--nocapture",
      ]);
    }
    if (manual || m1) {
      if (m1) {
        console.log(
          [
            "Spoken M1 trial · Kie.ai / " + profile.SKY_LLM_MODEL,
            "This only prepares Finder. Start the microphone yourself in the tested Skydive app.",
            "1. With Pages closed, say “open a new doc in pages”. Approve task planning and one blank. Check the result, then close only that test blank.",
            "2. Open Skydive Reports in Finder List view (Command-2), sort by Name ascending and select this window in Skydive. Use Plan in Finder.",
            "3. Say “Find the second report”. Expect a mark on Beige. Say “Wait, the blue one”. Expect the mark on Blue. Neither guide should select a file.",
            "4. Say “Select it”. Move the trackpad during the preview. Confirm no selection, then repeat with a fresh request and no interruption.",
            "5. Mute and stop Skydive. Close the test window, then return here. Record actual outcomes independently. No score is assigned.",
          ].join("\n"),
        );
        check("/usr/bin/open", [space.reports]);
      }
      const prompt = createInterface({
        input: process.stdin,
        output: process.stdout,
      });
      const abort = new AbortController();
      const cancel = () => abort.abort();
      prompt.once("SIGINT", cancel);
      process.once("SIGINT", cancel);
      process.once("SIGTERM", cancel);
      prompt.once("close", cancel);
      try {
        await prompt.question(
          "Use only these test files. Press Return after closing the test windows. ",
          { signal: abort.signal },
        );
      } catch (error) {
        if (error.name !== "AbortError") throw error;
        process.exitCode = 130;
        return;
      } finally {
        process.removeListener("SIGINT", cancel);
        process.removeListener("SIGTERM", cancel);
        prompt.close();
      }
    } else {
      check("cargo", [
        "test",
        "--locked",
        "--manifest-path",
        "apps/desktop/src-tauri/Cargo.toml",
        "session::organize::",
      ]);
    }
    if (capture)
      check(process.execPath, [
        "scripts/b10/read-surface.mjs",
        "--capture",
        "--track",
      ]);
    if (fields) check(process.execPath, ["scripts/b10/field.mjs"]);
    if (live)
      check(
        process.execPath,
        ["benchmarks/browser/demo.mjs", "--live", "--temporary"],
        profile,
      );
    const state = space.verify();
    console.log("Fixture locations · " + state);
    if (state !== "home")
      throw Error(
        "Expected both originals in place and every bystander unchanged.",
      );
  } finally {
    if (space.cleanup())
      console.log("Removed this run’s test files and directory.");
    else {
      console.error(
        "Workspace contains unexpected changes. Left remaining files in place.",
      );
      process.exitCode = 1;
    }
  }
}
if (
  process.argv[1] &&
  import.meta.url === pathToFileURL(resolve(process.argv[1])).href
)
  await main();
