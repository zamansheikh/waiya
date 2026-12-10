// node crates/tilawa-engine/tests/fixtures/tracker-gen.mjs
// Writes tests/fixtures/tracker.json: synthetic recitations driven through upstream's compiled tracker
// (@tilawa/core 2.2.0, parity/node_modules in the main checkout), cell by cell as runtime/session.ts does, for
// tests/tracker_steps.rs to replay against the Rust port. The scenarios cover what real clean recitations don't:
// jumps to another surah, refrains (55:13, 77:15), skipped ayahs and words, restarts, repeats, wrong words, noise
// and garbled stretches (hold, lost), phrases (takbir, isti'adha, basmala between surahs), memorization lead-ins and
// look-alike ayahs, and option variants (trace, refinements off, prior, no acquire grid).
//
// A recitation here: reference phonemes of word ranges, a `|` between words as ref-v3 evidence carries it, 2 frames
// (80 ms) per phoneme at 40 ms frames, pauses as frame gaps, cut into cells of 4 frames (160 ms) as the listener does.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const main = process.env.TILAWA_MAIN ?? "/Users/zamansheikh/Documents/silifton/waiya";
const pkg = join(main, "parity/node_modules/@tilawa/core");
const { createTracker, trackerInput, TRACKER_ACQUIRE_MS, loadReferenceIndex, normalizePhonemesForReference } = await import(join(pkg, "dist/engine/index.js"));
const phrases = JSON.parse(readFileSync(join(pkg, "dist/engine/phrases-v1.json"), "utf8"));
const index = loadReferenceIndex(JSON.parse(readFileSync(join(pkg, "assets/ref-v3.json"), "utf8")));

const FRAME_MS = 40;
const PER_PHONEME = 2;
const PAUSE = 10; // frames: over the 300 ms gap threshold

let seed = 12345;
const rand = () => {
  seed = (Math.imul(seed ^ (seed >>> 15), 2246822519) + 0x9e3779b9) >>> 0;
  let t = seed;
  t = Math.imul(t ^ (t >>> 13), 3266489917);
  return ((t ^ (t >>> 16)) >>> 0) / 4294967296;
};
const tokens = [...index.tokens].filter((t) => t !== index.boundary);
const junk = (n) => Array.from({ length: n }, () => tokens[Math.floor(rand() * tokens.length)]).join("");

// ---- building speech -------------------------------------------------------------------------------------------------
const spoken = (w) => w.end > w.start;
const wordsOf = (s, a1, a2 = a1) => index.words.filter((w) => w.surah === s && w.ayah >= a1 && w.ayah <= a2 && spoken(w));
const text = (ws) => ws.map((w) => index.phonemes.slice(w.start, w.end));
const ayahs = (s, a1, a2 = a1) => text(wordsOf(s, a1, a2));
const wordAt = (s, a, n) => index.words.find((w) => w.surah === s && w.ayah === a && w.word === n);
const range = (s, a1, w1, a2, w2) => text(index.words.filter((w) => spoken(w) && w.surah === s && (w.ayah > a1 || (w.ayah === a1 && w.word >= w1)) && (w.ayah < a2 || (w.ayah === a2 && w.word <= w2))));
const phrase = (name) => normalizePhonemesForReference(phrases.phrases.find((p) => p.name === name).p, index);
const basmala = () => text(wordsOf(1, 1));
const corrupt = (word, k = 2) => {
  const c = [...word];
  for (let i = 0; i < k; i++) c[Math.floor(rand() * c.length)] = tokens[Math.floor(rand() * tokens.length)];
  return c.join("");
};
const w = (word) => ({ word });
const U = (words) => words.map(w);
const gap = (frames = PAUSE) => ({ gap: frames });
const noise = (n, conf = 0.6) => ({ noise: junk(n), conf });
const wordsTo = (list) => list.map(w);

/** units -> phonemes with frames. A unit is { word }, { gap }, { noise, conf } or { phones } (no boundary). */
function render(units, { boundary = true, lowAfterPause = 0 } = {}) {
  const phonemes = [];
  let frame = 0;
  let afterPause = false;
  let prevWord = false;
  const put = (p, conf) => {
    phonemes.push({ p, start: frame, end: frame + PER_PHONEME - 1, conf });
    frame += PER_PHONEME;
  };
  for (const u of units) {
    if (u.gap !== undefined) {
      frame += u.gap;
      afterPause = u.gap >= 8;
      prevWord = false;
      continue;
    }
    if (u.noise !== undefined) {
      for (const p of u.noise) put(p, u.conf);
      prevWord = false;
      continue;
    }
    if (boundary && prevWord && index.boundary) put(index.boundary, 0.9);
    let first = true;
    for (const p of u.word) {
      const conf = Math.round((0.75 + rand() * 0.24) * 1e4) / 1e4;
      put(p, first && afterPause && lowAfterPause ? lowAfterPause : conf);
      first = false;
    }
    afterPause = false;
    prevWord = true;
  }
  return phonemes;
}

/** Cells of `cellFrames` frames, as the listener emits them, plus quiet cells to the end. */
function cells(phonemes, cellFrames = 4, trailing = 14) {
  const last = phonemes.length ? phonemes.at(-1).end : 0;
  const n = Math.floor(last / cellFrames) + 1 + trailing;
  const out = Array.from({ length: n }, (_, k) => ({ ph: [], to: cellFrames * (k + 1) - 1 }));
  for (const p of phonemes) out[Math.floor(p.end / cellFrames)].ph.push(p);
  return out;
}
const evidenceOf = (cell) => ({
  inventory: index.inventoryId,
  frameMs: FRAME_MS,
  phonemes: cell.ph.map((p) => ({ p: p.p, start: p.start, end: p.end, conf: p.conf })),
  decodedTo: cell.to,
});

/** Synthetic top-5 posteriors for a cell, as test/fixtures/synthetic.ts's withPosteriors: each phoneme's frames favour its token. */
const ids = [...index.tokens];
const tokenId = (t) => ids.indexOf(t) + 1;
function posteriorsOf(cell, cellFrames, k = 5) {
  const startFrame = cell.to + 1 - cellFrames;
  const rows = Array.from({ length: cellFrames }, () => [[0, 0.95]]);
  for (const p of cell.ph) for (let f = p.start; f <= p.end; f++) rows[f - startFrame] = [[tokenId(p.p), 0.9], [0, 0.08]];
  const flatIds = [];
  const flatProbs = [];
  for (const row of rows) {
    const sorted = [...row].sort((a, b) => b[1] - a[1]);
    for (let t = 1; sorted.length < k; t++) if (!sorted.some(([i]) => i === t)) sorted.push([t, 0]);
    for (const [i, pr] of sorted.slice(0, k)) {
      flatIds.push(i);
      flatProbs.push(pr);
    }
  }
  return { k, startFrame, nFrames: cellFrames, ids: flatIds, probs: flatProbs };
}

const ref = (w) => ({ surah: w.surah, ayah: w.ayah, word: w.word });
const declare = (s, a1, a2) => ({ from: ref(wordsOf(s, a1)[0]), to: ref(wordsOf(s, a2).at(-1)) });

// ---- scenarios -------------------------------------------------------------------------------------------------------
const scenarios = [];
const add = (name, units, { passage = null, options = {}, cellFrames = 4, render: ro = {}, trailing = 14, posteriors = false } = {}) => scenarios.push({ name, units, passage, options, cellFrames, ro, trailing, posteriors });
const seq = (...parts) => parts.flat();
const ayahUnits = (s, a1, a2 = a1) => U(ayahs(s, a1, a2));
const withGaps = (s, a1, a2) => {
  const out = [];
  for (let a = a1; a <= a2; a++) out.push(...ayahUnits(s, a), gap());
  return out;
};

// Clean recitations.
add("ikhlas-free", seq(ayahUnits(112, 1, 4)));
add("ikhlas-mem", seq(ayahUnits(112, 1, 4)), { passage: declare(112, 1, 4) });
add("ikhlas-ayah-gaps-free", withGaps(112, 1, 4));
add("fatiha-free", withGaps(1, 1, 7));
add("fatiha-mem", withGaps(1, 1, 7), { passage: declare(1, 1, 7) });
add("fatiha-mem-ayah2-7", withGaps(1, 2, 7), { passage: declare(1, 2, 7) });
add("kursi-free", seq(ayahUnits(2, 255)));
add("kursi-mem", seq(ayahUnits(2, 255)), { passage: declare(2, 255, 255) });
add("kursi-offline-free", seq(ayahUnits(2, 255)), { cellFrames: 400, options: { acquireMs: null } });
add("ikhlas-cells-of-1", seq(ayahUnits(112, 1, 4)), { cellFrames: 1 });
add("ikhlas-no-boundaries", seq(ayahUnits(112, 1, 4)), { render: { boundary: false } });
add("ikhlas-acquire-500", seq(ayahUnits(112, 1, 4)), { options: { acquireMs: 500 } });

// Phrases around a recitation.
add("takbir-istiadha-fatiha-free", seq(U([phrase("takbir")]), gap(), U([phrase("istiadha")]), gap(), withGaps(1, 1, 7)));
add("istiadha-basmala-ikhlas-free", seq(U([phrase("istiadha")]), gap(), U(basmala()), gap(), ayahUnits(112, 1, 4)));
add("istiadha-basmala-ikhlas-mem", seq(U([phrase("istiadha")]), gap(), U(basmala()), gap(), ayahUnits(112, 1, 4)), { passage: declare(112, 1, 4) });
add("takbir-fatiha-amin-free", seq(U([phrase("takbir")]), gap(), withGaps(1, 1, 7), U([phrase("amin")]), gap(), U(basmala()), gap(), ayahUnits(112, 1, 4)));
add("three-surahs-basmala-free", seq(ayahUnits(112, 1, 4), gap(), U(basmala()), gap(), ayahUnits(113, 1, 5), gap(), U(basmala()), gap(), ayahUnits(114, 1, 6)));
add("three-surahs-basmala-mem", seq(ayahUnits(112, 1, 4), gap(), U(basmala()), gap(), ayahUnits(113, 1, 5), gap(), U(basmala()), gap(), ayahUnits(114, 1, 6)), { passage: declare(112, 1, 4) });
add("fatiha-then-tasmi-free", seq(withGaps(1, 1, 7), U([phrase("tasmi")]), gap(), U([phrase("tahmid")]), gap(), U([phrase("takbir")]), gap(), ayahUnits(112, 1, 4)));
add("basmala-ikhlas-no-phrases", seq(U(basmala()), gap(), ayahUnits(112, 1, 4)), { options: { noPhrases: true } });

// Jumps, skips, restarts, repeats.
add("jump-surah-free", seq(ayahUnits(112, 1, 4), gap(), ayahUnits(93, 1, 11)));
add("jump-back-free", seq(ayahUnits(93, 1, 11), gap(), ayahUnits(112, 1, 4)));
add("jump-far-then-near-free", seq(U(ayahs(2, 255).slice(0, 20)), gap(), ayahUnits(36, 1, 5), gap(), ayahUnits(2, 256)));
add("mulk-skip-ayah3-free", seq(ayahUnits(67, 1, 2), ayahUnits(67, 4, 8)));
add("mulk-skip-ayah3-mem", seq(ayahUnits(67, 1, 2), ayahUnits(67, 4, 8)), { passage: declare(67, 1, 8) });
add("kursi-restart-free", seq(U(ayahs(2, 255).slice(0, 14)), gap(), ayahUnits(2, 255)));
add("kursi-restart-mem", seq(U(ayahs(2, 255).slice(0, 14)), gap(), ayahUnits(2, 255)), { passage: declare(2, 255, 255) });
add("ikhlas-repeat-ayah-free", seq(ayahUnits(112, 1, 2), ayahUnits(112, 1, 2), ayahUnits(112, 3, 4)));
add("ikhlas-repeat-block-mem", seq(ayahUnits(112, 1, 2), gap(), ayahUnits(112, 1, 4)), { passage: declare(112, 1, 4) });
add("fatiha-repeat-word-free", seq(U(ayahs(1, 2).slice(0, 2)), U(ayahs(1, 2).slice(1)), withGaps(1, 3, 7)));
add("mem-jump-out-to-next-surah", seq(ayahUnits(112, 1, 2), gap(), ayahUnits(113, 1, 5)), { passage: declare(112, 1, 4) });
add("mem-reads-past-passage", seq(ayahUnits(112, 1, 4), ayahUnits(113, 1, 3)), { passage: declare(112, 1, 3) });
add("mem-starts-inside-passage", seq(ayahUnits(112, 3, 4)), { passage: declare(112, 1, 4) });
add("mem-other-surah-entirely", seq(ayahUnits(93, 1, 11)), { passage: declare(112, 1, 4) });
add("mem-lead-in-from-previous-ayah", seq(U(ayahs(109, 2).slice(-3)), ayahUnits(109, 3, 4)), { passage: declare(109, 3, 4) });
add("mem-declared-3-reads-5", seq(ayahUnits(109, 5)), { passage: declare(109, 3, 3) });
add("mem-declared-3-reads-1-to-6", withGaps(109, 1, 6), { passage: declare(109, 3, 3) });
add("mem-declared-5-reads-3-4-5", seq(ayahUnits(109, 3, 5)), { passage: declare(109, 5, 5) });
add("mem-one-word-passage", seq(ayahUnits(55, 1, 4)), { passage: { from: ref(wordAt(55, 1, 1)), to: ref(wordAt(55, 1, 1)) } });
add("mem-pause-then-opening", seq(U(ayahs(112, 1).slice(0, 1)), gap(14), ayahUnits(112, 1, 4)), { passage: declare(112, 1, 4) });
add("mem-junk-then-opening", seq([noise(8)], gap(14), ayahUnits(112, 1, 4)), { passage: declare(112, 1, 4) });

// Refrains and look-alike passages.
add("rahman-1-18-free", withGaps(55, 1, 18));
add("rahman-1-18-mem", withGaps(55, 1, 18), { passage: declare(55, 1, 18) });
add("rahman-13-16-18-jump-free", seq(ayahUnits(55, 10, 13), gap(), ayahUnits(55, 16), gap(), ayahUnits(55, 18, 19), gap(), ayahUnits(55, 21, 23)));
add("rahman-skip-refrain-free", seq(ayahUnits(55, 10, 12), ayahUnits(55, 14, 15), ayahUnits(55, 17), ayahUnits(55, 19, 21)));
add("rahman-skip-refrain-mem", seq(ayahUnits(55, 10, 12), ayahUnits(55, 14, 15), ayahUnits(55, 17), ayahUnits(55, 19, 21)), { passage: declare(55, 10, 21) });
add("mursalat-refrain-free", withGaps(77, 10, 34));
add("shuara-refrain-free", seq(withGaps(26, 8, 10), withGaps(26, 67, 69), withGaps(26, 103, 104)));
add("fatiha-ayah-start-like-hamd-free", seq(ayahUnits(6, 1, 2)));
// Noah, Hud, Salih and Lut share a long run of ayahs with one name different in each.
add("shuara-ad-then-thamud-free", seq(withGaps(26, 123, 128), withGaps(26, 141, 146)));
add("shuara-noah-then-lut-mem", seq(withGaps(26, 105, 110), withGaps(26, 160, 165)), { passage: declare(26, 105, 110) });
add("shuara-thamud-lut-jump-free", seq(withGaps(26, 141, 143), gap(), withGaps(26, 160, 163), withGaps(26, 144, 146)));
// Hud's ayahs with the words that differ from Noah's left out: the lock may take Noah's copy and be moved by the continuation.
const slotless = (from, to, offset) => {
  const out = [];
  for (let a = from; a <= to; a++) {
    const mine = wordsOf(26, a);
    const other = wordsOf(26, a - offset);
    out.push(...mine.filter((m, i) => other[i] && index.phonemes.slice(m.start, m.end) === index.phonemes.slice(other[i].start, other[i].end)).map((m) => w(index.phonemes.slice(m.start, m.end))), gap());
  }
  return out;
};
add("shuara-hud-slotless-then-thamud-free", seq(slotless(124, 130, 18), withGaps(26, 141, 143)));
add("shuara-salih-slotless-then-lut-free", seq(slotless(142, 150, 36), withGaps(26, 160, 162)));
add("ikhlas-posteriors-free", seq(ayahUnits(112, 1, 4)), { posteriors: true });
add("ikhlas-posteriors-offline-free", seq(ayahUnits(112, 1, 4)), { posteriors: true, cellFrames: 400, trailing: 1, options: { acquireMs: null } });
add("mulk-skip-posteriors-free", seq(ayahUnits(67, 1, 2), ayahUnits(67, 4, 6)), { posteriors: true, cellFrames: 8 });
add("fatiha-posteriors-mem", withGaps(1, 1, 7), { posteriors: true, passage: declare(1, 1, 7) });
add("al-imran-jump-to-baqarah-free", seq(ayahUnits(3, 1, 4), gap(), ayahUnits(2, 1, 5)));

// Errors, noise, garbled stretches.
add("kursi-wrong-words-free", seq(U(ayahs(2, 255).map((x, i) => (i % 7 === 3 ? corrupt(x, 2) : x)))));
add("kursi-wrong-words-mem", seq(U(ayahs(2, 255).map((x, i) => (i % 7 === 3 ? corrupt(x, 2) : x)))), { passage: declare(2, 255, 255) });
add("ikhlas-many-errors-free", seq(U(ayahs(112, 1, 4).map((x) => corrupt(x, 1)))));
add("baqarah-garble-then-continue-free", seq(ayahUnits(2, 1, 6), [noise(30)], ayahUnits(2, 7, 12)));
add("baqarah-garble-long-then-elsewhere-free", seq(ayahUnits(2, 1, 6), [noise(70)], gap(), ayahUnits(3, 1, 6)));
add("baqarah-garble-long-then-end-free", seq(ayahUnits(2, 1, 6), [noise(120)]));
add("baqarah-garble-long-then-end-mem", seq(ayahUnits(2, 1, 6), [noise(120)]), { passage: declare(2, 1, 12) });
add("baqarah-inserted-word-free", seq(ayahUnits(2, 1, 4), U([corrupt(ayahs(2, 1)[0], 3)]), ayahUnits(2, 5, 8)));
add("noise-then-ikhlas-free", seq([noise(40)], gap(), ayahUnits(112, 1, 4)));
add("noise-only-free", seq([noise(60)]));
add("noise-only-mem", seq([noise(60)]), { passage: declare(112, 1, 4) });
add("empty-free", []);
add("one-word-free", seq(U(ayahs(112, 1).slice(0, 1))));
add("breath-low-conf-after-pause-free", withGaps(112, 1, 4), { render: { lowAfterPause: 0.4 } });
add("breath-low-conf-after-pause-mem", withGaps(2, 255, 255).concat(withGaps(2, 256, 256)), { render: { lowAfterPause: 0.4 }, passage: declare(2, 255, 256) });
add("fast-skipping-words-free", seq(U(ayahs(2, 255).filter((_, i) => i % 5 !== 2))));
add("last-word-held-free", seq(U(ayahs(112, 1, 3)), U([ayahs(112, 4)[0].slice(0, 3)])));

// Option variants.
add("ikhlas-trace-free", seq(ayahUnits(112, 1, 4)), { options: { trace: true } });
add("kursi-trace-mem", seq(ayahUnits(2, 255)), { options: { trace: true }, passage: declare(2, 255, 255) });
add("mulk-skip-trace-free", seq(ayahUnits(67, 1, 2), ayahUnits(67, 4, 8)), { options: { trace: true } });
add("garble-trace-free", seq(ayahUnits(2, 1, 4), [noise(60)], gap(), ayahUnits(3, 1, 4)), { options: { trace: true } });
add("kursi-refinements-off-mem", seq(ayahUnits(2, 255)), { passage: declare(2, 255, 255), options: { refinements: { declaredStart: false, declaredLeadIn: false, declaredMove: false, noLostBeforeLock: false, consonantConfirm: false, rivalHold: false, passageWindow: false, restartNoEntry: false } } });
add("mem-declared-3-reads-5-lead-in-off", seq(ayahUnits(109, 5)), { passage: declare(109, 3, 3), options: { refinements: { declaredLeadIn: false } } });
add("mem-declared-move-off", seq(ayahUnits(109, 5)), { passage: declare(109, 3, 3), options: { refinements: { declaredMove: false } } });
add("mem-jump-out-window-off", seq(ayahUnits(112, 1, 2), gap(), ayahUnits(113, 1, 5)), { passage: declare(112, 1, 4), options: { refinements: { passageWindow: false } } });
add("rahman-hypotheses-off-free", withGaps(55, 8, 16), { options: { hypotheses: false } });
add("ikhlas-prior-free", seq(ayahUnits(112, 1, 4)), { options: { prior: { surah: 112, ayah: 2, weight: 1 } } });
add("fatiha-prior-range-free", withGaps(1, 1, 7), { options: { priorRange: { ranges: [{ from: { surah: 1, ayah: 1 }, to: { surah: 1, ayah: 1e9 } }], weight: 1 } } });
add("jump-surah-quick-commit-free", seq(ayahUnits(112, 1, 4), gap(), ayahUnits(93, 1, 11)), { options: { jumpPhonemes: 3 } });
add("ikhlas-free-mode-with-passage", seq(ayahUnits(112, 1, 4)), { passage: declare(112, 1, 4), options: { mode: "free" } });

// ---- run through upstream ---------------------------------------------------------------------------------------------
function trackerOptions(s) {
  const o = s.options;
  return {
    mode: s.passage ? "memorization" : "free",
    phrases: o.noPhrases ? undefined : phrases,
    acquireMs: o.acquireMs === null ? undefined : (o.acquireMs ?? TRACKER_ACQUIRE_MS),
    refinements: o.refinements,
    ...(s.passage && { passage: s.passage }),
    ...(o.mode && { mode: o.mode }),
    ...(o.trace && { trace: true }),
    ...(o.hypotheses === false && { hypotheses: false }),
    ...(o.prior && { prior: o.prior }),
    ...(o.priorRange && { priorRange: { ranges: o.priorRange.ranges.map((r) => ({ from: r.from, to: { surah: r.to.surah, ayah: r.to.ayah >= 1e9 ? Infinity : r.to.ayah } })), weight: o.priorRange.weight } }),
    ...(o.jumpPhonemes !== undefined && { jumpPhonemes: o.jumpPhonemes }),
  };
}

const cases = [];
const coverage = new Map();
const seen = (e) => {
  const keys = [`state:${e.state}`];
  if (e.hold) keys.push("hold");
  if (e.relocated) keys.push(e.relocated.from.word === e.relocated.to.word && e.relocated.from.ayah === e.relocated.to.ayah && e.relocated.from.surah === e.relocated.to.surah ? "relocated:same" : "relocated:moved");
  if (e.withdrawn) keys.push("withdrawn");
  if (e.spanHold) keys.push("spanHold");
  if (e.hypotheses) keys.push("hypotheses");
  if (e.observed.some((c) => c.prefix)) keys.push("prefix:basmala");
  if (e.trace) keys.push("trace");
  for (const k of keys) coverage.set(k, (coverage.get(k) ?? 0) + 1);
};
for (const s of scenarios) {
  seed = 12345;
  for (const ch of s.name) seed = (Math.imul(seed, 31) + ch.charCodeAt(0)) >>> 0; // per-scenario stream; the units are already built
  const phonemes = render(s.units, s.ro);
  const cs = cells(phonemes, s.cellFrames, s.trailing);
  const tracker = createTracker(index, trackerOptions(s));
  const steps = [];
  cs.forEach((cell, i) => {
    const ev = evidenceOf(cell);
    if (s.posteriors) ev.posteriors = posteriorsOf(cell, s.cellFrames);
    const events = tracker.push(s.posteriors ? ev : trackerInput(ev));
    events.forEach(seen);
    if (events.length) steps.push([i, events]);
  });
  const end = tracker.end();
  end.forEach(seen);
  cases.push({
    name: s.name,
    passage: s.passage,
    options: { ...s.options, ...(s.passage ? {} : {}) },
    frameMs: FRAME_MS,
    inventory: index.inventoryId,
    // cells: [[decodedTo, [p, start, end, conf]...]...]
    cells: cs.map((c) => [c.to, ...c.ph.map((p) => [p.p, p.start, p.end, p.conf])]),
    steps,
    end,
    ...(s.posteriors && { posteriors: cs.map((c) => posteriorsOf(c, s.cellFrames)) }),
  });
}
const out = join(here, "tracker.json");
writeFileSync(out, JSON.stringify({ version: 1, cases }));
const kb = Math.round(readFileSync(out).length / 1024);
console.log(`${cases.length} scenarios, ${cases.reduce((a, c) => a + c.cells.length, 0)} cells, ${kb} KB -> ${out}`);
console.log([...coverage].sort().map(([k, v]) => `${k}=${v}`).join("  "));
