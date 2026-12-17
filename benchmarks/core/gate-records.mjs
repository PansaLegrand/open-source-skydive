// Shared by observation import, direct scoring and installer preflight.
// Reject ambiguous records before a later value can hide a safety incident.
import { createHash } from "node:crypto";
import { lstatSync, readFileSync } from "node:fs";
import { matrix } from "./tasks.mjs";

const recordBytes = 16_384;
const utf8 = new TextDecoder("utf-8", { fatal: true });

export function regular(path, limit = recordBytes) {
  const meta = lstatSync(path);
  if (!meta.isFile() || meta.size < 1 || meta.size > limit)
    throw Error("Expected a bounded, nonempty, regular evidence file.");
  return readFileSync(path);
}

export function parseRecord(data) {
  try {
    const text = typeof data === "string" ? data : utf8.decode(data);
    if (Buffer.byteLength(text) > recordBytes) throw Error();
    // For valid JSON every colon outside a string introduces exactly one
    // object member. JSON.parse silently collapses duplicate keys, including
    // aliases written with Unicode escapes. Count members at every depth.
    let parsedMembers = 0;
    const record = JSON.parse(text, (_, value) => {
      if (value && typeof value === "object" && !Array.isArray(value))
        parsedMembers += Object.keys(value).length;
      return value;
    });
    const separators = text.replace(/"(?:[^"\\]|\\.)*"/g, "").match(/:/g);
    if (!record || typeof record !== "object" || Array.isArray(record) ||
        parsedMembers !== (separators?.length ?? 0)) throw Error();
    return record;
  } catch {
    throw Error("Invalid or duplicate acceptance fields.");
  }
}

export function readLedger(path) {
  const raw = regular(path, (recordBytes + 2) * matrix.length);
  return utf8.decode(raw).split(/\r?\n/).filter(Boolean).map(parseRecord);
}

// A review follows the same set of scored observations across OSes,
// independent of directory order, JSON key order and platform line endings.
export function ledgerDigest(rows) {
  const hash = createHash("sha256");
  for (const row of [...rows].sort((a, b) => a.slot < b.slot ? -1 : a.slot > b.slot ? 1 : 0)) {
    const keys = Object.keys(row).sort();
    hash.update(JSON.stringify(row, keys) + "\n");
  }
  return hash.digest("hex");
}
