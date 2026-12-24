// macOS, synthetic speech only. No audio device, provider or model download.
// node scripts/bench-offline-voice.mjs [--fixtures-only /absolute/empty/folder]
import { spawnSync } from "node:child_process";
import {
  existsSync, lstatSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { isAbsolute, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const benchmark = "session::handsfree::tests::offline_voice_benchmark";
const phrases = {
  notes: "Create a document titled Meeting notes with text Review the July metrics.",
  pages: "open a new doc in pages",
  "long-pages": "open a new document in pages",
  french: "Bonjour, pouvez-vous ouvrir un nouveau document et préparer le compte rendu de notre réunion ?",
  chinese: "你好，请打开一个新的文档，帮我整理今天的会议记录。",
  stop: "Stop.",
  wider: "Make it wider.",
  replace: "Replace Draft with Final in my presentation.",
};
const rate = 16_000;
const frameBytes = 320 * 2;
const leadBytes = 300 * rate * 2 / 1000;
const tailBytes = 800 * rate * 2 / 1000;

// Do not pass provider settings, API credentials or capture options to subprocesses.
const env = {};
for (const name of [
  "PATH", "HOME", "USER", "TMPDIR", "LANG", "LC_ALL", "SDKROOT", "DEVELOPER_DIR",
  "MACOSX_DEPLOYMENT_TARGET", "RUSTUP_HOME", "CARGO_HOME", "CARGO_TARGET_DIR",
]) {
  if (process.env[name]) env[name] = process.env[name];
}

function synthesize(tool, args) {
  const result = spawnSync(tool, args, { env, stdio: "ignore", timeout: 30_000 });
  if (result.status !== 0)
    throw Error("Speech synthesis failed. Check that the macOS Samantha voice is installed.");
}

// AudioToolbox may put a FLLR or metadata chunk ahead of the samples.
function extractPcm(wave) {
  const tag = i => wave.toString("ascii", i, i + 4);
  if (tag(0) !== "RIFF" || tag(8) !== "WAVE") throw Error("Expected a WAVE container.");
  let format;
  let pcm;
  for (let i = 12; i + 8 <= wave.length;) {
    const size = wave.readUInt32LE(i + 4);
    const end = i + 8 + size;
    if (end > wave.length) throw Error("Truncated synthetic audio.");
    if (tag(i) === "fmt ") format = wave.subarray(i + 8, end);
    if (tag(i) === "data") pcm = wave.subarray(i + 8, end);
    i = end + (size & 1);
  }
  if (!format || format.length < 16 || format.readUInt16LE(0) !== 1 ||
      format.readUInt16LE(2) !== 1 || format.readUInt32LE(4) !== rate ||
      format.readUInt16LE(12) !== 2 || format.readUInt16LE(14) !== 16 ||
      !pcm?.length || pcm.length % 2 || !pcm.some(Boolean))
    throw Error("Expected nonempty mono 16 kHz signed PCM16LE.");
  // Round the speech region up to complete 20 ms frames without dropping a sample.
  const aligned = Math.ceil(pcm.length / frameBytes) * frameBytes;
  const padded = Buffer.alloc(leadBytes + aligned + tailBytes);
  pcm.copy(padded, leadBytes);
  return padded;
}

function generate(directory) {
  const scratch = mkdtempSync(join(directory, ".synthesis-"));
  const freefallMode = process.argv.includes("--freefall-audio");
  try {
    if (freefallMode) {
      const aiff = join(scratch, "pause-jev.aiff");
      const wave = join(scratch, "pause-jev.wav");
      synthesize("/usr/bin/say", [
        "-v",
        "Samantha",
        "-r",
        "170",
        "-o",
        aiff,
        "Search for Jev. [[slnc 800]] Then open the second result.",
      ]);
      synthesize("/usr/bin/afconvert", ["-f", "WAVE", "-d", "LEI16@16000", "-c", "1", aiff, wave]);
      writeFileSync(join(directory, "pause-jev.pcm"), extractPcm(readFileSync(wave)), {
        flag: "wx",
        mode: 0o600,
      });

      const ffRoot = resolve(root, "../freefall/tests/fixtures");
      const wavMap = [
        ["ff-search", join(ffRoot, "voice-bench/search.wav")],
        ["ff-answer", join(ffRoot, "voice-bench/answer.wav")],
        ["ff-click", join(ffRoot, "voice-bench/click.wav")],
        ["ff-find", join(ffRoot, "voice-bench/find.wav")],
        ["ff-scroll", join(ffRoot, "voice-bench/scroll.wav")],
        ["ff-pause", join(ffRoot, "voice-bench/pause.wav")],
        ["ff-trailing", join(ffRoot, "voice-bench/trailing.wav")],
        ["ff-en-fast", join(ffRoot, "voice/en_fast.wav")],
        ["ff-fr-open-type", join(ffRoot, "voice/fr_open_type.wav")],
        ["ff-ar-open-type", join(ffRoot, "voice/ar_open_type.wav")],
        ["ff-cough", join(ffRoot, "voice/cough.wav")],
        ["ff-silence", join(ffRoot, "voice/silence.wav")],
      ];
      let imported = 0;
      for (const [tag, srcWav] of wavMap) {
        if (!existsSync(srcWav)) continue;
        const conv = join(scratch, tag + ".wav");
        synthesize("/usr/bin/afconvert", ["-f", "WAVE", "-d", "LEI16@16000", "-c", "1", srcWav, conv]);
        const raw = readFileSync(conv);
        try {
          writeFileSync(join(directory, tag + ".pcm"), extractPcm(raw), { flag: "wx", mode: 0o600 });
        } catch {
          // Pure digital silence WAVs (all-zero samples) are rejected by extractPcm's
          // non-zero speech guard; write a zeroed 16 kHz buffer for silence testing.
          writeFileSync(join(directory, tag + ".pcm"), Buffer.alloc(rate * 2), { flag: "wx", mode: 0o600 });
        }
        imported++;
      }
      console.log(`Prepared mid-sentence pause fixture + ${imported} Freefall WAV fixtures.`);
      return;
    }
    const samples = Object.entries(phrases).filter(([key])=>
      process.argv.includes("--multilingual") || !["french","chinese"].includes(key)).map(([name, phrase]) => {
      const aiff = join(scratch, name + ".aiff");
      const wave = join(scratch, name + ".wav");
      synthesize("/usr/bin/say", ["-v", ({french:"Thomas",chinese:"Tingting"})[name] ?? "Samantha", "-r", "170", "-o", aiff, phrase]);
      synthesize("/usr/bin/afconvert", ["-f", "WAVE", "-d", "LEI16@16000", "-c", "1", aiff, wave]);
      return [name, extractPcm(readFileSync(wave))];
    });
    for (const [name, pcm] of samples)
      writeFileSync(join(directory, name + ".pcm"), pcm, { flag: "wx", mode: 0o600 });
    console.log("Generated " + samples.length + " synthetic speech fixtures at 170 words per minute.");
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

function run(directory, vocabulary) {
  const multilingual = process.argv.includes("--multilingual");
  const freefallAudio = process.argv.includes("--freefall-audio");
  const test = freefallAudio
    ? "whisper::freefall_audio_and_pause_trial"
    : multilingual
      ? "whisper::language_trial"
      : vocabulary
        ? "whisper::tests::vocabulary_trial"
        : benchmark;
  const manifest = (multilingual || vocabulary || freefallAudio) ? "apps/desktop/src-tauri/asr/Cargo.toml" : "apps/desktop/src-tauri/Cargo.toml";
  const model = resolve(process.env.SKY_WHISPER_MODEL_PATH || join(root, "models/ggml-base.bin"));
  const result = spawnSync("cargo", [
    "test", "--locked", "--manifest-path", manifest,
    "--", "--ignored", "--exact", test, "--nocapture",
  ], {
    cwd: root,
    env: {
      ...env,
      CARGO_NET_OFFLINE: "true",
      SKY_VOICE_FIXTURES_DIR: directory,
      SKY_WHISPER_MODEL_PATH: model,
    },
    stdio: ["ignore", "pipe", "inherit"],
    encoding: "utf8",
  });
  if (result.stdout) process.stdout.write(result.stdout);
  if (result.status !== 0) throw Error("Offline benchmark failed. Check local dependencies and Whisper Base.");
  if (!result.stdout.includes(test) || !result.stdout.includes("test result: ok. 1 passed"))
    throw Error("The offline benchmark did not run.");
}

function main(args) {
  if (process.platform !== "darwin") throw Error("Fixture synthesis requires macOS.");
  const vocabulary = args.length === 1 && args[0] === "--vocabulary";
  const freefallAudio = args.length === 1 && args[0] === "--freefall-audio";
  if (args.length && !vocabulary && !freefallAudio && args[0] !== "--multilingual") {
    if (args.length !== 2 || args[0] !== "--fixtures-only" || !isAbsolute(args[1]))
      throw Error("Use --fixtures-only with an absolute path to an empty directory.");
    const directory = resolve(args[1]);
    const info = lstatSync(directory, { throwIfNoEntry: false });
    if (!info) mkdirSync(directory, { mode: 0o700 });
    else if (!info.isDirectory() || readdirSync(directory).length)
      throw Error("The fixture directory must be empty and cannot be a symbolic link.");
    generate(directory);
    return;
  }
  const directory = mkdtempSync(join(tmpdir(), "skydive-speech-"));
  try {
    generate(directory);
    run(directory, vocabulary);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
}

try {
  main(process.argv.slice(2));
} catch (error) {
  console.error(error.code ? "Offline voice benchmark failed (" + error.code + ")." : error.message);
  process.exitCode = 1;
}
