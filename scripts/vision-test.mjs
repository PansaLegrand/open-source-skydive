// A fixed synthetic input. Never take a live screenshot or accept paths from a model.
import { readFileSync } from "node:fs";
import { spawnSync } from "node:child_process";
const jpeg = readFileSync(
  new URL("../benchmarks/fixtures/export.jpg", import.meta.url),
);
const result = spawnSync(
  "cargo",
  [
    "test",
    "--locked",
    "--manifest-path",
    "apps/desktop/src-tauri/Cargo.toml",
    "live_vision",
    "--",
    "--ignored",
    "--nocapture",
  ],
  {
    env: {
      ...process.env,
      SKY_TEST_JPEG: "data:image/jpeg;base64," + jpeg.toString("base64"),
    },
    stdio: "inherit",
  },
);
process.exitCode = result.status ?? 1;
