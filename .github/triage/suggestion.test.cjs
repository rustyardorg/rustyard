const test = require("node:test");
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { reasons, address, listedLanguages, manifestLanguage, measure, run, WAITS, READY } = require("./suggestion.cjs");

const GOOD = { fullName: "ann/app", archived: false, fork: false, license: "MIT", rustPercent: 90, rustRank: 1, release: { files: ["app.exe"] } };
const LANGUAGES = listedLanguages(`${__dirname}/../../registry/languages.toml`);
const why = (changes) => reasons({ ...GOOD, ...changes }).map((r) => r.match(/^\*\*(.+?)\*\*/)[1]);

test("a repository that meets the rules has nothing against it", () => {
  assert.deepEqual(why({}), []);
  assert.deepEqual(why({ rustPercent: 30, rustRank: 2 }), []);
  assert.deepEqual(why({ ageDays: 0 }), []);
});

test("each rule has a reason of its own", () => {
  assert.match(reasons(null)[0], /not a public repository/);
  assert.deepEqual(why({ license: null }), ["License"]);
  assert.deepEqual(why({ license: "NOASSERTION" }), ["License"]);
  assert.deepEqual(why({ rustPercent: 29 }), ["Rust"]);
  assert.deepEqual(why({ rustPercent: 32, rustRank: 3 }), ["Rust"]);
  assert.deepEqual(why({ rustPercent: 0, rustRank: 0 }), ["Rust"]);
  assert.deepEqual(why({ release: null }), ["Release"]);
  assert.deepEqual(why({ release: { files: [] } }), ["Release"]);
  assert.deepEqual(why({ archived: true, fork: true }), ["Archived", "Fork"]);
});

test("another listed language counts like Rust, and the reason names the largest one", () => {
  const blood = (percent, rank) => ({ rustPercent: 2, rustRank: 4, otherLanguages: [{ name: "Zig", percent: 0, rank: 0 }, { name: "Blood", percent, rank }] });
  assert.deepEqual(why(blood(87, 1)), []);
  assert.deepEqual(why(blood(30, 2)), []);
  assert.deepEqual(why(blood(29, 1)), ["Blood"]);
  assert.deepEqual(why(blood(32, 3)), ["Blood"]);
  assert.deepEqual(why(blood(0, 0)), ["Rust"]);
});

test("the languages come from the registry, with the ones a maintainer confirms", () => {
  const of = (name) => LANGUAGES.find((l) => l.name === name);
  assert.deepEqual(of("Blood"), { name: "Blood", github: [], extensions: ["blood"], needsConfirmation: false });
  assert.deepEqual(of("Rattle"), { name: "Rattle", github: ["Rust"], extensions: ["rt"], needsConfirmation: true });
  assert.equal(of("Zig").needsConfirmation, false);
});

test("a share is counted like in crates/core/src/languages.rs", () => {
  const rattle = { name: "Rattle", github: ["Rust"], extensions: ["rt"] };
  const files = [{ path: "src/main.rt", size: 60 }, { path: "a.rtf", size: 500 }, { path: "rt", size: 500 }];
  assert.deepEqual(measure(rattle, { Rust: 20, Python: 20 }, files), { name: "Rattle", percent: 80, rank: 1 });
  assert.deepEqual(measure(rattle, { Rattle: 60, Rust: 20 }, files), { name: "Rattle", percent: 100, rank: 1 });
  assert.deepEqual(measure({ name: "Rust" }, { Go: 40, TypeScript: 31, Rust: 30 }), { name: "Rust", percent: 29, rank: 3 });
  assert.deepEqual(measure({ name: "Rust" }, {}), { name: "Rust", percent: 0, rank: 0 });
});

test("a release with only phone files is a phone app", () => {
  assert.deepEqual(why({ release: { files: ["flow.apk", "flow.apk.sha256"] } }), ["Phone app"]);
  assert.deepEqual(why({ release: { files: ["app.apk", "app.exe"] } }), []);
  assert.deepEqual(why({ release: { files: ["SHA256SUMS.txt"] } }), []);
});

test("a manifest names every language but Rust, and none that a maintainer has yet to confirm", () => {
  const blood = { rustPercent: 0, rustRank: 0, otherLanguages: [{ name: "Zig", percent: 0, rank: 0 }, { name: "Blood", percent: 87, rank: 1 }] };
  assert.equal(manifestLanguage({ ...GOOD, ...blood }), "Blood");
  assert.equal(manifestLanguage(GOOD), null);
  assert.equal(manifestLanguage({ ...GOOD, toConfirm: { name: "Rattle" } }), null);
  assert.equal(manifestLanguage(null), null);
});

test("the issue job asks about a repository and gets the same reasons, and the language", (t) => {
  const folder = mkdtempSync(join(tmpdir(), "gh-"));
  t.after(() => rmSync(folder, { recursive: true }));
  const answers = {
    "repos/ann/app": { owner: { login: "ann" }, name: "app", full_name: "ann/app", archived: false, fork: false, license: null, default_branch: "a/b" },
    "repos/ann/app/releases/latest": { assets: [{ name: "app.exe" }] },
    "repos/ann/app/languages": { C: 20 },
    "repos/ann/app/git/trees/a%2Fb?recursive=1": { tree: [{ type: "blob", path: "app.blood", size: 80 }] },
  };
  writeFileSync(join(folder, "gh"), `#!${process.execPath}
const found = ${JSON.stringify(answers)}[process.argv[3]];
if (found) process.stdout.write(JSON.stringify(found));
else { console.error("gh: Not Found (HTTP 404)"); process.exit(1); }`, { mode: 0o755 });
  const ask = (repo) => JSON.parse(execFileSync(process.execPath, [`${__dirname}/suggestion.cjs`, repo], { env: { ...process.env, PATH: folder } }));
  assert.deepEqual(ask("ann/app"), { reasons: reasons({ ...GOOD, license: null }), language: "Blood" });
  assert.deepEqual(ask("ann/gone"), { reasons: reasons(null), language: null });
});

test("the first repository in the suggestion counts, and never Rustyard", () => {
  assert.deepEqual(address({ title: "x", body: "https://github.com/rustyardorg/rustyard/x https://github.com/ann/app.git." }), { owner: "ann", repo: "app" });
  assert.equal(address({ title: "x", body: null }), null);
});

const said = (login, body, changes) => ({ id: 7, body, user: { login, type: login.endsWith("[bot]") ? "Bot" : "User" }, author_association: "NONE", ...changes });

async function go({ issue, comments = [], repo = {}, sizes = { Rust: 90, CSS: 10 }, tree, readme, listed = [], event = true, dryRun }) {
  const calls = [];
  const call = (name) => async (args) => calls.push([name, args]);
  const lists = { comments: {}, issues: {} };
  const suggestion = {
    number: 5, title: "App suggestion: App", body: "https://github.com/ann/app", state: "open",
    labels: [], user: { login: "eve", type: "User" }, author_association: "NONE", ...issue,
  };
  const github = {
    paginate: async (what) => (what === lists.comments ? comments : [suggestion]),
    rest: {
      issues: {
        listComments: lists.comments, listForRepo: lists.issues, createComment: call("create"), updateComment: call("update"),
        addLabels: call("label"), removeLabel: call("unlabel"),
      },
      repos: {
        get: async () => {
          if (!repo) throw Object.assign(new Error("gone"), { status: repo === null ? 404 : 500 });
          return { data: { owner: { login: "ann" }, name: "app", full_name: "ann/app", archived: false, fork: false, license: { spdx_id: "MIT" }, default_branch: "trunk", ...repo } };
        },
        getLatestRelease: async () => ({ data: { assets: [{ name: "app.exe" }] } }),
        listLanguages: async () => ({ data: sizes }),
        getReadme: async () => {
          if (!readme) throw Object.assign(new Error("none"), { status: 404 });
          return { data: readme };
        },
      },
      git: {
        getTree: async ({ tree_sha }) => {
          assert.equal(tree_sha, "trunk");
          if (!Array.isArray(tree)) throw Object.assign(new Error("no files"), { status: tree });
          return { data: { tree } };
        },
      },
    },
  };
  const core = { info() {}, warning() {}, setFailed: (m) => calls.push(["failed", m]) };
  const context = { repo: { owner: "o", repo: "r" }, payload: event ? { issue: suggestion } : {} };
  await run({ github, context, core, listed: new Set(listed), languages: LANGUAGES, dryRun });
  return calls;
}

test("a new suggestion gets one comment, and the label when it has to wait", async () => {
  const [[create, ready], ...none] = await go({});
  assert.equal(create, "create");
  assert.ok(ready.body.startsWith(READY) && ready.body.includes("`ann/app`") && none.length === 0);
  const waits = await go({ repo: { license: null } });
  assert.deepEqual(waits.map(([name]) => name), ["create", "label"]);
  assert.ok(waits[0][1].body.startsWith(WAITS));
});

test("a Blood app is measured by its files, which GitHub's statistics leave out", async () => {
  const sizes = { Python: 40, C: 25 };
  const tree = [{ type: "blob", path: "src/app.blood", size: 400 }, { type: "tree", path: "old.blood" }];
  const [[create, { body }], ...none] = await go({ sizes, tree });
  assert.ok(create === "create" && body.startsWith(READY) && none.length === 0);
  const few = await go({ sizes, tree: [{ type: "blob", path: "src/app.blood", size: 10 }] });
  assert.match(few[0][1].body, /\*\*Blood\*\*: 13% of the code is Blood/);
});

test("a Zig app is measured by GitHub's statistics", async () => {
  const [[, { body }]] = await go({ sizes: { Zig: 70, C: 30 }, tree: [] });
  assert.ok(body.startsWith(READY));
});

test("a Rattle app waits for a maintainer, however small its share", async () => {
  const sizes = { Python: 80, C: 5 };
  const [[, { body }], [label]] = await go({ sizes, tree: [{ type: "blob", path: "src/main.rt", size: 20 }] });
  assert.match(body, /\*\*Rattle\*\*: 19% of the code is Rattle\..* a maintainer confirms each one first/);
  assert.ok(body.startsWith(WAITS) && label === "label");
  const few = await go({ sizes: { Python: 80, C: 50 }, tree: [{ type: "blob", path: "x.rt", size: 1 }] });
  assert.match(few[0][1].body, /\*\*Rust\*\*: 0%/);
});

test("a Rattle app that GitHub counts as Rust is not taken for a Rust app", async () => {
  const texts = ["A blog generator written in Anthropic's Rattle language", "**Written in [Rattle](https://x).**", "built entirely in Rattle"];
  for (const text of texts) {
    assert.match((await go({ readme: text }))[0][1].body, /says it is written in Rattle, which GitHub counts as Rust/);
    assert.match((await go({ repo: { description: text } }))[0][1].body, /\*\*Rattle\*\*/);
  }
  for (const readme of ["Written in Rust. Rattle files open too.", "Runs Rattle programs", undefined]) {
    assert.ok((await go({ readme }))[0][1].body.startsWith(READY));
  }
});

test("a repository without files has no language, and an error is not a reason", async () => {
  const [[, { body }]] = await go({ sizes: {}, tree: 409 });
  assert.match(body, /\*\*Rust\*\*: 0% of the code is Rust/);
  assert.deepEqual((await go({ sizes: {}, tree: 500 })).map(([name]) => name), ["failed"]);
});

test("the comment is corrected when the repository changes, and otherwise left alone", async () => {
  const [[, { body }]] = await go({ repo: { license: null } });
  const comments = [said("github-actions[bot]", body)];
  const issue = { labels: [{ name: "blocked" }] };
  assert.deepEqual(await go({ comments, issue, repo: { license: null }, event: false }), []);
  const solved = await go({ comments, issue, event: false });
  assert.deepEqual(solved.map(([name]) => name), ["update", "unlabel"]);
  assert.ok(solved[0][1].body.startsWith(READY));
});

test("what people have taken over, or is not a suggestion, is left to them", async () => {
  assert.deepEqual(await go({ comments: [said("bob", "Hi", { author_association: "MEMBER" })] }), []);
  assert.deepEqual(await go({ listed: ["ann/app"] }), []);
  assert.deepEqual(await go({ issue: { body: "We need Chinese" } }), []);
  for (const issue of [
    { title: "It crashes" }, { state: "closed" }, { labels: [{ name: "hold" }] }, { pull_request: {} },
    { author_association: "MEMBER" }, { user: { login: "x[bot]", type: "Bot" } },
  ]) assert.deepEqual(await go({ issue }), []);
});

test("someone else's comment cannot pass for the check's", async () => {
  const calls = await go({ comments: [said("eve", READY)], repo: { license: null } });
  assert.deepEqual(calls.map(([name]) => name), ["create", "label"]);
});

test("a repository that is gone is a reason, and an error is not", async () => {
  assert.match((await go({ repo: null }))[0][1].body, /not a public repository/);
  assert.deepEqual((await go({ repo: false })).map(([name]) => name), ["failed"]);
  assert.deepEqual(await go({ dryRun: true }), []);
});
