// node crates/tilawa-engine/tests/fixtures/runtime-gen.mjs
// Writes runtime.json: what upstream's compiled runtime (@tilawa/core 2.2.0) computes on one second of real recitation
// (parity/clips/fatiha-alafasy.wav from 2 s) and on a synthetic 44.1 kHz signal, for tests/runtime_parity.rs.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
const here = dirname(fileURLToPath(import.meta.url));
const root = join(here, "../../../..");
const dist = join(root, "parity/node_modules/@tilawa/core/dist/runtime");
const { Fbank } = await import(join(dist, "fbank.js"));
const { Resampler, Vad } = await import(join(dist, "audio.js"));
const { SnrEstimator } = await import(join(dist, "snr.js"));
const { decodeWav } = await import(join(dist, "wav.js"));

const wav = decodeWav(new Uint8Array(readFileSync(join(root, "parity/clips/fatiha-alafasy.wav"))));
const speech = wav.samples.slice(32000, 48000);
const chunks = [1600, 777, 3000, 1, 4096, 160, 6366];
const split = (xs) => { const out = []; let i = 0, c = 0; while (i < xs.length) { const n = chunks[c++ % chunks.length]; out.push(xs.subarray(i, i + n)); i += n; } return out; };

const fbank = new Fbank();
const frames = split(speech).flatMap((c) => fbank.push(c)).map((f) => Array.from(f));
const snr = new SnrEstimator();
const snrs = frames.map((f) => snr.push(Float32Array.from(f)));

let seed = 7;
const lcg = () => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296) * 2 - 1;
const synth = Float32Array.from({ length: 11025 }, (_, i) => 0.3 * Math.sin((2 * Math.PI * 220 * i) / 44100) + 0.1 * Math.sin((2 * Math.PI * 5000 * i) / 44100) + 0.05 * lcg());
const down = new Resampler(44100, 16000);
const downOut = [...split(synth).flatMap((c) => Array.from(down.push(c))), ...down.flush()];
const up = new Resampler(8000, 16000);
const upIn = synth.subarray(0, 4000);
const upOut = [...split(upIn).flatMap((c) => Array.from(up.push(c))), ...up.flush()];
const vad = new Vad();
const vadOut = split(speech).map((c) => vad.push(c).length);

writeFileSync(join(here, "runtime.json"), JSON.stringify({
  speech: Array.from(speech), chunks, frames, snrs,
  synth: Array.from(synth), down: downOut, upIn: Array.from(upIn), up: upOut, vadLengths: vadOut,
  wavHead: { sampleRate: wav.sampleRate, length: wav.samples.length, first: Array.from(wav.samples.slice(32000, 32010)) },
}));
console.log(`frames ${frames.length}, down ${downOut.length}, up ${upOut.length}`);
