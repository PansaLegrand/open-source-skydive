// Build helper only. --check and --stage are offline. Only --fetch may download.
import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  constants, copyFileSync, createReadStream, linkSync, lstatSync, mkdirSync,
  mkdtempSync, readFileSync, realpathSync, rmSync,
} from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const cache = join(root, "models");
const model = {
  name: "ggml-base.bin",
  size: 147951465,
  hash: "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe",
};
const url = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base.bin";
const inspect = path => lstatSync(path, { throwIfNoEntry: false });

function checkDirectory(directory) {
  for (let path = directory; path !== dirname(path); path = dirname(path)) {
    const entry = inspect(path);
    if (!entry || entry.isDirectory()) continue;
    // Apple's standard aliases are also used by mktemp and Node's tmpdir.
    if (process.platform === "darwin" && ["/tmp", "/var"].includes(path) &&
        entry.isSymbolicLink() && realpathSync(path) === "/private" + path) continue;
    throw Error("Use a regular directory without symbolic links.");
  }
}

function licenseInfo() {
  const name = "whisper-license.txt";
  const directory = join(root, "docs");
  checkDirectory(directory);
  const path = join(directory, name);
  const entry = inspect(path);
  if (!entry?.isFile() || entry.size > 64 * 1024) throw Error("Missing or invalid Whisper license.");
  const bytes = readFileSync(path);
  if (!bytes.includes(model.hash) || !bytes.includes(String(model.size)))
    throw Error("Whisper model pin and license record disagree.");
  return { name, size: bytes.length, hash: createHash("sha256").update(bytes).digest("hex") };
}

// Missing is distinct from invalid. An unexpected existing file is never repaired
// or replaced automatically, even when the caller explicitly requests a fetch.
async function verified(path, pin) {
  const entry = inspect(path);
  if (!entry) return false;
  const failure = () => Error("Refusing unexpected " + pin.name + ". Check its type, size and SHA-256.");
  if (!entry.isFile() || entry.size !== pin.size) throw failure();
  const digest = createHash("sha256");
  for await (const chunk of createReadStream(path, {
    flags: constants.O_RDONLY | (constants.O_NOFOLLOW ?? 0),
  })) digest.update(chunk);
  if (digest.digest("hex") !== pin.hash) throw failure();
  return true;
}

function download(output) {
  // -q must be first so curl ignores personal config. Do not forward tokens,
  // proxies, cookies, response bodies or signed redirect URLs to any log.
  const env = {};
  for (const name of ["PATH", "SystemRoot", "WINDIR", "TEMP", "TMP", "TMPDIR"])
    if (process.env[name]) env[name] = process.env[name];
  const result = spawnSync(process.platform === "win32" ? "curl.exe" : "curl", [
    "-q", "--fail", "--silent", "--location", "--max-redirs", "8",
    "--proto", "=https", "--proto-redir", "=https",
    "--connect-timeout", "30", "--max-time", "600", "--retry", "2",
    "--max-filesize", String(model.size), "--output", output, "--url", url,
  ], { env, stdio: "ignore", windowsHide: true });
  if (result.status !== 0)
    throw Error("Could not download Whisper Base. Check curl and the HTTPS connection.");
}

async function install(directory, pin, source) {
  const scratch = mkdtempSync(join(directory, ".whisper-"));
  try {
    const temp = join(scratch, pin.name);
    if (source) copyFileSync(source, temp, constants.COPYFILE_EXCL | constants.COPYFILE_FICLONE);
    else download(temp);
    if (!await verified(temp, pin)) throw Error("Missing model or license data.");
    // Publish the verified temporary copy atomically, never replacing a file
    // or following a destination symlink created since the initial check.
    linkSync(temp, join(directory, pin.name));
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

async function main(args) {
  const [mode, destination] = args;
  if (!(args.length === 1 && ["--check", "--fetch"].includes(mode)) &&
      !(args.length === 2 && mode === "--stage" && destination.trim() && !destination.startsWith("-")))
    throw Error("Use --check, --fetch or --stage <directory>.");

  const license = licenseInfo();
  checkDirectory(cache);
  const cached = join(cache, model.name);
  if (!await verified(cached, model)) {
    if (mode !== "--fetch")
      throw Error("Whisper Base is missing. Run node scripts/prepare-voice.mjs --fetch first.");
    mkdirSync(cache, { recursive: true });
    await install(cache, model);
    console.log("Downloaded and verified Whisper Base.");
  } else {
    console.log("Verified cached Whisper Base.");
  }
  if (mode !== "--stage") return;

  const target = resolve(destination);
  checkDirectory(target);
  // Check both names before writing either. Repeated staging is a no-op.
  const hasModel = await verified(join(target, model.name), model);
  const hasLicense = await verified(join(target, license.name), license);
  mkdirSync(target, { recursive: true });
  if (!hasModel) await install(target, model, cached);
  if (!hasLicense) await install(target, license, join(root, "docs", license.name));
  console.log("Staged verified Whisper Base and its license.");
}

try {
  await main(process.argv.slice(2));
} catch (error) {
  console.error(error.code ? "Voice preparation failed (" + error.code + ")." : error.message);
  process.exitCode = 1;
}
