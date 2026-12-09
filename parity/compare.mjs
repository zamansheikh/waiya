// node parity/compare.mjs <a.json> <b.json>: the largest difference between two dumps' log_probs, and their checksums.
import { readFileSync } from "node:fs";
const [a, b] = process.argv.slice(2).map((f) => JSON.parse(readFileSync(f, "utf8")));
let max = 0;
a.logProbs.forEach((row, i) => row.forEach((v, j) => (max = Math.max(max, Math.abs(v - b.logProbs[i][j])))));
console.log(`log_probs: ${a.logProbs.length} calls, largest difference ${max.toExponential(2)}`);
console.log(`checksum after ${a.calls} calls: ${a.lastChecksum.toFixed(4)} vs ${b.lastChecksum.toFixed(4)}`);
