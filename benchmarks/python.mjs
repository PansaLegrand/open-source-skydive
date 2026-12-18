// Resolve a working Python 3 command across platforms. On Windows, the
// Microsoft Store WindowsApps "python" alias can exit 9009 even when `py -3`
// is installed and functional.
import { spawnSync } from "node:child_process";

export function pythonCommand(env = process.env) {
  if (process.platform !== "win32") {
    return { bin: "python3", prefix: [] };
  }
  for (const candidate of [
    { bin: "python", prefix: [] },
    { bin: "py", prefix: ["-3"] },
  ]) {
    const probe = spawnSync(candidate.bin, [...candidate.prefix, "-I", "-c", "pass"], {
      env,
      stdio: "ignore",
      timeout: 5000,
    });
    if (probe.status === 0) return candidate;
  }
  return { bin: "python", prefix: [] };
}
