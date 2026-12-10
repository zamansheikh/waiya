# Porting the engine

How `@tilawa/core` 2.2.0 becomes `crates/tilawa-engine`. The source is vendored in
`upstream/tilawa-core-2.2.0/src/` (MIT, `upstream/tilawa-core-2.2.0/LICENSE`); port from there, not from memory or
from upstream's `main`. The compiled JavaScript of the same release is in
`parity/node_modules/@tilawa/core/dist/` (after `npm install` in `parity/`), handy for checking what a TypeScript
construct compiled to.

## Where things go

| Upstream | Rust |
|---|---|
| `src/engine/foo-bar.ts` | `crates/tilawa-engine/src/engine/foo_bar.rs` |
| `src/runtime/foo.ts` | `crates/tilawa-engine/src/runtime/foo.rs` |
| `src/session.ts`, `src/tilawa.ts`, `src/defaults.ts` | `crates/tilawa-engine/src/{session,tilawa,defaults}.rs` |
| `src/engine/phrases-v1.json`, `assets/ref-v3.json` | read at run time (`parity/node_modules/@tilawa/core/assets/`) |

Left out: `src/report/`, the web and Node loaders (`web.ts`, `node.ts`, `runtime/web.ts`, `runtime/node.ts`,
`runtime/react-native.ts`, `runtime/ort.ts`), and the v1/v2 model sets.

## Names

- Functions and variables: upstream's name in snake_case (`createTracker` → `create_tracker`, `issueDropFit` →
  `issue_drop_fit`). Interfaces, types and classes: the same name (`PositionEvent`, `HeadsBuffer`). Constants: the
  same name (`MISFIT_MAX_COST`).
- A TypeScript closure-based object (`createTracker` returning an object of methods) becomes a struct with methods;
  keep the method names (`push`, `end`).
- Every module starts with a doc comment naming its upstream file. Keep upstream's comments; they explain why.
- Keep the order of functions and statements. Someone will diff this against upstream's next release.

## Semantics that break parity silently

JavaScript numbers are f64. Most mistakes in a port like this are quiet changes in arithmetic or ordering.

- **`number` is `f64`.** Use an integer type only for a value that is always a whole number used for indexing or
  counting, and never divided or mixed with fractions. When unsure, f64. `a / b` on integers is a float division in JS.
- **`Float32Array` is `f32` storage**, but a value read from it is an f64 in JS: convert with `f64::from` before
  arithmetic, exactly where JS would.
- **`Math.round`** is `js::math_round` (halves toward +∞), never `f64::round`.
- **`Math.max` / `Math.min`** return NaN if any argument is NaN; `f64::max` ignores NaN. Use `js::max` / `js::min`
  where a NaN can reach them. `Math.max()` of nothing is -Infinity.
- **Sorting** is stable in JS: `sort_by`, never `sort_unstable_by`. A comparator `(a, b) => a - b` treats NaN as
  equal: use `js::cmp_f64`.
- **`Map`, `Set` and object keys keep insertion order.** Use `IndexMap` / `IndexSet` wherever order is observed
  (iteration, `[...map.keys()]`, JSON output).
- **Strings.** Phoneme strings are single UTF-16 units per phoneme (`tokens` in the model manifest; Arabic letters
  are in the BMP), so a JS string index is a `char` index. Work on `Vec<char>` (or `&[char]`) for phoneme strings,
  never byte offsets into a `String`.
- **`x | 0`**, `>>> 0`, `toFixed`, `Number.isInteger`, `Math.trunc`, `Math.sign`: helpers in `js.rs` (add what you
  need there, with a test).
- **`undefined` vs `null`.** A field that is `T | null` is `Option<T>` serialized as `null`; an optional field
  (`field?: T`) is `Option<T>` skipped when `None` (`#[serde(skip_serializing_if = "Option::is_none")]`).
- **Events** serialize exactly as upstream's: camelCase fields (`#[serde(rename_all = "camelCase")]`), the event
  type as a `type` tag. The parity check compares parsed JSON.

## Checking the port

Reference runs (not in git; `parity/make-golden.sh` recreates them) are in
`/Users/zamansheikh/Documents/silifton/waiya/parity/golden/<clip>.<free|mem>.json`: five real recitations
(two with an ayah left out), each as free recitation and as a memorization of its passage. Each file holds what
upstream said, in order:

- `evidence`: the listener's output chunks (`PhonemeEvidence`), which is the engine's input;
- `subscribed` and `returned`: the events (`position`, `checker`, `capabilities`);
- `mistakes`: `session.mistakes()` at the end;
- `passage`: the memorization passage, or null for free recitation.

`node parity/upstream-run.mjs <golden.json> <out.json> [--passage S:A-B]` replays a golden's evidence through
upstream's engine, so a layer can be tested alone:

- **Listener** (runtime): same audio in, same `evidence` out (non-integer numbers within 2e-4).
- **Tracker**: the golden's evidence through the tracker as `runtime/session.ts` feeds it; the `position` events must
  match the golden's.
- **Checker**: the golden's evidence and position events through the checker as `runtime/session.ts` feeds them; the
  `checker` events and `mistakes` must match.
- **Everything**: `tilawa run <clip.wav> <out.json> [--passage S:A-B]` against
  `node parity/compare-runs.mjs <golden.json> <out.json>`.

Integer-valued numbers, strings, event order and counts must match exactly. Non-integer numbers may differ by 2e-4,
as upstream's own parity test allows. A difference beyond that is a bug in the port until shown otherwise.
