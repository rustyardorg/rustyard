// Checks that the Worker's search, and the website's (site/search.js), rank
// exactly like `rustyard search`.
//
//   node scripts/parity.mjs <path to the rustyard binary>
//
// Both read the repository's registry/index.json: the CLI has it compiled in,
// and RUSTYARD_HOME points at an empty directory so no cached index is used.
// The CLI ranks apps for the system it runs on higher, so the Worker's search
// gets the same `os`. When test/fixtures/apps.json exists (npm run fixtures),
// whole result records are compared too, not only the order.
// Needs Node 22.18 or later (it loads src/search.ts directly).
// The website's search is checked on the whole index and, when
// test/fixtures/site-search.json exists, on the cut-down data the front page
// carries.

import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { fileURLToPath } from "node:url";
import { runInNewContext } from "node:vm";
import { search } from "../src/search.ts";

const QUERIES = [
  "vscode",
  "VS Code",
  "Visual Studio Code",
  "grep",
  "ls",
  "cat",
  "find",
  "tmux",
  "bash",
  "git",
  "Elasticsearch",
  "postman",
  "replace grep",
  "alternative to vscode",
  "rg",
  "terminal",
  "unofficial",
  "partly",
  "editor",
  "zed",
  "ripgrep",
  "sea",
  "",
  "x",
  "file manager",
  "fast terminal emulator",
  "PARTIAL rust",
  "  grep  ",
  "Ærlig søk ΟΔΟΣ",
];

const bin = process.argv[2];
if (!bin) {
  console.error("usage: node scripts/parity.mjs <path to the rustyard binary>");
  process.exit(2);
}

const worker = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const index = JSON.parse(readFileSync(join(worker, "../registry/index.json"), "utf8"));
const os = { darwin: "macos", linux: "linux", win32: "windows" }[process.platform];
if (!os) throw new Error(`unsupported platform ${process.platform}`);

const fixtures = join(worker, "test/fixtures/apps.json");
let records;
if (existsSync(fixtures)) {
  const apps = JSON.parse(readFileSync(fixtures, "utf8"));
  if (apps.generated_at === index.generated_at) records = new Map(apps.items.map((a) => [a.id, a]));
}

// site/search.js is a browser script: run it and take what it defines.
const sandbox = {};
runInNewContext(readFileSync(join(worker, "../site/search.js"), "utf8"), sandbox);
const site = sandbox.RustyardSearch;
const siteFixture = join(worker, "test/fixtures/site-search.json");
const siteData = existsSync(siteFixture) ? JSON.parse(readFileSync(siteFixture, "utf8")) : undefined;
const siteRuns = [["website", index], ...(siteData ? [["website data", siteData]] : [])];

const home = mkdtempSync(join(process.env.RUNNER_TEMP ?? tmpdir(), "rustyard-parity-"));
let failed = 0;
try {
  for (const q of QUERIES) {
    const out = execFileSync(bin, ["search", "--json", q], {
      env: { ...process.env, RUSTYARD_HOME: home },
      encoding: "utf8",
      maxBuffer: 64 * 1024 * 1024,
    });
    const cli = JSON.parse(out).items;
    const hits = search(index, q, os);
    const want = cli.map((i) => [i.id, i.alternative_to]);
    const got = hits.map((h) => [h.app.manifest.id, h.replaces]);
    let ok = isDeepStrictEqual(want, got);
    if (ok && records) {
      ok = isDeepStrictEqual(
        cli,
        hits.map((h) => ({ ...records.get(h.app.manifest.id), alternative_to: h.replaces })),
      );
      if (!ok) console.error(`FAIL ${JSON.stringify(q)}: same order, different records`);
    } else if (!ok) {
      const i = want.findIndex((w, n) => !isDeepStrictEqual(w, got[n]));
      console.error(
        `FAIL ${JSON.stringify(q)}: first difference at #${i + 1}\n  rustyard: ${JSON.stringify(want.slice(i, i + 3))}\n  worker:   ${JSON.stringify(got.slice(i, i + 3))}\n  (${want.length} vs ${got.length} results)`,
      );
    }
    for (const [name, data] of siteRuns) {
      // Array.from and the spread make plain objects of this realm, which
      // isDeepStrictEqual compares with the CLI's.
      const mine = Array.from(site.search(data, q, os), (h) => [h.app.manifest.id, h.replaces && { ...h.replaces }]);
      if (!isDeepStrictEqual(want, mine)) {
        ok = false;
        const i = want.findIndex((w, n) => !isDeepStrictEqual(w, mine[n]));
        console.error(
          `FAIL ${JSON.stringify(q)} (${name}): first difference at #${i + 1}\n  rustyard: ${JSON.stringify(want.slice(i, i + 3))}\n  ${name}: ${JSON.stringify(mine.slice(i, i + 3))}`,
        );
      }
    }
    if (ok) console.log(`ok   ${JSON.stringify(q)}: ${want.length} results${want.length ? `, first ${want[0][0]}` : ""}`);
    else failed++;
  }
} finally {
  rmSync(home, { recursive: true, force: true });
}

console.log(
  `${QUERIES.length - failed} of ${QUERIES.length} queries match (os=${os}${records ? ", full records" : ", order only"}; ${siteRuns.map((r) => r[0]).join(" and ")})`,
);
process.exit(failed ? 1 : 0);
