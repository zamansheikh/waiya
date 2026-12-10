// node parity/upstream-run.mjs <clip.wav | evidence.json> <out.json> [--passage S:A-B] [--chunk 1600]
//
// Upstream's side of the parity check: runs a recitation through @tilawa/core 2.2.0 (Node, onnxruntime-node 1.30.0,
// one thread, the lite model in ../models/lite) exactly as an app would, and writes everything it said:
//   evidence   the listener's output, chunk by chunk (recordEvidence)
//   returned   events returned by pushAudio/end, in order
//   subscribed events sent to subscribers, in order
//   mistakes   session.mistakes() after end
// Given an evidence JSON (a previous run's output) instead of a WAV, it replays that evidence through the engine with
// pushEvidence/endEvidence, which tests the engine without the listener. Compare with crates/tilawa-cli's output using
// parity/compare.mjs.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { createTilawa, readWav } from "@tilawa/core/node";

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const [input, out] = args;
const flag = (name, def) => (args.includes(name) ? args[args.indexOf(name) + 1] : def);
const passageArg = flag("--passage", null);
const chunk = Number(flag("--chunk", "1600"));
const passage = passageArg
  ? (([s, r]) => ({ surah: +s, fromAyah: +r.split("-")[0], toAyah: +(r.split("-")[1] ?? r) }))(passageArg.split(":"))
  : null;

const tilawa = await createTilawa({ modelDir: join(here, "../models/lite"), threads: 1, recordEvidence: true });
const session = passage ? tilawa.startMemorization(passage) : tilawa.startFreeRecitation();
const subscribed = [];
session.subscribe((e) => subscribed.push(e));
const returned = [];
if (input.endsWith(".json")) {
  for (const e of JSON.parse(readFileSync(input, "utf8")).evidence) returned.push(...session.pushEvidence(e));
  returned.push(...session.endEvidence());
} else {
  const { samples, sampleRate } = await readWav(input);
  const pending = [];
  for (let i = 0; i < samples.length; i += chunk) pending.push(session.pushAudio(samples.subarray(i, i + chunk), sampleRate));
  pending.push(session.end());
  for (const r of await Promise.all(pending)) returned.push(...r);
}
const strip = (e) => (e.type === "capabilities" ? { ...e, sdkVersion: undefined, modelSha256: undefined } : e);
writeFileSync(out, JSON.stringify({ passage, evidence: session.evidence(), returned, subscribed: subscribed.map(strip), mistakes: session.mistakes() }));
const confirmed = subscribed.filter((e) => e.type === "checker" && e.state === "confirmed");
const positions = subscribed.filter((e) => e.type === "position");
const last = positions.at(-1);
console.log(
  `${input}: ${session.evidence().length} evidence chunks, ${positions.length} positions (last ${last?.state} at ${JSON.stringify(last?.observed?.[0]?.word)}), ` +
    `${confirmed.length} confirmed mistakes: ${confirmed.map((e) => `${e.errorClass}@${e.location.surah}:${e.location.ayah}:${e.location.word}`).join(", ")}`,
);
await tilawa.dispose();
