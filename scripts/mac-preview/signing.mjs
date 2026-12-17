// The SHA-1 fingerprint selects a Keychain identity by the format codesign
// accepts. It is public metadata. Private keys never enter the build output.
import { execFileSync } from "node:child_process";
import { existsSync, lstatSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const keychain = join(homedir(), "Library/Keychains/login.keychain-db");
const directory = join(homedir(), "Library/Application Support/Open Source Skydive/Development");
const pin = join(directory, "identity");
const label = "Open Source Skydive Local Preview";
const unavailable = "Pinned signing identity unavailable. Check the login Keychain. No ad-hoc fallback.";

export function selectIdentity(output, expected) {
  if (expected !== undefined && !/^[a-f0-9]{40}$/i.test(expected)) throw Error(unavailable);
  const matches = new Set();
  for (const line of output.split("\n")) {
    const match = line.match(/^\s*\d+\)\s+([a-f0-9]{40})\s+"([^"]+)"(.*)$/i);
    if (!match) continue;
    const [, hash, name, status] = match;
    if (expected ? hash.toUpperCase() !== expected.toUpperCase() : name !== label) continue;
    // A local certificate deliberately has no trust override. Refuse
    // expired, revoked or otherwise invalid certificates.
    if (status.trim() && !(name === label && status.trim() === "(CSSMERR_TP_NOT_TRUSTED)"))
      throw Error(unavailable);
    matches.add(hash.toUpperCase());
  }
  if (matches.size > 1) throw Error("Ambiguous preview signer. Specify one certificate fingerprint.");
  const [selected] = matches;
  if (expected && !selected) throw Error(unavailable);
  return selected;
}

function identities() {
  return execFileSync("/usr/bin/security", ["find-identity", "-p", "codesigning", keychain], {
    encoding: "utf8",
  });
}

export function pinnedIdentity() {
  if (!existsSync(pin)) throw Error("Run npm run setup:preview:mac once before building.");
  const info = lstatSync(pin);
  if (!info.isFile() || info.uid !== process.getuid() || info.mode & 0o077) throw Error(unavailable);
  return selectIdentity(identities(), readFileSync(pin, "utf8").trim());
}

export function setup(expected) {
  if (existsSync(pin)) {
    const current = pinnedIdentity();
    if (expected && current !== expected.toUpperCase()) throw Error("The configured identity differs. No changes made.");
    console.log("Reusing the pinned Skydive signing identity.");
    return;
  }
  let selected = selectIdentity(identities(), expected);
  if (!selected) {
    execFileSync("/bin/bash", [fileURLToPath(new URL("setup.sh", import.meta.url))], { stdio: "inherit" });
    selected = selectIdentity(identities());
  }
  if (!selected) throw Error(unavailable);
  mkdirSync(dirname(pin), { mode: 0o700, recursive: true });
  writeFileSync(pin, selected + "\n", { mode: 0o600, flag: "wx" });
  console.log("Pinned the signing identity for local previews. Rebuild with npm run dev:mac.");
}

export function verifySigned(bundle, identifier, identity) {
  if (!lstatSync(bundle).isDirectory() || !/^[A-F0-9]{40}$/.test(identity)) throw Error(unavailable);
  const requirement = '-R=identifier "' + identifier + '" and certificate leaf = H"' + identity + '"';
  execFileSync("/usr/bin/codesign", ["--verify", "--strict", requirement, bundle], { stdio: "inherit" });
  const dr = execFileSync("/usr/bin/codesign", ["-d", "-r-", bundle], {
    encoding: "utf8", stdio: ["ignore", "pipe", "ignore"],
  }).trim();
  if (!dr.startsWith("designated => identifier ") || dr.includes("cdhash"))
    throw Error("The preview needs a stable certificate-based designated requirement.");
  return dr;
}
