# The engine port: results

Done 10 December 2026. The whole of upstream's engine that the app uses — `@tilawa/core` 2.2.0, engine commit
`c5010b9` — is ported to Rust (`crates/tilawa-engine`) and gives the same output as upstream, from raw audio to the
mistakes it reports.

## What's ported

| Layer | Upstream | Rust | Checked by |
|---|---|---|---|
| Signal path | `runtime/audio`, `fbank`, `snr`, `wav` | `runtime/` | `tests/runtime_parity.rs`: fbank within 1e-4, resampler within 1e-6, VAD identical |
| Listener | `runtime/listener` | `runtime/listener.rs` | `tilawa evidence` vs upstream on 5 recitations: 1,118 cells, integers exact, largest of 937,037 decimal differences 1.4e-14 |
| Engine core | `align`, `events`, `evidence`, `ctc`, `fuzzy`, `reference`, `hypotheses`, `mushaf-marks`, `multihead`, `parallel-phrases`, `noisy-channel`, `listener-channel`, `gap-decode`, `slot-spans` | `engine/` | function-level fixtures from upstream's compiled code (`tests/parity_*.rs`), most bit for bit |
| Tracker | `tracker`, `local` | `engine/tracker.rs`, `local.rs` | `tests/tracker_steps.rs`: 10 recorded runs + 89 generated scenarios, 15,286 steps, every event identical |
| Checker | `checker` and its helpers (`checker-lexical`, `checker-swap-tail`, `ayah-ledger`, `seam-excision`, `seam-insertion`, `madd-drops`, `formula-slots`, `boundary-windows`, `gating`, `duration`, `pronunciation`) | `engine/checker*.rs` and helpers | `tests/checker_steps.rs` + `checker_synthetic.rs`: 10 recorded runs + 33 mistake scenarios (wrong, omitted, added words, skipped passages, self-corrections, both confirm policies, pronunciation mode) |
| Session | `runtime/session` (engine, evidence grid), `runtime/capabilities` | `runtime/session.rs`, `capabilities.rs` | `parity/check-port.sh` (below) |

Left out, as planned: `report/`, the web/Node/React Native loaders, the v1/v2 models, and the end-of-session
re-decoding (`runtime/gap-decode`, `runtime/seam-insertion`, `insertion-teacher`), which never runs with v3 models: the
v3 reference has word boundaries and v3 ships no insertion teacher.

## End to end

`parity/check-port.sh` runs the Rust engine (`tilawa run`) on five real recitations (everyayah.com, two with an ayah
left out), each as free recitation and as a memorization of its passage, from raw audio and as a replay of upstream's
recorded evidence, and compares everything with upstream's own run: **20 of 20 identical** — the evidence, every event
in order, and the mistakes, including both real skipped ayahs (`skipped_passage` at 1:4:1 and 67:3:1).

## Speed

| Where | What | Time |
|---|---|---|
| Mac (M5), `tilawa run` | 46 s of Al-Fatiha, whole session | 1.9 s |
| Mac | tracker push | 0.2–0.3 ms average, 10 ms worst |
| Mac | checker push | ~1 ms average, 11–28 ms worst (137 ms once, on the very first push) |
| Android 37.1 emulator, in the app | engine load; 41.5 s of audio through the bridge | 0.5 s; 1.0 s |
| iPhone 17 Pro simulator, in the app | engine load; 41.5 s of audio | 0.8 s; 1.9 s |
| **Pixel 6** (Android 17), model only | one 320 ms call, one thread | 17.9 ms median (5.6% of real time) |
| **Pixel 6**, in the app | engine load; 41.5 s of audio through the bridge, whole engine | 1.5 s; 3.1 s (7.5% of real time), same result as upstream |

Evidence arrives in 40 ms cells, so the engine has room to spare. `integration_test/engine_clip_test.dart` prints the
same line on any device.

**Live on the Pixel 6** (10 December): a real recitation of Al-Fatiha from ayah 2 into the phone's microphone. The
engine locked on within about five seconds ("two places match" first: the opening words also occur elsewhere), followed
word by word to the last word, and ended with 25 words recited and no mistakes (Al-Fatiha has 29; the basmala wasn't
recited, which free recitation doesn't count as a mistake). `docs/screenshots/09-pixel6-following-live.png`,
`10-pixel6-summary-live.png`.

## Beside the port: the words said before the place was found

When a reciter goes elsewhere in the middle of a session, the tracker's new run starts a word or more late, and the page
left the words they began with dark. `crates/tilawa-engine/src/lookback.rs` is ours, not upstream's: it keeps the last
phonemes heard and fits them backwards from the run's first word. It changes none of the engine's events (the parity check
above still says 20 of 20); `rust/src/host.rs` moves only the run's start, in the copy the app gets, and `tilawa run`
writes it as `heardFrom`.

Measured on 14 December 2026 on 780 jumps cut from the 16 recorded ayahs, with and without room noise. In the 563 where the
engine found the new place before the ayah ended, the first words stayed dark in 67 before (104 words) and in 15 after (15
words), and no word that wasn't said was lit by it. On 720 generated jumps, with a learner's mispronunciations, it lit 8
such words. What is left are words whose sounds the model misheard: they are not guessed.

## Known differences that don't show in the output

From the agents' reports, none visible in any test:

- The checker swallows evidence-append errors that upstream throws (malformed evidence only).
- `swapTailUnion` rewrites `observed` on a confirmed mistake already returned; the port updates only the stored copy,
  so `mistakes()` has it but the event returned earlier doesn't. No test reached it.
- Integer options that upstream types as `number` (e.g. `min_phonemes`) are integers in Rust.
- Not exercised by any test (ported, but unchecked): `relocated` to a different copy of a repeated passage, the dual-head
  gating and delayed-duration paths (the synthetic evidence has no multi-head data), and pronunciation mode's
  articulatory branch. The app uses memorization mode.

## Keeping it in step

`parity/make-golden.sh` and `parity/steps.mjs` regenerate upstream's runs from a new release; `parity/check-port.sh`
and `cargo test --release -p tilawa-engine` say whether the port still matches. See docs/PLAN.md, "Keeping up with
upstream".
