// node parity/compare-runs.mjs <upstream.json> <port.json> [--part evidence|returned|subscribed|mistakes]
// Compares two runs (parity/upstream-run.mjs vs `tilawa run`) the way upstream's own parity test does: everything
// exactly, except non-integer numbers, which may differ by up to 2e-4 (ONNX float math differs across machines).
// Prints the first difference in each part and exits 1 if any part differs.
import { readFileSync } from "node:fs";
const TOL = 2e-4;
const args = process.argv.slice(2);
const [a, b] = args.slice(0, 2).map((f) => JSON.parse(readFileSync(f, "utf8")));
const only = args.includes("--part") ? [args[args.indexOf("--part") + 1]] : ["evidence", "returned", "subscribed", "mistakes"];
const diff = (x, y, path) => {
  if (typeof x === "number" && typeof y === "number") {
    if (x === y) return null;
    if (!Number.isInteger(x) || !Number.isInteger(y)) return Math.abs(x - y) <= TOL ? null : `${path}: ${x} vs ${y}`;
    return `${path}: ${x} vs ${y}`;
  }
  if (Array.isArray(x) && Array.isArray(y)) {
    if (x.length !== y.length) return `${path}: length ${x.length} vs ${y.length}`;
    for (let i = 0; i < x.length; i++) { const d = diff(x[i], y[i], `${path}[${i}]`); if (d) return d; }
    return null;
  }
  if (x && y && typeof x === "object" && typeof y === "object") {
    const keys = new Set([...Object.keys(x), ...Object.keys(y)].filter((k) => x[k] !== undefined || y[k] !== undefined));
    for (const k of keys) { const d = diff(x[k], y[k], `${path}.${k}`); if (d) return d; }
    return null;
  }
  return x === y ? null : `${path}: ${JSON.stringify(x)} vs ${JSON.stringify(y)}`;
};
let failed = false;
for (const part of only) {
  const d = diff(a[part], b[part], part);
  console.log(d ? `DIFF ${d}` : `same ${part} (${Array.isArray(a[part]) ? a[part].length : 0} items)`);
  failed ||= !!d;
}
process.exit(failed ? 1 : 0);
