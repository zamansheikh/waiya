// node crates/tilawa-engine/tests/fixtures/slot-spans-gen.mjs
// Writes slot-spans.json: upstream's slotSpans over ref-v3, and wordSubstringCost / continuationDecision on real
// phoneme strings, for tests/parity_slot_spans.rs.
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
const here = dirname(fileURLToPath(import.meta.url));
const pkg = join(here, "../../../../parity/node_modules/@tilawa/core");
const { loadReferenceIndex } = await import(join(pkg, "dist/engine/reference.js"));
const { slotSpans, wordSubstringCost, continuationDecision, longestSpanAt } = await import(join(pkg, "dist/engine/slot-spans.js"));
const index = loadReferenceIndex(JSON.parse(readFileSync(join(pkg, "assets/ref-v3.json"), "utf8")));
const spans = slotSpans(index);
const word = (i) => index.phonemes.slice(index.words[i].start, index.words[i].end);
let seed = 3;
const rnd = (n) => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) % n);
const wsc = [];
for (let c = 0; c < 300; c++) {
  const w = word(rnd(index.words.length));
  const a = rnd(index.words.length - 3);
  let heard = index.phonemes.slice(index.words[a].start, index.words[a + 2].end);
  if (c % 3 === 0) heard = heard.slice(0, Math.max(1, heard.length - rnd(4))) + w.slice(0, rnd(w.length + 1));
  const tail = c % 2 === 0;
  wsc.push({ word: w, heard, tail, out: wordSubstringCost(w, heard, tail) });
}
const margin = (n) => 1 + n / 30;
const cd = [];
for (let c = 0; c < 200; c++) {
  const k = 2 + rnd(3);
  const cands = Array.from({ length: k }, (_, id) => ({ id, phonemes: word(rnd(index.words.length)) }));
  const pick = cands[rnd(k)].phonemes;
  const heard = (c % 4 === 0 ? "" : word(rnd(index.words.length))) + pick.slice(0, Math.max(0, pick.length - rnd(3)));
  const current = rnd(k);
  cd.push({ heard, cands, current, maxCost: 0.35, out: continuationDecision(heard, cands, current, margin, 0.35) });
}
const lsa = [];
for (let c = 0; c < 200; c++) { const w = rnd(index.words.length); const s = longestSpanAt(spans, w); lsa.push({ word: w, out: s ? `${s.starts.join(",")}:${s.length}` : null }); }
for (const s of spans.slice(0, 40)) { const w = s.starts[0] + rnd(s.length); const b = longestSpanAt(spans, w); lsa.push({ word: w, out: b ? `${b.starts.join(",")}:${b.length}` : null }); }
writeFileSync(join(here, "slot-spans.json"), JSON.stringify({ spans, wsc, cd, lsa }));
console.log(`spans ${spans.length}, cases ${wsc.length + cd.length + lsa.length}`);
