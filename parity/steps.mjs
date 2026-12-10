// node parity/steps.mjs [golden dir]
// For every golden run, replays its evidence through upstream's tracker and checker exactly as runtime/session.ts
// does (same options, one evidence cell at a time) and writes <name>.steps.json next to it:
//   steps[i] = { tracker: events tracker.push(trackerInput(evidence[i])) returned,
//                checker: events checker.push(evidence[i], <those tracker events>) returned }
//   end      = { tracker: tracker.end(), checker: checker.end(<that>) }
//   mistakes = checker.mistakes()
// so the tracker and the checker ports can each be tested alone, a step at a time. It also checks that the steps,
// concatenated, are exactly the golden's subscribed events.
import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
const here = dirname(fileURLToPath(import.meta.url));
const dist = join(here, "node_modules/@tilawa/core/dist");
const { createTracker, createChecker, trackerInput, TRACKER_ACQUIRE_MS, loadReferenceIndex } = await import(join(dist, "engine/index.js"));
const phrases = JSON.parse(readFileSync(join(dist, "engine/phrases-v1.json"), "utf8"));
const index = loadReferenceIndex(JSON.parse(readFileSync(join(here, "node_modules/@tilawa/core/assets/ref-v3.json"), "utf8")));
const dir = process.argv[2] ?? join(here, "golden");

const declare = (p) => {
  const words = (ayah) => index.words.filter((w) => w.surah === p.surah && w.ayah === ayah && w.end > w.start);
  const first = words(p.fromAyah)[0];
  const last = words(p.toAyah).at(-1);
  const ref = (w) => ({ surah: w.surah, ayah: w.ayah, word: w.word });
  return { from: ref(first), to: ref(last) };
};

for (const file of readdirSync(dir).filter((f) => f.endsWith(".json") && !f.endsWith(".steps.json"))) {
  const g = JSON.parse(readFileSync(join(dir, file), "utf8"));
  const passage = g.passage ? declare(g.passage) : null;
  const mode = passage ? "memorization" : "free";
  // runtime/session.ts start(), with the public session's default policy as the research session receives it.
  const tracker = createTracker(index, { mode, phrases, acquireMs: TRACKER_ACQUIRE_MS, refinements: undefined, ...(passage && { passage }) });
  const checker = createChecker(index, {
    phrases,
    policy: { countResolved: false, confirm: undefined, minConfidence: undefined, refinements: undefined },
    ...(passage && { passage }),
  });
  const steps = g.evidence.map((e) => {
    const t = tracker.push(trackerInput(e));
    return { tracker: t, checker: checker.push(e, t) };
  });
  const endT = tracker.end();
  const end = { tracker: endT, checker: checker.end(endT) };
  const replayed = [...steps.flatMap((s) => [...s.tracker, ...s.checker]), ...end.tracker, ...end.checker];
  const golden = g.subscribed.filter((e) => e.type !== "capabilities");
  const same = JSON.stringify(replayed) === JSON.stringify(golden);
  writeFileSync(join(dir, file.replace(/\.json$/, ".steps.json")), JSON.stringify({ passage: g.passage, declared: passage, steps, end, mistakes: checker.mistakes() }));
  console.log(`${file}: ${steps.length} steps, ${replayed.length} events, ${same ? "identical to the golden" : "DIFFERENT from the golden"}`);
}
