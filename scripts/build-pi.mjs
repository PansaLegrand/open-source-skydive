// Build only the local loop. Include the pinned MIT notices in the shipped asset.
import { build } from "esbuild";
import { readFileSync, writeFileSync, existsSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

process.chdir(fileURLToPath(new URL("../", import.meta.url)));
const target = "apps/desktop/ui/pi-worker.js";
const read = file => readFileSync(file, "utf8");
const notice = read("apps/desktop/pi/LICENSE-Pi") + "\n\n" +
  read("node_modules/@earendil-works/pi-schema/THIRD_PARTY_NOTICES/typebox-LICENSE");
const result = await build({
  absWorkingDir: process.cwd(),
  entryPoints: ["apps/desktop/pi/worker.mjs"],
  platform: "browser", format: "iife", target: "es2022",
  bundle: true, write: false, minify: true, metafile: true,
  banner: { js: "/*! Pi Agent Core, Pi AI and Pi Schema\n" + notice + "\n*/" },
  plugins: [{name:"pi-without-provider-sdks", setup(builder) {
    builder.onResolve({ filter: /^@earendil-works\/pi-ai$/ },
      () => ({ path: resolve("apps/desktop/pi/ai.mjs") }));
  }}],
});
const inputs = Object.keys(result.metafile.inputs);
if (!inputs.some(path => path.endsWith("/pi-agent-core/dist/agent-loop.js")) ||
    inputs.some(path => path.includes("/providers/")) || result.outputFiles.length !== 1)
  throw Error("Unexpected Pi bundle graph");
const { text } = result.outputFiles[0];
if (!existsSync(target) || read(target) !== text) writeFileSync(target, text);
console.log("Pi worker · " + Buffer.byteLength(text) + " bytes");
