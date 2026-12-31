const { readAll } = require("./workflows.cjs");
const { plain } = require("./summary.cjs");

const LABEL = "ops-alert";
const BOT = "github-actions[bot]";
const WATCHER = ".github/workflows/ops-alert.yml";
const FAILED = ["failure", "timed_out", "startup_failure"];
const HOUR = 60 * 60 * 1000;
const RUNS_WITHOUT_RUNNER = 5;
const DRAFT_HOURS = 6;
const INDEX_HOURS = 12;
const INDEX_FILES = ["index.json", "index.json.gz"];

// These run too often to listen to, so only the schedule looks at them.
const ON_SCHEDULE = ["App suggestions", "Checks passed", "Dependabot merge", "New app recheck", "README pictures", "Thanks", "Whose turn"];

const hoursSince = (time, now) => (now - Date.parse(time)) / HOUR;

/** The runs on main that passed or failed, newest first. A fork's branch can be called main too. */
function results(runs, repository) {
  return runs.filter(
    (run) =>
      run.head_branch === "main" &&
      run.head_repository?.full_name === repository &&
      !["pull_request", "pull_request_target"].includes(run.event) &&
      run.status === "completed" &&
      (run.conclusion === "success" || FAILED.includes(run.conclusion)),
  );
}

const notPassed = (jobs) => jobs.filter((job) => [...FAILED, "cancelled"].includes(job.conclusion));

/** GitHub fails a run when it finds no machine for one of its jobs, which says nothing of what the run tests. */
function hadNoRunner(jobs) {
  const left = notPassed(jobs);
  return left.length > 0 && left.every((job) => job.conclusion === "cancelled" && !job.runner_name && !job.steps?.length);
}

/** The newest result that says whether the workflow works. After a few in a row without a runner, that is the problem. */
async function newestResult(runs, repository, jobsOf) {
  const finished = results(runs, repository);
  for (const run of finished.slice(0, RUNS_WITHOUT_RUNNER)) {
    if (run.conclusion === "success") return { run };
    const jobs = await jobsOf(run);
    if (!hadNoRunner(jobs)) return { run, jobs };
  }
  if (finished.length < RUNS_WITHOUT_RUNNER) return null;
  return { run: finished[0], jobs: await jobsOf(finished[0]) };
}

function failingBody(name, run, jobs) {
  const failed = notPassed(jobs).map((job) => plain(job.name) + (hadNoRunner([job]) ? " (GitHub had no machine for it)" : ""));
  return [
    `The newest finished run of **${name}** on \`main\` failed.`,
    "",
    `- Run: ${run.html_url}`,
    `- Started: ${run.created_at.slice(0, 16).replace("T", " ")} UTC`,
    `- Jobs that did not pass: ${failed.join(", ") || "none started"}`,
    "",
    "This issue closes itself, at the next scheduled look, once a run on `main` passes.",
  ].join("\n");
}

/** Release drafts nobody published. A release is a draft while its files are built. */
function draftsBody(releases, now) {
  const left = releases.filter((r) => r.draft && hoursSince(r.created_at, now) > DRAFT_HOURS);
  if (left.length === 0) return null;
  return [
    `These releases are still drafts more than ${DRAFT_HOURS} hours after they were made, so nobody can download them:`,
    "",
    ...left.map((r) => `- ${plain(r.tag_name)}, made ${r.created_at.slice(0, 10)}`),
    "",
    "Run the failed jobs of its Semantic Release run again, or delete the draft if a newer version replaced it. Keep the tag. This issue closes itself once no old draft is left.",
  ].join("\n");
}

/** The index the Registry workflow publishes all day, also when no app changed. */
function indexBody(release, now) {
  const times = (release?.assets ?? []).filter((a) => INDEX_FILES.includes(a.name)).map((a) => a.updated_at);
  const newest = times.sort().at(-1);
  if (newest && hoursSince(newest, now) <= INDEX_HOURS) return null;
  return [
    newest
      ? `The registry index was last published on ${newest.slice(0, 16).replace("T", " ")} UTC, more than ${INDEX_HOURS} hours ago.`
      : "The `registry` release has no index.",
    "",
    "Installed copies get new apps, new versions and pulled releases from it. Look at the newest runs of the Registry workflow, or start it by hand. This issue closes itself once a new index is published.",
  ].join("\n");
}

/** Keeps at most one open issue with this title: none when `body` is null. */
async function sync({ github, repo, core, open, title, body }) {
  const [issue, ...extra] = open.filter((i) => i.title === title);
  const close = (i) => github.rest.issues.update({ ...repo, issue_number: i.number, state: "closed", state_reason: "completed" });
  for (const other of body ? extra : issue ? [issue, ...extra] : []) {
    await close(other);
    core.info(`Closed #${other.number}: ${title}`);
  }
  if (!body) return;
  if (!issue) {
    const { data } = await github.rest.issues.create({ ...repo, title, body, labels: [LABEL] });
    core.info(`Opened #${data.number}: ${title}`);
  } else if (issue.body?.replaceAll("\r\n", "\n").trim() !== body) {
    await github.rest.issues.update({ ...repo, issue_number: issue.number, body });
    core.info(`Updated #${issue.number}: ${title}`);
  }
}

function watched(rules) {
  return [...rules.get(WATCHER).on.workflow_run.workflows, ...ON_SCHEDULE];
}

async function run({ github, context, core, rules = readAll(), now = Date.now() }) {
  const { owner, repo: name } = context.repo;
  const repo = { owner, repo: name };
  const ended = context.payload.workflow_run && context.payload.workflow;
  const listed = await github.paginate(github.rest.issues.listForRepo, { ...repo, labels: LABEL, state: "open", creator: BOT, per_page: 100 });
  const open = listed.filter((issue) => !issue.pull_request);

  const workflows = ended ? [ended] : await github.paginate(github.rest.actions.listRepoWorkflows, { ...repo, per_page: 100 });
  for (const wanted of ended ? [ended.name] : watched(rules)) {
    const workflow = workflows.find((w) => w.name === wanted);
    if (!workflow) {
      core.warning(`No workflow is called ${wanted}.`);
      continue;
    }
    const { data } = await github.rest.actions.listWorkflowRuns({ ...repo, workflow_id: workflow.id, branch: "main", per_page: 50 });
    const jobsOf = (run) => github.paginate(github.rest.actions.listJobsForWorkflowRun, { ...repo, run_id: run.id, per_page: 100 });
    const newest = await newestResult(data.workflow_runs, `${owner}/${name}`, jobsOf);
    core.info(`${wanted}: ${newest ? `${newest.run.conclusion} ${newest.run.html_url}` : "no run with a result"}`);
    if (!newest) continue;
    const body = newest.jobs ? failingBody(wanted, newest.run, newest.jobs) : null;
    await sync({ github, repo, core, open, title: `Workflow failing: ${wanted}`, body });
  }
  if (ended) return;

  const releases = await github.paginate(github.rest.repos.listReleases, { ...repo, per_page: 100 });
  await sync({ github, repo, core, open, title: "Releases left as drafts", body: draftsBody(releases, now) });
  const registry = releases.find((r) => r.tag_name === "registry");
  await sync({ github, repo, core, open, title: "The registry index is old", body: indexBody(registry, now) });
}

module.exports = { newestResult, draftsBody, indexBody, failingBody, sync, watched, run, LABEL };
