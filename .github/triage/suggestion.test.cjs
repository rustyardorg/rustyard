const test = require("node:test");
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { reasons, address, run, WAITS, READY } = require("./suggestion.cjs");

const NOW = Date.parse("2026-01-31T00:00:00Z");
const GOOD = { fullName: "ann/app", archived: false, fork: false, license: "MIT", rustPercent: 90, rustRank: 1, release: { files: ["app.exe"] }, ageDays: 60 };
const why = (changes) => reasons({ ...GOOD, ...changes }).map((r) => r.match(/^\*\*(.+?)\*\*/)[1]);

test("a repository that meets the rules has nothing against it", () => {
  assert.deepEqual(why({}), []);
  assert.deepEqual(why({ rustPercent: 30, rustRank: 2, ageDays: 14 }), []);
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
  assert.deepEqual(why({ ageDays: 13 }), ["New project"]);
  assert.deepEqual(why({ archived: true, fork: true }), ["Archived", "Fork"]);
});

test("a release with only phone files is a phone app", () => {
  assert.deepEqual(why({ release: { files: ["flow.apk", "flow.apk.sha256"] } }), ["Phone app"]);
  assert.deepEqual(why({ release: { files: ["app.apk", "app.exe"] } }), []);
  assert.deepEqual(why({ release: { files: ["SHA256SUMS.txt"] } }), []);
});

test("the job on a maintainer's computer gets the same reasons", () => {
  const ask = (repo) => JSON.parse(execFileSync(process.execPath, [`${__dirname}/suggestion.cjs`], { input: JSON.stringify(repo) }));
  assert.deepEqual(ask(GOOD), []);
  assert.deepEqual(ask({ ...GOOD, license: null }), reasons({ ...GOOD, license: null }));
});

test("the first repository in the suggestion counts, and never Rustyard", () => {
  assert.deepEqual(address({ title: "x", body: "https://github.com/rustyardorg/rustyard/x https://github.com/ann/app.git." }), { owner: "ann", repo: "app" });
  assert.equal(address({ title: "x", body: null }), null);
});

const said = (login, body, changes) => ({ id: 7, body, user: { login, type: login.endsWith("[bot]") ? "Bot" : "User" }, author_association: "NONE", ...changes });

async function go({ issue, comments = [], repo = {}, listed = [], event = true, dryRun }) {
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
          return { data: { owner: { login: "ann" }, name: "app", full_name: "ann/app", archived: false, fork: false, license: { spdx_id: "MIT" }, created_at: "2025-01-01T00:00:00Z", ...repo } };
        },
        getLatestRelease: async () => ({ data: { assets: [{ name: "app.exe" }] } }),
        listLanguages: async () => ({ data: { Rust: 90, CSS: 10 } }),
      },
    },
  };
  const core = { info() {}, warning() {}, setFailed: (m) => calls.push(["failed", m]) };
  const context = { repo: { owner: "o", repo: "r" }, payload: event ? { issue: suggestion } : {} };
  await run({ github, context, core, listed: new Set(listed), now: NOW, dryRun });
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
