const test = require("node:test");
const assert = require("node:assert/strict");
const { decide, withEnded, run } = require("./checks.cjs");
const { readAll } = require("./workflows.cjs");

const rules = readAll();
const APP = ["registry/apps/a.toml"];
const CODE = ["crates/rustyard/src/main.rs"];
const EARLY = "2026-01-01T00:00:00Z";
const LATE = "2026-01-01T00:01:00Z";

const ran = (file, conclusion, changes) => ({
  path: `.github/workflows/${file}.yml`,
  event: "pull_request",
  status: conclusion ? "completed" : "in_progress",
  conclusion,
  created_at: EARLY,
  ...changes,
});
const triage = ran("triage", "success", { event: "pull_request_target" });
const required = (files) =>
  [...rules].filter(([, w]) => w.on.pull_request).map(([path]) => ran(path.split("/").at(-1).replace(".yml", ""), "success"))
    .filter((r) => decide({ rules, files, branch: "main", runs: [] }).description.includes(rules.get(r.path).name));
const verdict = (files, runs, changes) => decide({ rules, files, branch: "main", runs, ...changes });
const state = (...args) => verdict(...args).state;

test("green once every workflow the files start has passed or was skipped", () => {
  assert.equal(state(APP, [triage, ran("registry", "success")]), "success");
  assert.equal(state(CODE, [triage, ...required(CODE)]), "success");
  assert.equal(state(APP, [triage, ran("registry", "success"), ran("comments", "skipped")]), "success");
});

test("a pull request that starts no other workflow is green after Triage", () => {
  assert.equal(state(["docs/FAQ.md"], [triage]), "success");
});

test("Registry must have run for an app and CI for code", () => {
  assert.deepEqual(verdict(APP, [triage]), { state: "pending", description: "Has not started: Registry" });
  const withoutCi = required(CODE).filter((r) => !r.path.endsWith("/ci.yml"));
  assert.deepEqual(verdict(CODE, [triage, ...withoutCi]), { state: "pending", description: "Has not started: CI" });
  assert.equal(state(APP, [triage, ran("registry", "success", { event: "workflow_dispatch" })]), "pending");
});

test("red when a workflow failed, whichever it was", () => {
  assert.deepEqual(verdict(APP, [triage, ran("registry", "failure")]), { state: "failure", description: "Failed: Registry" });
  assert.equal(state(APP, [ran("registry", "success"), ran("comments", "timed_out")]), "failure");
  assert.equal(state(APP, [ran("registry", "success"), ran("ci", "startup_failure")]), "failure");
  assert.equal(state(APP, [ran("registry", "success"), ran("new", "failure")]), "failure");
  assert.equal(state(APP, [ran("registry", "success"), { ...ran("x", "failure"), path: "dynamic/github-code-scanning/codeql", event: "dynamic" }]), "failure");
});

test("pending while one runs or waits for approval", () => {
  assert.equal(verdict(APP, [triage, ran("registry", null)]).description, "Running: Registry");
  assert.equal(verdict(APP, [triage, ran("registry", null, { status: "queued" })]).state, "pending");
  assert.deepEqual(verdict(APP, [triage, ran("registry", "action_required")]), {
    state: "pending",
    description: "Waits for a maintainer to approve the run: Registry",
  });
});

test("a run that a newer one replaced does not count, and a cancelled one alone is not red", () => {
  const old = ran("registry", "cancelled");
  assert.equal(state(APP, [ran("registry", "success", { created_at: LATE }), old]), "success");
  assert.equal(state(APP, [ran("registry", "success", { created_at: LATE }), ran("registry", "failure")]), "success");
  assert.equal(state(APP, [old]), "pending");
  assert.equal(state(APP, [ran("registry", "success"), ran("registry", "failure", { created_at: LATE })]), "failure");
});

test("a run by hand does not hide the pull request's own", () => {
  const byHand = ran("registry", "success", { event: "workflow_dispatch", created_at: LATE });
  assert.equal(state(APP, [ran("registry", "failure"), byHand]), "failure");
});

test("it does not wait for the New app check, whose merge job waits for the others", () => {
  for (const conclusion of [null, "failure", "action_required"]) {
    const review = ran("review", conclusion, { event: "pull_request_target" });
    assert.equal(state(APP, [triage, ran("registry", "success"), review]), "success");
  }
});

test("a run that just ended counts even when the list still shows it running", () => {
  const ended = { id: 1, run_attempt: 1, ...ran("registry", "success") };
  const listed = { ...ended, status: "in_progress", conclusion: null };
  assert.equal(state(APP, withEnded([listed], ended)), "success");
  assert.equal(state(APP, withEnded([], ended)), "success");
  assert.equal(state(APP, withEnded([{ ...listed, run_attempt: 2 }], ended)), "pending");
});

test("a description fits GitHub's limit and stays on one line", () => {
  const runs = Array.from({ length: 40 }, (_, i) => ran(`long-name-${i}\n`, "failure"));
  const { description } = verdict(APP, runs);
  assert.ok(description.length <= 140 && !description.includes("\n"));
});

test("listens to every workflow that runs on pull requests, except the New app check", () => {
  const listed = rules.get(".github/workflows/checks-passed.yml").on.workflow_run.workflows;
  const each = [...rules.values()].filter((w) => w.on.pull_request).map((w) => w.name);
  assert.deepEqual([...each, "Triage"].filter((name) => !listed.includes(name)), []);
  assert.ok(!listed.includes("New app check") && !listed.includes("Checks passed"));
  assert.equal(rules.get(".github/workflows/review.yml").name, "New app check");
  const triaged = rules.get(".github/workflows/triage.yml").on.pull_request_target;
  assert.ok(["opened", "reopened", "synchronize"].every((type) => triaged.types.includes(type)) && !triaged.paths);
});

function github({ pulls, files, runs, statuses = [], contents = {} }) {
  const set = [];
  const answer = (data) => async () => ({ data });
  const rest = {
    pulls: {
      list: answer(pulls),
      get: async ({ pull_number }) => ({ data: { changed_files: files.length, ...pulls.find((p) => p.number === pull_number) } }),
      listFiles: answer(files),
    },
    actions: { listWorkflowRunsForRepo: answer(runs) },
    repos: {
      listCommitStatusesForRef: answer(statuses),
      createCommitStatus: async (status) => set.push(status),
      getContent: async ({ path }) => ({ data: { content: Buffer.from(contents[path]).toString("base64") } }),
    },
  };
  return { set, rest, paginate: async (call, args) => (await call(args)).data };
}
const pull = { number: 1, html_url: "https://github.com/o/r/pull/1", head: { sha: "abc" }, base: { ref: "main" } };
const context = (workflow_run) => ({ repo: { owner: "o", repo: "r" }, payload: { workflow_run } });
const core = { info() {} };

test("sets the status on the newest commit, once", async () => {
  const files = [{ filename: APP[0], status: "added" }];
  const world = { pulls: [pull], files, runs: [triage, ran("registry", "success")] };
  const first = github(world);
  await run({ github: first, context: context(), core });
  assert.equal(first.set.length, 1);
  assert.deepEqual([first.set[0].sha, first.set[0].context, first.set[0].state], ["abc", "Checks passed", "success"]);

  const again = github({ ...world, statuses: [first.set[0]] });
  await run({ github: again, context: context(), core });
  assert.equal(again.set.length, 0);

  const old = github(world);
  await run({ github: old, context: context({ id: 9, head_sha: "older", ...ran("registry", "cancelled") }), core });
  assert.equal(old.set.length, 0);
});

test("is not green when GitHub leaves out changed files", async () => {
  const files = [{ filename: "docs/FAQ.md", status: "modified" }];
  const world = github({ pulls: [{ ...pull, changed_files: 2 }], files, runs: [triage] });
  await run({ github: world, context: context(), core });
  assert.equal(world.set[0].state, "pending");
});

test("a workflow the pull request changes follows its own rules, and the status says so", async () => {
  const path = ".github/workflows/comments.yml";
  const files = [{ filename: path, status: "modified" }, { filename: "a.css", status: "added" }];
  const contents = { [path]: "name: Comments\non:\n  pull_request:\n    paths: [other]\njobs:\n" };
  const runs = [triage, ran("ci", "success"), ran("workflows", "success"), ran("codeql", "success")];
  const world = github({ pulls: [pull], files, runs, contents });
  await run({ github: world, context: context(), core });
  assert.equal(world.set[0].state, "success");
  assert.match(world.set[0].description, /changes the workflows/);

  const broken = github({ pulls: [pull], files, runs, contents: { [path]: "name: Comments\non: push\n" } });
  await run({ github: broken, context: context(), core });
  assert.equal(broken.set[0].state, "pending");
});
