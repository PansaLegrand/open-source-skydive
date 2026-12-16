import { readFileSync } from "node:fs";
import { parseEnv } from "node:util";

export function plannerProfile() {
  const live = {};
  if (process.env.CI) throw Error("Run paid probes locally.");
  const keys = ["SKY_LLM_PROTOCOL", "SKY_LLM_MODEL", "SKY_LLM_BASE", "SKY_LLM_KEY"];
  const source = keys.some(k => k in process.env) ? process.env : parseEnv(readFileSync(".env.local", "utf8"));
  for (const key of keys) live[key] = source[key];
  if (keys.some(k => !live[k]?.trim()) || !["responses","chat"].includes(live.SKY_LLM_PROTOCOL) ||
      !/^[\w./-]{1,96}$/.test(live.SKY_LLM_MODEL)) throw Error("Supply one complete planner profile.");
  return live;
}

export function testBinary(built) {
  if (built.code === 0) {
    for (const line of built.output.trim().split("\n")) {
      const event = JSON.parse(line);
      if (event.reason === "compiler-artifact" && event.profile.test &&
          event.target.name === "open-source-skydive" && event.executable) return event.executable;
    }
  }
}
