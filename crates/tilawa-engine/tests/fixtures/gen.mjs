// Generates the function-level parity fixtures for the foundation modules of the engine port
// (align, fuzzy, ctc, reference, noisy-channel, parallel-phrases, multihead, gap-decode, hypotheses and the tracker
// helpers) by calling upstream's compiled JavaScript (`@tilawa/core` 2.2.0) on many inputs.
//
//   node crates/tilawa-engine/tests/fixtures/gen.mjs
//
// Environment:
//   TILAWA_CORE_DIR    the installed @tilawa/core package (default: the main checkout's parity/node_modules)
//   TILAWA_GOLDEN_DIR  the recorded upstream runs (default: the main checkout's parity/golden)
//
// Non-finite numbers are written as the strings "Infinity", "-Infinity" and "NaN". The Rust tests (tests/parity_*.rs)
// read the files written here; the output is deterministic (fixed seeds).

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const HERE = path.dirname(fileURLToPath(import.meta.url));
const CORE = process.env.TILAWA_CORE_DIR ?? "/Users/zamansheikh/Documents/silifton/waiya/parity/node_modules/@tilawa/core";
const GOLDEN = process.env.TILAWA_GOLDEN_DIR ?? "/Users/zamansheikh/Documents/silifton/waiya/parity/golden";
const E = (m) => import(path.join(CORE, "dist/engine", m));

const { align } = await E("align.js");
const fuzzy = await E("fuzzy.js");
const { PosteriorFrames, ctcNll } = await E("ctc.js");
const reference = await E("reference.js");
const noisy = await E("noisy-channel.js");
const { LISTENER_CHANNEL } = await E("listener-channel.js");
const { parallelPaths, letterSkeleton } = await E("parallel-phrases.js");
const multihead = await E("multihead.js");
const gap = await E("gap-decode.js");
const { Hypotheses } = await E("hypotheses.js");
const tracker = await E("tracker.js");
const marks = await E("mushaf-marks.js");

const enc = (v) => JSON.stringify(v, (k, x) => (typeof x === "number" && !Number.isFinite(x) ? String(x) : x));
const write = (name, v) => {
  const s = enc(v);
  fs.writeFileSync(path.join(HERE, name), s);
  console.log(name, (s.length / 1024).toFixed(0) + " KB");
};

// Deterministic PRNG.
function mulberry32(a) {
  return () => {
    a |= 0; a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}
const rng = mulberry32(20261210);
const ri = (a, b) => a + Math.floor(rng() * (b - a + 1)); // inclusive
const pick = (xs) => xs[ri(0, xs.length - 1)];
const fnv = (s) => { let h = 0x811c9dc5; for (let i = 0; i < s.length; i++) { h ^= s.charCodeAt(i); h = Math.imul(h, 0x01000193) >>> 0; } return h >>> 0; };

// ---- the reference ---------------------------------------------------------------------------------------------
const asset = JSON.parse(fs.readFileSync(path.join(CORE, "assets/ref-v3.json"), "utf8"));
const index = reference.loadReferenceIndex(asset);
const P = index.phonemes;
const TOKENS = [...index.tokens].filter((t) => t !== "|");
const slice = (len) => { const o = ri(0, P.length - len - 1); return [o, P.slice(o, o + len)]; };
function mutate(s, rate, tokens = TOKENS) {
  let out = "";
  for (const c of s) {
    const r = rng();
    if (r < rate / 3) out += pick(tokens);
    else if (r < (2 * rate) / 3) continue;
    else if (r < rate) out += c + pick(tokens);
    else out += c;
  }
  return out;
}
// Runs of held sounds, to reach the lengthening costs.
function stretch(s, rate) {
  let out = "";
  for (const c of s) out += rng() < rate && "AIUاۦۥںنم۾".includes(c) ? c.repeat(ri(2, 4)) : c;
  return out;
}

// ---- goldens ---------------------------------------------------------------------------------------------------
const GOLDENS = ["fatiha-alafasy.free", "kursi-alafasy.free", "mulk1-5-skip3-husary.mem", "fatiha-skip4-alafasy.free"];
const golden = Object.fromEntries(GOLDENS.map((n) => [n, JSON.parse(fs.readFileSync(path.join(GOLDEN, n + ".json"), "utf8"))]));
const wordStart = (s, a, w) => index.words.find((x) => x.surah === s && x.ayah === a && x.word === w).start;
const SIZE = index.tokens.size; // 38
const tokenId = (c) => [...index.tokens].indexOf(c) + 1;

// ---- align -----------------------------------------------------------------------------------------------------
{
  const cases = [];
  const add = (ref, obs) => cases.push({ ref, obs, ops: align(ref, obs) });
  add("", ""); add("abc", ""); add("", "abc"); add("abc", "abc"); add("abc", "xyz"); add("aab", "ab"); add("ab", "aab");
  for (let i = 0; i < 110; i++) {
    const [, r] = slice(ri(1, 60));
    add(r, mutate(r, pick([0, 0.05, 0.15, 0.4])));
  }
  for (let i = 0; i < 30; i++) { const [, r] = slice(ri(1, 30)); const [, o] = slice(ri(1, 30)); add(r, o); }
  for (const g of Object.values(golden)) {
    const heard = g.evidence.flatMap((c) => c.phonemes.map((p) => p.p)).join("");
    for (let k = 0; k < 6; k++) { const a = ri(0, Math.max(0, heard.length - 40)); add(P.slice(ri(0, 400), ri(0, 400) + 60), heard.slice(a, a + ri(5, 40))); }
  }
  write("align.json", cases);
}

// ---- fuzzy -----------------------------------------------------------------------------------------------------
{
  const alphabet = [...new Set([...index.tokens, ..."aiuAIUءبتثجحخدذرزسشصضطظعغفقكلمنهويںۦۥَُِ۾|x"])];
  const subCosts = [];
  for (const a of alphabet) for (const b of alphabet) subCosts.push([a, b, fuzzy.subCost(a, b)]);

  const indel = [];
  for (let i = 0; i < 400; i++) {
    const [, base] = slice(ri(4, 40));
    const r = stretch(base, 0.3);
    const at = ri(0, r.length);
    const p = rng() < 0.5 && r.length ? r[Math.min(r.length - 1, ri(0, r.length))] : pick(alphabet);
    const end = rng() < 0.5 ? undefined : ri(0, r.length);
    const c = { ref: r, at, p, end, ins: end === undefined ? fuzzy.insertionCost(r, at, p) : fuzzy.insertionCost(r, at, p, end) };
    if (r.length) { c.delAt = ri(0, r.length - 1); c.del = fuzzy.deletionCost(r, c.delAt); }
    indel.push(c);
  }

  const collapse = [];
  for (let i = 0; i < 120; i++) {
    const [, r] = slice(ri(0, 50));
    const s = stretch(r, 0.4);
    collapse.push({ tokens: s, out: fuzzy.collapseHeld([...s]).join("") });
  }
  const held = alphabet.map((c) => [c, fuzzy.isHeld(c)]);
  const consonants = alphabet.map((c) => [c, fuzzy.CONSONANTS.has(c)]);

  const alignSub = [];
  const starts = new Set(index.words.map((w) => w.start));
  const pushAlign = (base, ref, lo, hi, obs, strictStart, conf) => {
    const rel = [...starts].filter((s) => s >= base && s <= base + ref.length).map((s) => s - base);
    const set = new Set(rel);
    const opts = {};
    if (strictStart) opts.strictStart = true;
    if (conf) opts.conf = conf;
    const r = fuzzy.alignSubstring(ref, lo, hi, obs, (o) => set.has(o), opts);
    alignSub.push({ ref, lo, hi, obs, starts: rel, strictStart: !!strictStart, conf: conf ?? null, result: r });
  };
  for (let i = 0; i < 80; i++) {
    const W = ri(40, 200);
    const [base, ref] = slice(W);
    const lo = ri(0, Math.min(20, W - 1)), hi = W - ri(0, 20);
    const a = ri(lo, Math.max(lo, hi - 5)), b = Math.min(hi, a + ri(4, 50));
    const obs = mutate(stretch(ref.slice(a, b), 0.2), pick([0, 0.08, 0.2, 0.5]));
    const strict = rng() < 0.4;
    const conf = rng() < 0.3 ? [...obs].map(() => Math.round(rng() * 1000) / 1000) : undefined;
    pushAlign(base, ref, lo, Math.max(lo, hi), obs, strict, conf);
  }
  // Edge cases: empty observation, empty window, no allowed start.
  { const [base, ref] = slice(50); pushAlign(base, ref, 5, 40, "", false); pushAlign(base, ref, 5, 5, "بت", false); pushAlign(base, ref, 3, 30, "ءبتثجح", true); }
  // Real evidence against the real passages.
  for (const [name, g] of Object.entries(golden)) {
    const heard = g.evidence.flatMap((c) => c.phonemes.filter((p) => p.p !== "|")).map((p) => p);
    const s = /kursi/.test(name) ? wordStart(2, 255, 1) : /mulk/.test(name) ? wordStart(67, 1, 1) : 0;
    const W = 500;
    const ref = P.slice(s, s + W);
    for (let k = 0; k < 8; k++) {
      const a = ri(0, Math.max(0, heard.length - 30)), n = ri(8, 40);
      const seg = heard.slice(a, a + n);
      pushAlign(s, ref, 0, W, seg.map((p) => p.p).join(""), rng() < 0.5, rng() < 0.5 ? seg.map((p) => p.conf) : undefined);
    }
  }

  const growing = [];
  for (let i = 0; i < 50; i++) {
    const W = ri(10, 120);
    const [, ref] = slice(W + 10);
    const lo = ri(1, 5), hi = lo + ri(3, W);
    const obs = mutate(stretch(ref.slice(lo, hi + 2), 0.2), pick([0, 0.1, 0.3]));
    const f = fuzzy.growingFit(ref, lo, hi);
    const costs = [f.cost()];
    for (const c of obs) { f.push(c); costs.push(f.cost()); }
    growing.push({ ref, lo, hi, obs, costs, heard: f.heard });
  }

  const bounds = [];
  for (let i = 0; i < 40; i++) {
    const W = ri(300, 1500);
    const [, ref] = slice(W);
    const L = ri(10, 60);
    const end = (s) => Math.min(ref.length, s + L);
    const cand = new Set();
    const n = ri(2, 40);
    while (cand.size < n) cand.add(ri(0, ref.length - 1));
    // Starts sorted by the reference text from each start to its end, as the tracker passes them.
    const sorted = [...cand].sort((a, b) => { const x = ref.slice(a, end(a)), y = ref.slice(b, end(b)); return x < y ? -1 : x > y ? 1 : 0; });
    const src = pick(sorted);
    const obs = mutate(stretch(ref.slice(src, src + ri(4, L)), 0.2), pick([0, 0.1, 0.3]));
    const bar = pick([20, 40, 80, 150, 400]);
    bounds.push({ ref, L, starts: sorted, obs, bar, result: fuzzy.fitBounds(ref, sorted, end, obs, bar) });
  }
  // Starts that share long prefixes: a repeated ayah opening.
  for (let i = 0; i < 10; i++) {
    const [, u] = slice(ri(6, 14));
    const ref = u + "ب" + u + "ت" + u + "ثج" + u;
    const L = ri(8, 30);
    const end = (s) => Math.min(ref.length, s + L);
    const st = [0, u.length + 1, 2 * u.length + 2, 3 * u.length + 4].sort((a, b) => { const x = ref.slice(a, end(a)), y = ref.slice(b, end(b)); return x < y ? -1 : x > y ? 1 : 0; });
    const obs = mutate(u, 0.15);
    const bar = pick([30, 60, 120]);
    bounds.push({ ref, L, starts: st, obs, bar, result: fuzzy.fitBounds(ref, st, end, obs, bar) });
  }
  write("fuzzy.json", { consts: { UNIT: fuzzy.UNIT, MID_WORD_START: fuzzy.MID_WORD_START }, subCosts, indel, collapse, held, consonants, alignSub, growing, bounds });
}

// ---- ctc -------------------------------------------------------------------------------------------------------
{
  const out = [];
  for (const name of ["fatiha-alafasy.free", "kursi-alafasy.free", "mulk1-5-skip3-husary.mem"]) {
    const g = golden[name];
    const pf = new PosteriorFrames(SIZE, tokenId("|"));
    for (const c of g.evidence) if (c.posteriors) pf.append(c.posteriors);
    const heard = g.evidence.flatMap((c) => c.phonemes).filter((p) => p.p !== "|");
    const first = pf.startFrame, last = pf.endFrame;
    const rows = [];
    for (let k = 0; k < 12; k++) { const f = ri(first, last - 1); rows.push({ frame: f, row: Array.from(pf.row(f)), lists: [...Array(SIZE + 1).keys()].filter((id) => pf.lists(f, id)) }); }
    const cases = [];
    const add = (labels, from, to, repeats, cut) => cases.push({ labels, from, to, repeats: repeats ?? null, cut: cut ?? null, nll: pf.nll(labels, from, to, repeats, cut) });
    for (let k = 0; k < 28; k++) {
      const a = ri(0, Math.max(0, heard.length - 12)), n = ri(1, 12);
      const seg = heard.slice(a, a + n);
      const labels = seg.map((p) => tokenId(p.p));
      const from = Math.max(first, seg[0].start - ri(0, 3)), to = Math.min(last, seg[seg.length - 1].end + 1 + ri(0, 4));
      add(labels, from, to);
      add(labels, from, to); // the cached chain
      if (k % 3 === 0) { const l2 = [...labels]; l2[ri(0, l2.length - 1)] = ri(1, SIZE); add(l2, from, to); }
      if (k % 4 === 0 && labels.length > 2) add(labels, from, to, [[0, labels.length - 1]]);
      if (k % 4 === 1 && labels.length > 3) add(labels, from, to, [[1, 2], [0, 1]]);
      if (k % 5 === 0 && to - from > 3) add(labels, from, to, undefined, [from + 1, from + 1 + ri(1, 2)]);
      if (k % 7 === 0 && to - from > 3) add(labels, from, to, [[0, 0]], [from, from + 1]);
    }
    add([], first, first + 5); add([5, 6], first + 3, first + 3); add([5, 6, 7, 8], first, first + 2);
    add(heard.slice(0, 25).map((p) => tokenId(p.p)), first, last); // a long window
    // Reference phonemes of the passage, as the checker scores them (held runs collapsed).
    {
      const s = /kursi/.test(name) ? wordStart(2, 255, 1) : /mulk/.test(name) ? wordStart(67, 1, 1) : 0;
      const labels = fuzzy.collapseHeld([...P.slice(s, s + 40)]).map(tokenId);
      add(labels, first, Math.min(last, first + 80));
    }
    // dropBefore, then the same questions again.
    const cut = first + Math.floor((last - first) / 3);
    pf.dropBefore(cut);
    const after = { startFrame: pf.startFrame, endFrame: pf.endFrame, cases: [] };
    for (let k = 0; k < 10; k++) {
      const a = ri(0, Math.max(0, heard.length - 8)), seg = heard.slice(a, a + ri(1, 8));
      const labels = seg.map((p) => tokenId(p.p));
      const from = Math.max(pf.startFrame, seg[0].start), to = Math.min(pf.endFrame, seg[seg.length - 1].end + 3);
      if (to > from) after.cases.push({ labels, from, to, nll: pf.nll(labels, from, to) });
    }
    out.push({ golden: name, size: SIZE, boundaryId: tokenId("|"), startFrame: first, endFrame: last, rows, cases, dropBefore: cut, after });
  }
  // ctcNll straight over dense rows.
  const dense = [];
  for (let k = 0; k < 20; k++) {
    const V = ri(3, 8), T = ri(2, 30);
    const rows = Array.from({ length: T }, () => { const w = Array.from({ length: V }, () => rng() + 0.01); const z = w.reduce((a, b) => a + b); return w.map((x) => Math.log(x / z)); });
    const L = ri(0, 6);
    const labels = Array.from({ length: L }, () => ri(1, V - 1));
    const from = ri(0, 2), to = T - ri(0, 2);
    dense.push({ rows, labels, from, to, nll: ctcNll((f) => rows[f], labels, from, to) });
  }
  write("ctc.json", { goldens: out, dense });
}

// ---- reference -------------------------------------------------------------------------------------------------
{
  const hashStrs = (xs) => fnv(xs.join("\u0001"));
  const ayahs = [[1, 1], [1, 2], [1, 7], [2, 255], [2, 282], [2, 286], [18, 1], [36, 1], [67, 1], [67, 2], [112, 1], [112, 4], [113, 1], [114, 6], [55, 13], [2, 1], [3, 1], [75, 1], [9, 1], [96, 19]];
  const spot = ayahs.map(([s, a]) => {
    const ws = index.words.map((w, i) => [w, i]).filter(([w]) => w.surah === s && w.ayah === a);
    return {
      surah: s, ayah: a,
      words: ws.map(([w, i]) => ({
        i, word: w.word, start: w.start, end: w.end, phonemes: P.slice(w.start, w.end), text: index.wordText[i], forms: index.wordForms[i], iso: index.isolatedWordForms[i],
        waqf: index.waqfForms[i], wasl: index.waslForms[i] ?? null,
        aux: Object.fromEntries(Object.keys(index.aux).map((k) => [k, index.aux[k].slice(w.start, w.end)])),
      })),
    };
  });
  const wordAt = [];
  for (let k = 0; k < 3000; k++) { const o = ri(0, P.length - 1); wordAt.push([o, index.wordAt(o)]); }
  for (const w of index.words.slice(0, 3000)) { wordAt.push([w.start, index.wordAt(w.start)]); if (w.end > w.start) wordAt.push([w.end - 1, index.wordAt(w.end - 1)]); }
  wordAt.push([0, index.wordAt(0)], [P.length - 1, index.wordAt(P.length - 1)], [P.length + 50, index.wordAt(P.length + 50)]);
  const gramSamples = [];
  const gramKeys = [...index.grams.keys()];
  for (let k = 0; k < 300; k++) { const g = pick(gramKeys); gramSamples.push([g, index.grams.get(g)]); }
  let gramTotal = 0, gramHash = 0;
  for (const [g, xs] of index.grams) { gramTotal += xs.length; gramHash = (gramHash * 31 + fnv(g + xs.length + ":" + xs[0] + ":" + xs[xs.length - 1])) >>> 0; }
  const phrases = JSON.parse(fs.readFileSync(path.join(CORE, "dist/engine/phrases-v1.json"), "utf8"));
  const normalize = [];
  for (const ph of phrases.phrases) normalize.push({ in: ph.p, out: reference.normalizePhonemesForReference(ph.p, index) });
  normalize.push({ in: "", out: reference.normalizePhonemesForReference("", index) });
  const legacyPool = [..."َُِاۦۥٲ۾۪ـبتثجحخدذرزسشصضطظعغفقكلمنهوي|aiuAIU"];
  for (let k = 0; k < 60; k++) { const s = Array.from({ length: ri(1, 30) }, () => pick(legacyPool)).join(""); normalize.push({ in: s, out: reference.normalizePhonemesForReference(s, index) }); }
  for (let k = 0; k < 20; k++) { const [, s] = slice(ri(1, 40)); normalize.push({ in: s, out: reference.normalizePhonemesForReference(s, index) }); }
  write("reference.json", {
    version: index.version, inventoryId: index.inventoryId, tokens: [...index.tokens], boundary: index.boundary, gramSize: index.gramSize,
    nPhonemes: P.length, nWords: index.words.length, nGrams: index.grams.size, gramTotal, gramHash,
    phonemesHash: fnv(P), wordTextHash: hashStrs(index.wordText),
    wordsHash: hashStrs(index.words.map((w) => `${w.surah}:${w.ayah}:${w.word}:${w.start}:${w.end}`)),
    formsHash: hashStrs(index.wordForms.map((f) => f.join("\u0002"))), isoHash: hashStrs(index.isolatedWordForms), waqfHash: hashStrs(index.waqfForms.map((f) => f.join("\u0002"))),
    waslHash: hashStrs(index.waslForms.map((f) => f ?? "\u0003")), nWasl: index.waslForms.filter(Boolean).length,
    auxHash: Object.fromEntries(Object.keys(index.aux).map((k) => [k, [index.aux[k].length, fnv(index.aux[k])]])),
    spot, wordAt, gramSamples, normalize,
    phrases: phrases.phrases.map((p) => [p.name, p.text, p.p]),
  });
}

// ---- noisy channel -----------------------------------------------------------------------------------------------
{
  const ch = noisy.channelFromCounts(LISTENER_CHANNEL);
  const phones = LISTENER_CHANNEL.phones;
  const spans = [];
  for (let k = 0; k < 160; k++) {
    const [, w] = slice(ri(0, 30));
    const written = [...w].filter((c) => phones.includes(c) || rng() < 0.1);
    const heard = [...mutate(written.join(""), pick([0, 0.1, 0.3]), rng() < 0.2 ? [...phones, "x", "|"] : phones)];
    spans.push({ heard, written, logP: noisy.spanLogP(heard, written, ch) });
  }
  const counts = noisy.emptyCounts(phones, 1.5);
  const accum = [];
  for (let k = 0; k < 120; k++) {
    const [, w] = slice(ri(1, 40));
    const heard = mutate(stretch(w, 0.2), pick([0.05, 0.2]));
    accum.push([w, heard]);
    noisy.accumulateChannel(counts, w, heard);
  }
  write("noisy.json", {
    channel: { logSub: ch.logSub.map((r) => Array.from(r)), logDel: Array.from(ch.logDel), logIns: Array.from(ch.logIns), cut: ch.cut },
    spans, emptyCounts: noisy.emptyCounts(["ب", "ت"], 2), accum, counts,
  });
}

// ---- parallel phrases --------------------------------------------------------------------------------------------
{
  const map = parallelPaths(index);
  let n = 0, hash = 0;
  const all = [];
  for (const [word, paths] of map) for (const p of paths) { all.push(p); n++; hash = (hash * 31 + fnv(`${word}|${p.start}|${p.word}|${p.written}|${p.alt}|${p.altWord}`)) >>> 0; }
  const skel = [];
  for (let k = 0; k < 400; k++) { const i = ri(0, index.wordText.length - 1); skel.push([index.wordText[i], letterSkeleton(index.wordText[i])]); }
  for (const w of ["ٱلْحَمْدُ", "مُوسَىٰ", "إِبْرَٰهِـۧمَ", "آمَنَ", "أَنَا", "", "abc"]) skel.push([w, letterSkeleton(w)]);
  let skelHash = 0; for (const t of index.wordText) skelHash = (skelHash * 31 + fnv(letterSkeleton(t))) >>> 0;
  write("parallel.json", {
    keys: map.size, paths: n, hash, keysHash: fnv([...map.keys()].join(",")),
    first: all.slice(0, 40), last: all.slice(-40), sample: Array.from({ length: 60 }, () => pick(all)),
    skel, skelHash,
  });
}

// ---- multihead -------------------------------------------------------------------------------------------------
{
  const sumOf = (xs) => { let s = 0; for (const x of xs) s += x; return s; };
  const summarize = (h) => h && ({
    startFrame: h.startFrame, nFrames: h.nFrames, vocab: h.vocab,
    inter1: h.inter1 ? [h.inter1.length, sumOf(h.inter1)] : null, snr: h.snr ? [h.snr.length, sumOf(h.snr)] : null,
    aux: h.aux ? { startFrame: h.aux.startFrame, nFrames: h.aux.nFrames, keys: Object.keys(h.aux).filter((k) => k !== "startFrame" && k !== "nFrames"), lens: Object.fromEntries(Object.entries(h.aux).filter(([k]) => k !== "startFrame" && k !== "nFrames").map(([k, v]) => [k, [v.length, sumOf(v)]])) } : null,
  });
  const out = [];
  for (const name of ["fatiha-alafasy.free", "kursi-alafasy.free", "mulk1-5-skip3-husary.mem"]) {
    const g = golden[name];
    const chunks = g.evidence.filter((c) => c.heads);
    // HeadsBuffer: add and take in a scripted order.
    const buf = new multihead.HeadsBuffer();
    const script = [];
    let ci = 0;
    while (ci < chunks.length) {
      const adds = ri(1, 4);
      for (let a = 0; a < adds && ci < chunks.length; a++, ci++) { buf.add(chunks[ci].heads); script.push({ op: "add", chunk: ci, length: buf.length, startFrame: buf.startFrame }); }
      const n = pick([0, 1, 2, 3, 5, 8, 100]);
      const t = buf.take(n);
      script.push({ op: "take", n, result: summarize(t), length: buf.length, startFrame: buf.startFrame });
    }
    script.push({ op: "take", n: 1000, result: summarize(buf.take(1000)), length: buf.length, startFrame: buf.startFrame });
    script.push({ op: "take", n: 1, result: summarize(buf.take(1)), length: buf.length, startFrame: buf.startFrame });
    // The first take, in full, against the buffer's exact floats.
    const b2 = new multihead.HeadsBuffer();
    b2.add(chunks[0].heads); b2.add(chunks[1].heads);
    const full = b2.take(5);
    // HeadFrames.
    const hf = new multihead.HeadFrames(tokenId("|"));
    for (const c of chunks) hf.append(c.heads);
    const frames = chunks.flatMap((c) => [...Array(c.heads.nFrames).keys()].map((t) => c.heads.startFrame + t));
    const f0 = frames[0], f1 = frames[frames.length - 1] + 1;
    const rowSamples = []; for (let k = 0; k < 8; k++) { const f = pick(frames); const r = hf.inter1Row(f); rowSamples.push({ frame: f, row: Array.from(r), entropy: multihead.rowEntropy(r) }); }
    const q = {
      flags: [hf.hasInter1, hf.hasConf, hf.hasSnr, hf.hasTiming, hf.hasSpeechState, hf.hasArticulatory, hf.hasAny], end: hf.end, auxEnd: hf.auxEnd,
      rowSamples,
      nll: Array.from({ length: 25 }, () => { const a = ri(f0, f1 - 3), b = Math.min(f1, a + ri(1, 10)); const labels = Array.from({ length: ri(0, 5) }, () => ri(2, SIZE)); return { labels, from: a, to: b, v: hf.inter1Nll(labels, a, b) }; }).concat([{ labels: [3], from: f0, to: f1 + 4, v: hf.inter1Nll([3], f0, f1 + 4) }]),
      stats: Array.from({ length: 20 }, () => { const a = ri(f0, f1 - 1), b = a + ri(0, 12); return { from: a, to: b, v: hf.stats(a, b) }; }),
      silence: Array.from({ length: 20 }, () => { const a = ri(f0, f1 - 1), b = a + ri(0, 25); const th = pick([undefined, 0.3, 0.9]); return { from: a, to: b, th: th ?? null, v: th === undefined ? hf.maxSilenceSpanMs(a, b) : hf.maxSilenceSpanMs(a, b, th) }; }),
      point: Array.from({ length: 20 }, () => { const f = ri(2 * f0, 2 * f1 - 1); const t = hf.timingRow(f); return { aux: f, timing: t ? [t.length, sumOf(t)] : null, gem: hf.gemAt(f), boundary: hf.boundaryAt(f), speech: hf.speechStateAt(f) && Array.from(hf.speechStateAt(f)), taf: hf.tafkheemAt(f) && Array.from(hf.tafkheemAt(f)), ghunna: hf.ghunnaAt(f) && Array.from(hf.ghunnaAt(f)), qal: hf.qalqalahAt(f) && Array.from(hf.qalqalahAt(f)) }; }),
    };
    const mid = f0 + Math.floor((f1 - f0) / 2);
    hf.dropBefore(mid);
    q.afterDrop = { at: mid, row0: hf.inter1Row(mid - 1) === null, row1: hf.inter1Row(mid) !== null, stats: hf.stats(mid - 3, mid + 3), flags: [hf.hasInter1, hf.hasSpeechState], aux: [hf.gemAt(2 * mid - 1), hf.gemAt(2 * mid)] };
    // splitBoundaries on the chunks.
    const split = g.evidence.slice(0, 60).map((c) => { const r = multihead.splitBoundaries(c, "|"); return [c.phonemes.length, r.evidence.phonemes.length, r.boundaries, r.evidence === c]; });
    const noB = g.evidence.slice(0, 5).map((c) => { const r = multihead.splitBoundaries(c, undefined); return [r.evidence === c, r.boundaries.length]; });
    // mergeBoundaryIntoBlank on real rows and on odd ones.
    const merges = chunks.slice(0, 10).map((c) => { const r = Array.from(c.heads.inter1.slice(0, c.heads.vocab)); return { row: r, id: 1, out: Array.from(multihead.mergeBoundaryIntoBlank(r, 1)) }; });
    merges.push({ row: [-0.5, -1, -2], id: 0, out: Array.from(multihead.mergeBoundaryIntoBlank([-0.5, -1, -2], 0)) }, { row: [-0.5, -1, -2], id: 7, out: Array.from(multihead.mergeBoundaryIntoBlank([-0.5, -1, -2], 7)) });
    out.push({ golden: name, script, fullTake: { n: 5, startFrame: full.startFrame, nFrames: full.nFrames, inter1: full.inter1, snr: full.snr, aux: full.aux }, heads: q, split, noB, merges });
  }
  write("multihead.json", out);
}

// ---- gap decode --------------------------------------------------------------------------------------------------
{
  const textOf = (wi) => P.slice(index.words[wi].start, index.words[wi].end);
  const minFrames = [10, 20, 25, 40, 80, 100, 160, 1000, 7, 0.5].map((ms) => [ms, gap.minGapFrames(ms)]);
  const synth = (n, lo) => { let f = lo; const out = []; for (let i = 0; i < n; i++) { const start = f + ri(0, 3), end = start + ri(0, 2); out.push({ p: pick(TOKENS), start, end, conf: Math.round(rng() * 100) / 100 }); f = end + ri(1, 4); } return out; };
  const places = [];
  for (let k = 0; k < 40; k++) {
    const phonemes = synth(ri(0, 25), 0);
    const from = ri(0, 40), to = from + ri(1, 30);
    const kept = synth(ri(0, 6), ri(0, 50));
    const g = { fromFrame: from, toFrame: to, left: "x", right: "y" };
    places.push({ phonemes, gap: g, kept, out: gap.placeGap(phonemes, g, kept) });
  }
  const carries = Array.from({ length: 40 }, () => { const ph = synth(ri(0, 6), 0).map((x) => ({ p: x.p })); return { phones: ph, v: gap.gapCarriesAddition(ph) }; });
  const recov = [];
  for (let k = 0; k < 60; k++) {
    const [, l] = slice(ri(2, 12)); const [, r] = slice(ri(2, 12));
    const mid = synth(ri(0, 8), 10);
    const decoded = [...[...l.slice(-ri(0, 3))].map((c, i) => ({ p: c, start: 10 + i, end: 10 + i, conf: 0.9 })), ...mid.map((m) => ({ ...m, start: m.start + 5, end: m.end + 5 })), ...[...r.slice(0, ri(0, 3))].map((c, i) => ({ p: c, start: 40 + i, end: 40 + i, conf: 0.9 }))];
    const gs = ri(5, 15), ge = ri(30, 50);
    recov.push({ decoded, gapStart: gs, gapEnd: ge, left: l, right: r, out: gap.recoverGapPhonemes(decoded, gs, ge, l, r) });
  }
  const inter = [];
  for (const [name, g] of Object.entries(golden)) {
    const obs = g.evidence.flatMap((c) => c.phonemes).filter((p) => p.p !== "|");
    const s = /kursi/.test(name) ? wordStart(2, 255, 1) : /mulk/.test(name) ? wordStart(67, 1, 1) : 0;
    for (const span of [300, 700]) {
      for (const mf of [1, 8]) for (const mc of [undefined, 0.9]) {
        const args = { phonemes: P, from: s, to: Math.min(P.length, s + span), wordAt: (o) => index.wordAt(o), wordText: textOf, obs, minFrames: mf };
        if (mc !== undefined) args.minConf = mc;
        inter.push({ golden: name, from: s, to: Math.min(P.length, s + span), minFrames: mf, minConf: mc ?? null, out: gap.interWordGaps(args) });
      }
    }
    // A stretch of the observed phonemes only, as when the lock covers a part.
    inter.push({ golden: name, from: s, to: s + 60, minFrames: 2, minConf: null, obsRange: [0, 30], out: gap.interWordGaps({ phonemes: P, from: s, to: s + 60, wordAt: (o) => index.wordAt(o), wordText: textOf, obs: obs.slice(0, 30), minFrames: 2 }) });
  }
  inter.push({ golden: null, from: 5, to: 5, minFrames: 1, minConf: null, out: gap.interWordGaps({ phonemes: P, from: 5, to: 5, wordAt: (o) => index.wordAt(o), wordText: textOf, obs: synth(3, 0), minFrames: 1 }) });
  write("gap.json", { consts: [gap.GAP_PAD_S, gap.GAP_MIN_CONF], minFrames, places, carries, recov, inter });
}

// ---- hypotheses --------------------------------------------------------------------------------------------------
{
  const scripts = [];
  for (let s = 0; s < 24; s++) {
    const opts = {};
    if (s % 3) { if (rng() < 0.6) opts.k = ri(1, 4); if (rng() < 0.6) opts.resolveAfter = ri(1, 3); if (rng() < 0.6) opts.minLeadShare = pick([0, 0.25, 0.5, 1]); if (rng() < 0.6) opts.dropAfter = ri(1, 4); }
    const h = new Hypotheses(opts);
    const steps = [];
    const centres = [ri(0, 50), ri(60, 120), ri(130, 200), ri(210, 300)];
    for (let t = 0; t < 14; t++) {
      centres.forEach((c, i) => { if (rng() < 0.6) centres[i] = c + ri(0, 2); });
      const pool = centres.filter(() => rng() < 0.85).map((c) => ({ firstWord: Math.max(0, c - ri(0, 3)), lastWord: c + ri(0, 1), score: Math.round(rng() * 60) / 10 })).sort((a, b) => a.score - b.score);
      if (rng() < 0.1) pool.push({ firstWord: pool[0]?.firstWord ?? 0, lastWord: pool[0]?.lastWord ?? 1, score: pool[0]?.score ?? 1 });
      const required = pick([0.5, 1, 2.5, 3]);
      const r = h.update(pool, required);
      steps.push({ pool, required, resolved: r.resolved, retained: h.retained.map((x) => ({ ...x, leads: [...x.leads] })) });
      if (t === 9 && s % 7 === 0) { h.reset(); steps.push({ reset: true, retained: h.retained.length }); }
    }
    scripts.push({ opts, steps });
  }
  write("hypotheses.json", scripts);
}

// ---- tracker helpers + mushaf marks ----------------------------------------------------------------------------------
{
  const margin = [];
  for (const n of [0, 1, 2, 5, 10, 29, 30, 31, 60, 100, 1000]) { margin.push([n, 1, 30, tracker.commitMargin(n)]); margin.push([n, 2.5, 12, tracker.commitMargin(n, 2.5, 12)]); }
  const anchor = [];
  const fits = [];
  for (let k = 0; k < 120; k++) {
    const W = ri(20, 100);
    const [, ref] = slice(W);
    const cut = ri(0, W - 5), len = ri(2, Math.min(40, W - cut));
    const written = ref.slice(0, ri(Math.floor(W / 2), W));
    const heardFull = mutate(stretch(ref.slice(0, Math.min(W, written.length)), 0.1), pick([0, 0.05, 0.1]));
    const edited = rng() < 0.5 ? written.slice(0, cut) + written.slice(cut + len) : written.slice(0, cut) + pick(TOKENS) + written.slice(cut + 1);
    const heard = rng() < 0.5 ? mutate(edited.slice(0, Math.max(1, edited.length - ri(0, 5))), 0.05) : heardFull;
    const kept = rng() < 0.5 ? heard.slice(0, ri(0, heard.length)) + heard.slice(ri(0, heard.length)) : heard.slice(ri(0, heard.length));
    const args = rng() < 0.5 ? [] : [pick([0.1, 0.35, 0.5, 1]), pick([1, 2]), pick([10, 30, 60])];
    anchor.push({ reference: written, heard, v: tracker.anchorFitCost(written, heard) });
    fits.push({ written, edited, heard, kept, args, issue: tracker.issueDropFit(written, edited, heard, ...args), insertion: tracker.insertionDropFit(written, heard, kept, ...args) });
  }
  for (const [a, b] of [["", ""], ["a", ""], ["", "a"], ["بتث", "بتث"]]) { anchor.push({ reference: a, heard: b, v: tracker.anchorFitCost(a, b) }); fits.push({ written: a, edited: b, heard: b, kept: a, args: [], issue: tracker.issueDropFit(a, b, b), insertion: tracker.insertionDropFit(a, b, a) }); }
  write("tracker_helpers.json", { consts: [tracker.MISFIT_MAX_COST, tracker.COMMIT_MIN_SEPARATION, tracker.COMMIT_SEPARATION_SCALE], margin, anchor, fits });
  // mushaf marks (not part of the helpers; a direct check of the bit tables).
  const bits = []; for (let i = -2; i < 80500; i += 1) bits.push(i);
  let w = 0, pr = 0; for (let i = -2; i < 80500; i++) { if (marks.waqfMarked(i)) w = (w * 31 + i) >>> 0; if (marks.procliticOnset(i)) pr = (pr * 31 + i) >>> 0; }
  write("marks.json", { range: [-2, 80500], waqfHash: w, procliticHash: pr });
}
