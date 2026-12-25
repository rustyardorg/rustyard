const { latestChecks, CHECKS_STATUS } = require("./turn.cjs");
const { parse, readAll, starts } = require("./workflows.cjs");

// The New app check reports through the "Malware check" status, and its merge
// job waits for the other workflows, so waiting for it here would never end.
const APP_CHECK = ".github/workflows/review.yml";
const GOOD = ["SUCCESS", "SKIPPED", "NEUTRAL"];
const WORST_FIRST = ["failure", "pending", "success"];
const MOST_FILES = 3000;

const short = (text) => {
  const line = text.replace(/[\p{Cc}\p{Cf}\s]+/gu, " ");
  return line.length > 140 ? `${line.slice(0, 139)}…` : line;
};

/**
 * The status for one commit. `rules` has the workflows by path, `files` the
 * changed files, `runs` the commit's workflow runs from GitHub's REST API.
 */
function decide({ rules, files, branch, runs, ownRules = false, unread = [] }) {
  const counted = runs.filter((run) => run.path !== APP_CHECK);
  const label = (run) => rules.get(run.path)?.name ?? (run.path.startsWith("dynamic/") ? "CodeQL" : run.path.split("/").at(-1));
  const newest = latestChecks(
    counted.map((run) => ({
      __typename: "CheckRun",
      name: label(run),
      status: run.status.toUpperCase(),
      conclusion: run.conclusion?.toUpperCase(),
      startedAt: run.created_at,
      checkSuite: { workflowRun: { workflow: { name: `${run.path}/${run.event}` } } },
    })),
  );
  const missing = [...rules]
    .filter(([path, rule]) => path !== APP_CHECK && starts(rule.on.pull_request, { files, branch }))
    .filter(([path]) => !counted.some((run) => run.path === path && run.event === "pull_request"))
    .map(([, rule]) => rule.name);

  const names = (list) => [...new Set(list.map((c) => c.name))].join(", ");
  const failed = newest.filter((c) => c.failed);
  const waiting = newest.filter((c) => c.conclusion === "ACTION_REQUIRED");
  const running = newest.filter((c) => c.running);
  const stopped = newest.filter((c) => !c.running && !c.failed && ![...GOOD, "ACTION_REQUIRED"].includes(c.conclusion));

  if (failed.length > 0) return { state: "failure", description: short(`Failed: ${names(failed)}`) };
  if (waiting.length > 0) return { state: "pending", description: short(`Waits for a maintainer to approve the run: ${names(waiting)}`) };
  if (unread.length > 0) return { state: "pending", description: short(`A maintainer must look: cannot tell what has to run (${unread.join(", ")})`) };
  if (running.length > 0) return { state: "pending", description: short(`Running: ${names(running)}`) };
  if (stopped.length > 0) return { state: "pending", description: short(`Stopped before it finished, run it again: ${names(stopped)}`) };
  if (missing.length > 0) return { state: "pending", description: short(`Has not started: ${missing.join(", ")}`) };
  return {
    state: "success",
    description: ownRules ? "All checks passed. This pull request changes the workflows that check it" : "All checks passed",
  };
}

/** The run that just ended can still be listed as running, so what the event says goes first. */
function withEnded(runs, ended) {
  if (!ended) return runs;
  const listed = runs.find((run) => run.id === ended.id);
  if (listed && listed.run_attempt > ended.run_attempt) return runs;
  return [...runs.filter((run) => run.id !== ended.id), { ...listed, ...ended }];
}

const isWorkflow = (file) => /^\.github\/workflows\/[^/]+\.ya?ml$/.test(file);

/** The path rules GitHub used: main's, but the pull request's own for a workflow it changes. */
async function rulesFor({ github, repo, sha, rules, changed }) {
  const own = new Map(rules);
  const unread = [];
  const workflows = changed.filter((f) => isWorkflow(f.filename) || isWorkflow(f.previous_filename ?? ""));
  for (const { filename, previous_filename, status } of workflows) {
    const onMain = own.delete(previous_filename ?? filename);
    if (!onMain || status === "removed" || !isWorkflow(filename)) continue;
    const { data } = await github.rest.repos.getContent({ ...repo, path: filename, ref: sha });
    try {
      own.set(filename, parse(Buffer.from(data.content, "base64").toString("utf8")));
    } catch {
      unread.push(filename.split("/").at(-1));
    }
  }
  return { rules: own, unread, ownRules: workflows.length > 0 };
}

async function decideForPull({ github, repo, number, runs, rules }) {
  const { data: pull } = await github.rest.pulls.get({ ...repo, pull_number: number });
  const changed = await github.paginate(github.rest.pulls.listFiles, { ...repo, pull_number: number, per_page: 100 });
  if (changed.length !== pull.changed_files || changed.length >= MOST_FILES) {
    return { state: "pending", description: "GitHub does not list every changed file: a maintainer must look" };
  }
  const own = await rulesFor({ github, repo, sha: pull.head.sha, rules, changed });
  try {
    return decide({ ...own, files: changed.map((f) => f.filename), branch: pull.base.ref, runs });
  } catch (e) {
    return { state: "pending", description: short(`A maintainer must look: ${e.message}`) };
  }
}

async function run({ github, context, core, rules = readAll(), dryRun = false }) {
  const { owner, repo: name } = context.repo;
  const repo = { owner, repo: name };
  const ended = context.payload.workflow_run;
  const open = await github.paginate(github.rest.pulls.list, { ...repo, state: "open", per_page: 100 });
  const commits = new Map();
  for (const pull of open) {
    if (ended && pull.head.sha !== ended.head_sha) continue;
    commits.set(pull.head.sha, [...(commits.get(pull.head.sha) ?? []), pull]);
  }
  if (commits.size === 0) core.info("No open pull request has this commit as its newest.");

  for (const [sha, pulls] of commits) {
    const listed = await github.paginate(github.rest.actions.listWorkflowRunsForRepo, { ...repo, head_sha: sha, per_page: 100 });
    const runs = withEnded(listed, ended);
    const verdicts = [];
    for (const { number } of pulls) verdicts.push(await decideForPull({ github, repo, number, runs, rules }));
    const verdict = verdicts.sort((a, b) => WORST_FIRST.indexOf(a.state) - WORST_FIRST.indexOf(b.state))[0];
    core.info(`${pulls.map((p) => `#${p.number}`).join(", ")}: ${verdict.state}: ${verdict.description}`);
    if (dryRun) continue;
    const { data: statuses } = await github.rest.repos.listCommitStatusesForRef({ ...repo, ref: sha, per_page: 100 });
    const before = statuses.find((s) => s.context === CHECKS_STATUS);
    if (before?.state === verdict.state && before.description === verdict.description) continue;
    await github.rest.repos.createCommitStatus({
      ...repo,
      sha,
      context: CHECKS_STATUS,
      ...verdict,
      target_url: `${pulls[0].html_url}/checks`,
    });
  }
}

module.exports = { decide, withEnded, rulesFor, run };
