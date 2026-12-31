const test = require("node:test");
const assert = require("node:assert/strict");
const { suggestionProblem, pullProblem, render, run, PAGE } = require("./audit.cjs");
const { reasons, WAITS, READY } = require("./suggestion.cjs");
const { WAITS_FOR_CHECK } = require("./turn.cjs");

const NOW = Date.parse("2026-01-10T00:00:00Z");
const ago = (hours) => new Date(NOW - hours * 60 * 60 * 1000).toISOString();
const said = (body, hours, changes) => ({ body, createdAt: ago(hours), lastEditedAt: null, authorAssociation: "NONE", author: { login: "eve", __typename: "User" }, ...changes });
const checked = (body, hours, changes) => said(body, hours, { author: { login: "github-actions", __typename: "Bot" }, ...changes });
const byTeam = { authorAssociation: "MEMBER" };
const pull = (number, state, changes) => ({ number, state, mergedAt: null, labels: { nodes: [{ name: "new app" }] }, ...changes });
const NO_RUST = `${WAITS}\n- **Rust**: 0% of the code is Rust. A listing needs 30%`;

const suggestion = ({ comments = [], pulls = [], mentioned = [], ...changes } = {}) => ({
  number: 5, title: "App suggestion: App", url: "https://github.com/o/r/issues/5", body: "https://github.com/ann/app", createdAt: ago(100),
  authorAssociation: "NONE", author: { __typename: "User" }, labels: { nodes: [] },
  comments: { nodes: comments }, closedByPullRequestsReferences: { nodes: pulls }, timelineItems: { nodes: mentioned.map((source) => ({ source })) }, ...changes,
});
const problem = (issue, changes) => suggestionProblem(suggestion(issue), { listed: new Set(), languages: ["Zig", "Blood", "Rattle"], now: NOW, ...changes });

test("an app the check calls ready needs a pull request within two days", () => {
  assert.equal(problem({ comments: [checked(READY, 40)] }), null);
  assert.match(problem({ comments: [checked(READY, 50)] }), /ready on 2026-01-07, but nobody made a pull request/);
  assert.equal(problem({ comments: [checked(READY, 90, { lastEditedAt: ago(5) })] }), null);
  assert.equal(problem({ comments: [checked(READY, 50)], pulls: [pull(9, "OPEN")] }), null);
  assert.match(problem({ comments: [checked(READY, 50)], pulls: [pull(9, "CLOSED")] }), /nobody made/);
});

test("a pull request that only mentions the suggestion does not count, one that adds an app does", () => {
  const comments = [checked(READY, 50)];
  assert.match(problem({ comments, mentioned: [pull(9, "OPEN", { labels: { nodes: [{ name: "ci" }] } }), {}] }), /nobody made/);
  assert.equal(problem({ comments, mentioned: [pull(9, "OPEN")] }), null);
});

test("a maintainer's answer counts from when the app became ready", () => {
  const ready = checked(READY, 90, { lastEditedAt: ago(60) });
  assert.match(problem({ comments: [ready, said("We wait", 80, byTeam)] }), /nobody made/);
  assert.equal(problem({ comments: [ready, said("On it", 55, byTeam)] }), null);
});

test("the two checks must agree on an app", () => {
  const failing = new Map([[9, "failed: Validate"]]);
  assert.match(problem({ comments: [checked(READY, 1)], pulls: [pull(9, "OPEN")] }, { failing }), /#9 does not pass: `failed: Validate`/);
});

test("a repository that says it is written in a listed language contradicts a check that did not find it", () => {
  const comments = [checked(NO_RUST, 1)];
  assert.match(problem({ comments }, { about: "Written in [Blood](https://x)." }), /written in Blood, but the App suggestions check found 0% Rust/);
  assert.match(problem({ comments, body: "https://github.com/ann/app built entirely in Zig" }), /written in Zig/);
  assert.equal(problem({ comments }, { about: "Tracks blood pressure. Written in Go." }), null);
  assert.equal(problem({ comments: [checked(`${WAITS}\n- **Blood**: 9% of the code is Blood.`, 1)] }, { about: "Written in Blood" }), null);
  assert.equal(problem({ comments: [checked(`${WAITS}\n- **License**: none`, 1)] }, { about: "Written in Blood" }), null);
});

test("an app only a maintainer can confirm is shown until one answers", () => {
  const [reason] = reasons({ fullName: "a/b", license: "MIT", rustPercent: 99, rustRank: 1, toConfirm: { name: "Rattle" }, release: { files: ["app"] } });
  const waits = checked(`${WAITS}\n- ${reason}`, 1);
  assert.match(problem({ comments: [waits] }), /confirm that it is written in Rattle, in `registry\/languages.toml`/);
  assert.equal(problem({ comments: [waits, said("I will look", 0, byTeam)] }), null);
});

test("someone who answers the check gets a reply within two days", () => {
  const comments = (...more) => [checked(`${WAITS}\n- **License**: none`, 90), ...more];
  assert.match(problem({ comments: comments(said("It has one", 60)) }), /answered the App suggestions check on 2026-01-07/);
  assert.equal(problem({ comments: comments(said("It has one", 40)) }), null);
  assert.equal(problem({ comments: comments(said("It has one", 60), said("Thanks", 50, byTeam)) }), null);
  assert.equal(problem({ comments: comments() }), null);
});

test("a listed app leaves no open suggestion, and every suggestion gets an answer", () => {
  const listed = new Set(["ann/app"]);
  assert.match(problem({}, { listed }), /listed, but the suggestion is still open/);
  assert.equal(problem({ pulls: [pull(9, "MERGED", { mergedAt: ago(3) })] }, { listed }), null);
  assert.match(problem(), /has not answered/);
  assert.equal(problem({ createdAt: ago(3) }), null);
  assert.equal(problem({ comments: [said("Hi", 90, byTeam)] }), null);
  assert.equal(problem({ body: "Please add it" }), null);
});

const turn = (why, changes) => ({ pr: { number: 7, title: "t", url: "https://github.com/o/r/pull/7", pushedAt: ago(100), labeled: [], ...changes }, next: why && { label: "blocked", why } });

test("a pull request that nobody has to act on must still move", () => {
  assert.match(pullProblem(turn(null), NOW), /running since 2026-01-05/);
  assert.equal(pullProblem(turn(null, { pushedAt: ago(3) }), NOW), null);
  assert.match(pullProblem(turn(WAITS_FOR_CHECK), NOW), /waited for the New app check/);
  assert.equal(pullProblem(turn(WAITS_FOR_CHECK, { labeled: [{ name: "blocked", at: ago(3) }] }), NOW), null);
  assert.equal(pullProblem(turn("stopped by VirusTotal"), NOW), null);
});

async function go({ issues = [], alerts = [], turns = [], readme, dryRun }) {
  const calls = [];
  const call = (name) => async (args) => (calls.push([name, args]), { data: { number: 1 } });
  const github = {
    graphql: async (_, { cursor }) => ({ repository: { issues: cursor ? { nodes: issues, pageInfo: {} } : { nodes: [], pageInfo: { hasNextPage: true, endCursor: "x" } } } }),
    paginate: async () => alerts,
    rest: {
      issues: { create: call("create"), update: call("update") },
      repos: {
        get: async () => ({ data: { description: null } }),
        getReadme: async () => {
          if (!readme) throw Object.assign(new Error("none"), { status: 404 });
          return { data: readme };
        },
      },
    },
  };
  await run({ github, context: { repo: { owner: "o", repo: "r" } }, core: { info() {} }, turns, listed: new Set(), languages: ["Blood"], now: NOW, dryRun });
  return calls;
}

test("it keeps one issue, and closes it when everything adds up", async () => {
  const issues = [suggestion({ comments: [checked(NO_RUST, 1)] })];
  const [[create, { title, body, labels }], ...none] = await go({ issues, readme: "Written in Blood" });
  assert.deepEqual([create, title, labels, none], ["create", PAGE, ["ops-alert"], []]);
  assert.deepEqual(await go({ issues, readme: "Written in Blood", alerts: [{ number: 3, title: PAGE, body }] }), []);
  const [[update, closed]] = await go({ issues, alerts: [{ number: 3, title: PAGE, body }] });
  assert.deepEqual([update, closed.issue_number, closed.state], ["update", 3, "closed"]);
  assert.deepEqual(await go({ issues, readme: "Written in Blood", dryRun: true }), []);
});

test("suggestions on hold, from the team or about something else are left out", async () => {
  const stale = (changes) => suggestion({ comments: [checked(READY, 90)], ...changes });
  const issues = [stale({ labels: { nodes: [{ name: "hold" }] } }), stale(byTeam), stale({ title: "It crashes" })];
  assert.deepEqual(await go({ issues }), []);
  assert.equal((await go({ issues: [stale()] })).length, 1);
});

test("a title cannot add links or formatting to the page", () => {
  assert.match(render([{ item: { number: 1, url: "https://github.com/o/r/issues/1", title: "a`b @eve" }, problem: "x" }]), /`a'b @eve`: x/);
});
