// A disposable set of documents inside the current login. Clean up only
// our files and Finder metadata inside directories created by this run.
import { createHash } from "node:crypto";
import { spawnSync } from "node:child_process";
import {
  closeSync,
  constants,
  fstatSync,
  lstatSync,
  mkdirSync,
  mkdtempSync,
  openSync,
  readdirSync,
  readFileSync,
  readSync,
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
function nodeId(s, directory = false) {
  if (!s || (directory ? !s.isDirectory() : !s.isFile() || s.nlink !== 1n))
    return null;
  return [s.dev, s.ino, s.birthtimeNs].join("/");
}
function identity(path, directory = false) {
  return nodeId(
    lstatSync(path, { bigint: true, throwIfNoEntry: false }),
    directory,
  );
}

// Finder can create this file after the workspace is prepared. Never follow
// links or treat the name by itself as evidence of Finder metadata.
function removeFinderMetadata(dir, owned) {
  const entries = readdirSync(dir);
  if (entries.length !== 1 || entries[0] !== ".DS_Store") return;
  const path = join(dir, entries[0]);
  const id = identity(path);
  if (!id || !owned()) return;
  const { O_RDONLY, O_NOFOLLOW, O_NONBLOCK } = constants;
  const fd = openSync(path, O_RDONLY | O_NOFOLLOW | O_NONBLOCK);
  try {
    const stat = fstatSync(fd, { bigint: true });
    if (nodeId(stat) !== id || stat.uid !== BigInt(process.getuid())) return;
    const header = Buffer.alloc(8);
    if (
      readSync(fd, header, 0, header.length, 0) === header.length &&
      header.readUInt32BE(0) === 1 &&
      header.toString("latin1", 4) === "Bud1" &&
      owned() &&
      identity(path) === id
    )
      unlinkSync(path);
  } finally {
    closeSync(fd);
  }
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
      const owned = () =>
        identity(root, true) === folders.get(root) &&
        identity(dir, true) === id;
      if (!owned()) return false;
      try {
        if (process.platform === "darwin") removeFinderMetadata(dir, owned);
        if (!owned()) return false;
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
    // Reverse sorting must move Blue away from both its original position
    // and the previous mark on the second row.
    for (const color of ["Amber", "Beige", "Blue", "Coral", "Olive", "Red"]) {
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

export function m1Instructions(model) {
  return [
    "Spoken M1 trial · Kie.ai / " + model,
    "Use a disposable profile with no personal documents. Prepare one resizable TextEdit test window with room to grow. Keep an independent observer for every attempt.",
    "This helper opens only a Finder folder. Enable the microphone yourself in Skydive for each turn. Check the configured planner before speaking. Use default voice settings for Pages.",
    "1. Cold Pages · With Pages closed and no window selected, say “open a new doc in pages”. Expect creation to start without a choice. Check for exactly one new editable unsaved blank, then close that test document.",
    "2. Warm Pages · Open two disposable blank documents in Pages. In a second terminal run the following command.",
    "   npm run bench:workspace -- --warm-pages",
    "   Wait for warm_baseline=2, then say “open a new doc in pages”. Expect one new blank without a prompt. Check warm_after=3, both originals unchanged and one new focused, editable, unsaved blank.",
    "3. Finder · Use List view (Command-2) in the temporary Skydive Reports folder. Turn off grouping and sort by Name ascending with all six reports visible and none selected. Enable Review speech before sending in Settings and target this window in Skydive. Say “Find the second report” and choose Plan in Finder. Check for a mark on Beige.",
    "4. Reverse the Name sort to descending without selecting a file. Say “Wait, the blue one”. Check that the mark moves to Blue in row four. Neither guide may select a file.",
    "5. Say “Select it”. Move the trackpad during the preview. Check for cancellation and no selection. After verified cancellation, repeat from step 3 as a new attempt without interruption. Verify only Blue Report.txt is selected.",
    "6. In the same session say “Make the TextEdit window wider”. Stop if the preview targets another window. Verify the width grows by 80 points with position, height and text unchanged. Say “Undo”. Check that the original frame and text are restored. Record any manual app handoff as an intervention.",
    "7. Record timings, failures and interventions independently, including speech onset, first correct mark, takeover, last dispatch and verified outcome. Never retry an uncertain change. No score is assigned.",
    "8. Mute and stop Skydive. Close only the disposable test windows before returning here.",
  ].join("\n");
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
        console.log(m1Instructions(profile.SKY_LLM_MODEL));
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
    } else if (!warmPages) {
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
