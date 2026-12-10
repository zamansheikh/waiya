// node crates/tilawa-engine/tests/fixtures/checker-gen.mjs [out.json]
// Synthetic recitations with mistakes, driven through upstream's compiled tracker and checker exactly as
// runtime/session.ts does (see parity/steps.mjs), recording every cell's tracker and checker events, so the Rust checker
// can be fed upstream's tracker output and compared event by event (tests/checker_synthetic.rs).
// The evidence generator is a plain-JS copy of upstream's test/fixtures/synthetic.ts (`syntheticFixture`,
// `withPosteriors`). Needs `npm install` in parity/ (TILAWA_PARITY_DIR overrides where it is).
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const parity = process.env.TILAWA_PARITY_DIR ?? "/Users/zamansheikh/Documents/silifton/waiya/parity";
const dist = join(parity, "node_modules/@tilawa/core/dist");
const { createTracker, createChecker, trackerInput, TRACKER_ACQUIRE_MS, loadReferenceIndex } = await import(join(dist, "engine/index.js"));
const phrases = JSON.parse(readFileSync(join(dist, "engine/phrases-v1.json"), "utf8"));
const index = loadReferenceIndex(JSON.parse(readFileSync(join(parity, "node_modules/@tilawa/core/assets/ref-v3.json"), "utf8")));
const out = process.argv[2] ?? join(here, "checker.json");

const w = (surah, ayah, word) => ({ surah, ayah, word });
const find = (r) => {
  const x = index.words.find((q) => q.surah === r.surah && q.ayah === r.ayah && q.word === r.word);
  if (!x) throw new Error(`unknown word ${r.surah}:${r.ayah}:${r.word}`);
  return x;
};
const lastWord = (surah, ayah) => index.words.filter((x) => x.surah === surah && x.ayah === ayah && x.end > x.start).at(-1);
const text = (r) => index.phonemes.slice(find(r).start, find(r).end);

// --- upstream test/fixtures/synthetic.ts, in JavaScript -------------------------------------------------------
function seededTokens(tokens, length, seed) {
  let s = seed >>> 0 || 1;
  let o = "";
  for (let i = 0; i < length; i++) {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0;
    o += tokens[s % tokens.length];
  }
  return o;
}
function syntheticEvidence({ from, to, edits = [], chunkSize }) {
  const ref = index.phonemes.slice(find(from).start, find(to).end);
  const tokens = [...index.tokens].join("");
  const before = Array.from({ length: ref.length + 1 }, () => "");
  const replaced = [...ref];
  const gapBefore = new Array(ref.length + 1).fill(0);
  for (const e of edits) {
    switch (e.kind) {
      case "sub": replaced[e.at] = e.to; break;
      case "del": for (let k = e.at; k < e.at + e.count; k++) replaced[k] = null; break;
      case "ins": before[e.at] += e.text; break;
      case "repeat": before[e.to] += ref.slice(e.from, e.to); break;
      case "noise": before[e.at] += seededTokens(tokens, e.length, e.seed); break;
      case "gap": gapBefore[e.at] += e.frames; break;
    }
  }
  const phonemes = [];
  let frame = 0;
  const emit = (p) => { phonemes.push({ p, start: frame, end: frame + 1, conf: 0.99 }); frame += 3; };
  for (let i = 0; i <= ref.length; i++) {
    frame += gapBefore[i];
    for (const p of before[i]) emit(p);
    if (i < ref.length && replaced[i] !== null) for (const p of replaced[i]) emit(p);
  }
  return { phonemes, chunkSize: chunkSize ?? phonemes.length };
}
function chunked(phonemes, size, posterior) {
  const evidence = [];
  for (let i = 0; i < phonemes.length; i += size) {
    const cell = { inventory: index.inventoryId, frameMs: 20, phonemes: phonemes.slice(i, i + size) };
    evidence.push(posterior ? withPosteriors(cell, (j) => posterior(i + j)) : cell);
  }
  return evidence;
}
function withPosteriors(evidence, override = () => undefined, k = 5) {
  const ids = [...index.tokens];
  const id = (t) => ids.indexOf(t) + 1;
  const startFrame = evidence.phonemes[0]?.start ?? 0;
  const nFrames = (evidence.phonemes.at(-1)?.end ?? startFrame) + 2 - startFrame;
  const rows = Array.from({ length: nFrames }, () => [[0, 0.95]]);
  evidence.phonemes.forEach((ph, j) => {
    const dist = override(j) ?? [[ph.p, 0.9], ["", 0.05]];
    for (let f = ph.start; f <= ph.end; f++) rows[f - startFrame] = dist.map(([t, p]) => [t ? id(t) : 0, p]);
  });
  const flatIds = [];
  const flatProbs = [];
  for (const row of rows) {
    const sorted = [...row].sort((a, b) => b[1] - a[1]);
    for (let t = 1; sorted.length < k; t++) if (!sorted.some(([i]) => i === t)) sorted.push([t, 0]);
    for (const [i, p] of sorted.slice(0, k)) { flatIds.push(i); flatProbs.push(p); }
  }
  return { ...evidence, posteriors: { k, startFrame, nFrames, ids: flatIds, probs: flatProbs } };
}

// --- scenarios ---------------------------------------------------------------------------------------------------
const swapMap = { "س": "ش", "ش": "س", "ف": "م", "م": "ف", "ك": "ق", "ق": "ك", "ب": "ت", "ت": "ب", "د": "ذ", "ذ": "د", "ر": "ز", "ز": "ر" };
/** The same word with its consonants changed where the map knows them (and the first one forced if none changed). */
const wrongText = (t) => {
  let s = [...t].map((c) => swapMap[c] ?? c).join("");
  if (s === t) s = "ك" + t.slice(1);
  return s;
};

/** Scenario: `passage` null is free recitation; otherwise {surah, fromAyah, toAyah}. */
const scenarios = [];
const add = (name, spec) => scenarios.push({ name, ...spec });

const FROM_FATIHA = w(1, 1, 1), TO_FATIHA = lastWord(1, 7);
const fatiha = { from: FROM_FATIHA, to: TO_FATIHA, passage: { surah: 1, fromAyah: 1, toAyah: 7 } };
const atF = (r) => find(r).start - find(FROM_FATIHA).start;
const lenOf = (r) => text(r).length;

// Fatiha: one wrong word, then an omitted word, an added word, in memorization and in free mode.
add("fatiha-wrong-word-mem", { ...fatiha, edits: (at) => [{ kind: "del", at: at(w(1, 2, 3)), count: lenOf(w(1, 2, 3)) }, { kind: "ins", at: at(w(1, 2, 3)), text: wrongText(text(w(1, 2, 3))) }], chunk: 4 });
add("fatiha-wrong-word-free", { ...fatiha, passage: null, edits: (at) => [{ kind: "del", at: at(w(1, 2, 3)), count: lenOf(w(1, 2, 3)) }, { kind: "ins", at: at(w(1, 2, 3)), text: wrongText(text(w(1, 2, 3))) }], chunk: 4 });
add("fatiha-omitted-word-mem", { ...fatiha, edits: (at) => [{ kind: "del", at: at(w(1, 5, 1)), count: lenOf(w(1, 5, 1)) }], chunk: 4 });
add("fatiha-omitted-word-free", { ...fatiha, passage: null, edits: (at) => [{ kind: "del", at: at(w(1, 5, 1)), count: lenOf(w(1, 5, 1)) }], chunk: 4 });
add("fatiha-added-word-mem", { ...fatiha, edits: (at) => [{ kind: "ins", at: at(w(1, 6, 2)), text: text(w(1, 1, 2)) + " ".trim() }], chunk: 4 });
add("fatiha-added-word-free", { ...fatiha, passage: null, edits: (at) => [{ kind: "ins", at: at(w(1, 6, 2)), text: text(w(1, 1, 2)) }], chunk: 4 });
add("fatiha-skipped-ayah-mem", { ...fatiha, edits: (at) => [{ kind: "del", at: at(w(1, 4, 1)), count: at(w(1, 5, 1)) - at(w(1, 4, 1)) }], chunk: 5 });
add("fatiha-skipped-ayah-free", { ...fatiha, passage: null, edits: (at) => [{ kind: "del", at: at(w(1, 4, 1)), count: at(w(1, 5, 1)) - at(w(1, 4, 1)) }], chunk: 5 });
add("fatiha-self-correction-mem", { ...fatiha, edits: (at) => [{ kind: "ins", at: at(w(1, 3, 2)), text: wrongText(text(w(1, 3, 2))) }], chunk: 2 });
add("fatiha-wrong-word-next-word-policy", { ...fatiha, policy: { confirm: { after: "next-word" } }, edits: (at) => [{ kind: "del", at: at(w(1, 2, 3)), count: lenOf(w(1, 2, 3)) }, { kind: "ins", at: at(w(1, 2, 3)), text: wrongText(text(w(1, 2, 3))) }], chunk: 3 });
add("fatiha-wrong-word-delay-1500", { ...fatiha, policy: { confirm: { after: "delay", ms: 1500 } }, edits: (at) => [{ kind: "del", at: at(w(1, 6, 2)), count: lenOf(w(1, 6, 2)) }, { kind: "ins", at: at(w(1, 6, 2)), text: wrongText(text(w(1, 6, 2))) }], chunk: 3 });
add("fatiha-omitted-next-word-policy", { ...fatiha, policy: { confirm: { after: "next-word" } }, edits: (at) => [{ kind: "del", at: at(w(1, 6, 1)), count: lenOf(w(1, 6, 1)) }], chunk: 3 });
add("fatiha-wrong-word-low-confidence-mem", { ...fatiha, lowConf: (at) => [at(w(1, 2, 3)) + 1, at(w(1, 2, 3)) + 1 + lenOf(w(1, 2, 3))], edits: (at) => [{ kind: "del", at: at(w(1, 2, 3)), count: lenOf(w(1, 2, 3)) }, { kind: "ins", at: at(w(1, 2, 3)), text: wrongText(text(w(1, 2, 3))) }], chunk: 4 });
// With posteriors: the support path (`supported`/`clears`). The default distribution favours the decoded phoneme.
add("fatiha-wrong-word-posteriors-mem", { ...fatiha, posteriors: true, edits: (at) => [{ kind: "del", at: at(w(1, 2, 3)), count: lenOf(w(1, 2, 3)) }, { kind: "ins", at: at(w(1, 2, 3)), text: wrongText(text(w(1, 2, 3))) }], chunk: 4 });
add("fatiha-omitted-posteriors-mem", { ...fatiha, posteriors: true, edits: (at) => [{ kind: "del", at: at(w(1, 5, 1)), count: lenOf(w(1, 5, 1)) }], chunk: 4 });
add("fatiha-added-posteriors-free", { ...fatiha, passage: null, posteriors: true, edits: (at) => [{ kind: "ins", at: at(w(1, 6, 2)), text: text(w(1, 1, 2)) }], chunk: 4 });
add("fatiha-skipped-ayah-posteriors-mem", { ...fatiha, posteriors: true, edits: (at) => [{ kind: "del", at: at(w(1, 4, 1)), count: at(w(1, 5, 1)) - at(w(1, 4, 1)) }], chunk: 5 });
// Posteriors that side with the written word: the decode is not supported, so the error ends uncertain.
add("fatiha-wrong-word-unsupported-posteriors-mem", {
  ...fatiha, posteriors: (at) => {
    const from = at(w(1, 2, 3));
    const to = from + lenOf(w(1, 2, 3));
    return (j) => (j >= from && j < to ? [["", 0.8], ["ا", 0.05]] : undefined);
  },
  edits: (at) => [{ kind: "del", at: at(w(1, 2, 3)), count: lenOf(w(1, 2, 3)) }, { kind: "ins", at: at(w(1, 2, 3)), text: wrongText(text(w(1, 2, 3))) }], chunk: 4,
});

// Other surahs.
const ik = { from: w(112, 1, 1), to: lastWord(112, 4), passage: { surah: 112, fromAyah: 1, toAyah: 4 } };
const atI = (r) => find(r).start - find(ik.from).start;
void atI;
add("ikhlas-wrong-word-mem", { ...ik, edits: (at) => [{ kind: "del", at: at(w(112, 1, 1)), count: lenOf(w(112, 1, 1)) }, { kind: "ins", at: at(w(112, 1, 1)), text: wrongText(text(w(112, 1, 1))) }], chunk: 3 });
add("ikhlas-omitted-ayah-free", { ...ik, passage: null, edits: (at) => [{ kind: "del", at: at(w(112, 3, 1)), count: at(w(112, 4, 1)) - at(w(112, 3, 1)) }], chunk: 3 });
const mulk = { from: w(67, 1, 1), to: lastWord(67, 5), passage: { surah: 67, fromAyah: 1, toAyah: 5 } };
add("mulk-omitted-word-posteriors-mem", { ...mulk, posteriors: true, edits: (at) => [{ kind: "del", at: at(w(67, 2, 3)), count: lenOf(w(67, 2, 3)) }], chunk: 6 });
add("mulk-skipped-ayah-mem", { ...mulk, edits: (at) => [{ kind: "del", at: at(w(67, 3, 1)), count: at(w(67, 4, 1)) - at(w(67, 3, 1)) }], chunk: 6 });
add("mulk-added-word-mem", { ...mulk, edits: (at) => [{ kind: "ins", at: at(w(67, 4, 2)), text: text(w(67, 1, 3)) + text(w(67, 1, 2)) }], chunk: 6 });
const kursi = { from: w(2, 255, 1), to: lastWord(2, 257), passage: { surah: 2, fromAyah: 255, toAyah: 257 } };
add("kursi-wrong-word-mem", { ...kursi, edits: (at) => [{ kind: "del", at: at(w(2, 255, 23)), count: lenOf(w(2, 255, 23)) }, { kind: "ins", at: at(w(2, 255, 23)), text: wrongText(text(w(2, 255, 23))) }], chunk: 5 });
add("kursi-skipped-ayah-mem", { ...kursi, edits: (at) => [{ kind: "del", at: at(w(2, 256, 1)), count: at(w(2, 257, 1)) - at(w(2, 256, 1)) }], chunk: 8 });
add("kursi-self-correction-posteriors-mem", { ...kursi, posteriors: true, edits: (at) => [{ kind: "ins", at: at(w(2, 255, 23)), text: wrongText(text(w(2, 255, 23))) }], chunk: 2 });
const yasin = { from: w(36, 1, 1), to: lastWord(36, 12), passage: { surah: 36, fromAyah: 1, toAyah: 12 } };
add("yasin-wrong-and-omitted-free", { ...yasin, passage: null, edits: (at) => [{ kind: "del", at: at(w(36, 6, 3)), count: lenOf(w(36, 6, 3)) }, { kind: "del", at: at(w(36, 9, 2)), count: lenOf(w(36, 9, 2)) }, { kind: "ins", at: at(w(36, 9, 2)), text: wrongText(text(w(36, 9, 2))) }], chunk: 7 });
// Ar-Rahman's refrain: the same ayah recurs, so a skipped copy is judged against its neighbours (ledger, copy text).
const rahman = { from: w(55, 12, 1), to: lastWord(55, 18), passage: { surah: 55, fromAyah: 12, toAyah: 18 } };
add("rahman-skipped-refrain-mem", { ...rahman, edits: (at) => [{ kind: "del", at: at(w(55, 15, 1)), count: at(w(55, 16, 1)) - at(w(55, 15, 1)) }], chunk: 6 });
add("rahman-skipped-ayah-free", { ...rahman, passage: null, edits: (at) => [{ kind: "del", at: at(w(55, 14, 1)), count: at(w(55, 15, 1)) - at(w(55, 14, 1)) }], chunk: 6 });
add("fatiha-twice-omitted-first-pass-mem", { ...fatiha, edits: (at) => [{ kind: "del", at: at(w(1, 3, 1)), count: lenOf(w(1, 3, 1)) }, { kind: "repeat", from: 0, to: atF(w(1, 7, 9)) + lenOf(w(1, 7, 9)) }], chunk: 6 });
// Pronunciation mode: a changed vowel and consonant inside words that are otherwise read right.
add("fatiha-pronunciation-mode-mem", { ...fatiha, mode: "pronunciation", posteriors: true, edits: (at) => [{ kind: "sub", at: at(w(1, 2, 2)) + 1, to: "u" }, { kind: "sub", at: at(w(1, 3, 1)) + 2, to: "ث" }, { kind: "sub", at: at(w(1, 6, 1)) + 1, to: "ص" }], chunk: 6 });
add("fatiha-pronunciation-mode-free", { ...fatiha, passage: null, mode: "pronunciation", posteriors: true, edits: (at) => [{ kind: "sub", at: at(w(1, 2, 2)) + 1, to: "u" }, { kind: "sub", at: at(w(1, 5, 2)) + 2, to: "ث" }], chunk: 6 });
// A repeat (said twice) and a long pause inside a passage.
add("fatiha-repeat-and-pause-mem", { ...fatiha, edits: (at) => [{ kind: "repeat", from: at(w(1, 3, 1)), to: at(w(1, 4, 1)) }, { kind: "gap", at: at(w(1, 6, 1)), frames: 60 }], chunk: 4 });

const declare = (p) => {
  const words = (ayah) => index.words.filter((x) => x.surah === p.surah && x.ayah === ayah && x.end > x.start);
  const first = words(p.fromAyah)[0];
  const last = words(p.toAyah).at(-1);
  const ref = (x) => ({ surah: x.surah, ayah: x.ayah, word: x.word });
  return { from: ref(first), to: ref(last) };
};

const result = [];
for (const s of scenarios) {
  const at = (r) => find(r).start - find(s.from).start;
  const edits = s.edits(at);
  const { phonemes } = syntheticEvidence({ from: s.from, to: s.to, edits });
  if (s.lowConf) {
    const [a, b] = s.lowConf(at);
    for (let i = a; i < b && i < phonemes.length; i++) phonemes[i].conf = 0.3;
  }
  const posterior = s.posteriors ? (typeof s.posteriors === "function" ? s.posteriors(at) : () => undefined) : null;
  const evidence = chunked(phonemes, s.chunk, posterior);
  const declared = s.passage ? declare(s.passage) : null;
  const mode = declared ? "memorization" : "free";
  const tracker = createTracker(index, { mode, phrases, acquireMs: TRACKER_ACQUIRE_MS, refinements: undefined, ...(declared && { passage: declared }) });
  const policy = { countResolved: false, confirm: s.policy?.confirm, minConfidence: undefined, refinements: undefined };
  const checker = createChecker(index, { phrases, policy, ...(s.mode && { mode: s.mode }), ...(declared && { passage: declared }) });
  const steps = evidence.map((e) => {
    const t = tracker.push(trackerInput(e));
    return { tracker: t, checker: checker.push(e, t) };
  });
  const endT = tracker.end();
  const end = { tracker: endT, checker: checker.end(endT) };
  const checkerEvents = [...steps.flatMap((x) => x.checker), ...end.checker];
  const states = {};
  for (const e of checkerEvents) states[`${e.errorClass}:${e.state}`] = (states[`${e.errorClass}:${e.state}`] ?? 0) + 1;
  console.log(`${s.name}: ${evidence.length} cells, ${checkerEvents.length} checker events`, JSON.stringify(states));
  result.push({ name: s.name, declared, policy: s.policy ?? null, mode: s.mode ?? null, evidence, steps, end, mistakes: checker.mistakes() });
}
writeFileSync(out, JSON.stringify(result));
console.log(`wrote ${out}`);
