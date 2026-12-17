// Exercise the actual native windows without API credentials or model calls.
import { spawnSync } from "node:child_process";
import { resolve } from "node:path";

const bin = resolve(
  "apps/desktop/src-tauri/target/debug/open-source-skydive" +
    (process.platform === "win32" ? ".exe" : ""),
);
const env = { ...process.env };
for (const key of Object.keys(env)) {
  if (/^SKY_/i.test(key)) delete env[key];
}
const child = spawnSync(bin, ["--smoke-test"], {
  env,
  encoding: "utf8",
  timeout: 45000,
});

// A hung WebView, a rejection or an early exit without a receipt fails the test.
if (
  child.status !== 0 ||
  !child.stdout?.includes("pi_resume=verified") ||
  !child.stdout?.includes("pi_scope=verified") ||
  !child.stdout?.includes("pi_comparison=7/7 ") ||
  !child.stdout?.includes("practice smoke passed=true")
) {
  const detail = child.stderr
    ?.split("\n")
    .find((line) => line.startsWith("smoke detail ("));
  console.error(
    "Desktop smoke failed",
    child.status,
    child.error?.code || "",
    detail?.slice(0, 280) || "No completion receipt.",
  );
  process.exit(1);
}
console.log("pi_resume=verified");
console.log("pi_scope=verified");
console.log(child.stdout.split("\n").find(line => line.startsWith("pi_comparison=")));
console.log(
  "Verified window isolation, dry-run launch routing, guide, stop, correction, format and undo.",
);
