// node parity/infer.mjs <model dir> <calls> <out.json>
// Streams the same deterministic input as `tilawa bench` (crates/tilawa-engine/src/bench.rs) through onnxruntime-node
// on one thread, carrying the states as upstream's listener does, and writes the first calls' log_probs and the last
// call's checksum. Compare with `tilawa bench ... --dump`: parity/compare.mjs.
import { readFileSync, writeFileSync } from "node:fs";
import * as ort from "onnxruntime-node";

const [dir, callsArg, out] = process.argv.slice(2);
const calls = Number(callsArg);
const m = JSON.parse(readFileSync(`${dir}/manifest.json`, "utf8"));
const session = await ort.InferenceSession.create(`${dir}/${m.file}`, {
  intraOpNumThreads: 1,
  graphOptimizationLevel: "all",
});

let seed = 1;
const next = () => {
  seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
  return Math.fround((seed / 4294967296) * 20 - 15);
};

let states = Object.fromEntries(
  m.states.map((s) => {
    const n = s.shape.reduce((a, b) => a * b, 1);
    return [s.name, new ort.Tensor(s.dtype, s.dtype === "int64" ? new BigInt64Array(n) : new Float32Array(n), s.shape)];
  }),
);
const logProbs = [];
let lastChecksum = 0;
for (let i = 0; i < calls; i++) {
  const x = new Float32Array(m.window * m.fbank.mels);
  for (let j = 0; j < x.length; j++) x[j] = next();
  const res = await session.run({ x: new ort.Tensor("float32", x, [1, m.window, m.fbank.mels]), ...states });
  states = Object.fromEntries(m.states.map((s) => [s.name, res[`new_${s.name}`]]));
  if (i < 3) logProbs.push(Array.from(res.log_probs.data));
  if (i + 1 === calls) {
    // Every float output of the last call, the new states included (they are among the outputs).
    for (const t of Object.values(res)) if (t.type === "float32") for (const v of t.data) lastChecksum += v;
  }
}
writeFileSync(out, JSON.stringify({ calls, logProbs, lastChecksum }));
console.log(`wrote ${out}`);
