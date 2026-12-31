const { MARK, READY, WAITS, TITLE, TEAM, CONFIRMS, address, saysItIsWrittenIn } = require("./suggestion.cjs");
const { plain, link } = require("./summary.cjs");
const { sync, LABEL } = require("./ops.cjs");
const { WAITS_FOR_CHECK } = require("./turn.cjs");

const PAGE = "Suggestions and pull requests that do not add up";
const BOT = "github-actions";
const NEW_APP = "new app";
const STUCK_HOURS = 48;
const HOUR = 60 * 60 * 1000;
const TOO_LITTLE = /^- \*\*(\S+)\*\*: (\d+)% of the code is \1\./m;

const QUERY = `query($owner: String!, $repo: String!, $cursor: String) {
  repository(owner: $owner, name: $repo) {
    issues(states: OPEN, first: 50, after: $cursor) {
      pageInfo { hasNextPage endCursor }
      nodes {
        number title url body createdAt authorAssociation author { __typename }
        labels(first: 50) { nodes { name } }
        comments(last: 50) { nodes { body createdAt lastEditedAt authorAssociation author { login __typename } } }
        closedByPullRequestsReferences(first: 10, includeClosedPrs: true) { nodes { ...pull } }
        timelineItems(last: 50, itemTypes: [CROSS_REFERENCED_EVENT]) {
          nodes { ... on CrossReferencedEvent { source { ...pull } } }
        }
      }
    }
  }
}
fragment pull on PullRequest { number state mergedAt labels(first: 50) { nodes { name } } }`;

const day = (time) => time.slice(0, 10);
const names = (labels) => labels.nodes.map((l) => l.name);
const byTeam = (item) => TEAM.includes(item.authorAssociation);
const byBot = (item) => item.author?.__typename === "Bot";

function pullsOf(issue) {
  const closing = issue.closedByPullRequestsReferences.nodes;
  const mentioned = issue.timelineItems.nodes.map((e) => e.source).filter((p) => p?.number && names(p.labels).includes(NEW_APP));
  return [...new Map([...closing, ...mentioned].map((p) => [p.number, p])).values()];
}

const isSuggestion = (issue) =>
  TITLE.test(issue.title) && !byBot(issue) && !byTeam(issue) && !names(issue.labels).includes("hold");

/** What does not add up about a suggestion, or null. `about` is its repository's own text, `failing` maps pull requests to why they fail. */
function suggestionProblem(issue, { listed, languages, about = "", failing = new Map(), now }) {
  const stuck = (time) => now - Date.parse(time) > STUCK_HOURS * HOUR;
  const where = address(issue);
  const pulls = pullsOf(issue);
  const merged = pulls.map((p) => p.mergedAt).filter(Boolean).sort().at(-1);
  if (where && listed.has(`${where.owner}/${where.repo}`.toLowerCase())) {
    return stuck(merged ?? issue.createdAt) ? "the app is listed, but the suggestion is still open" : null;
  }

  const comments = issue.comments.nodes;
  const check = comments.find((c) => c.author?.login === BOT && c.body.startsWith(MARK));
  if (!check) {
    const answered = comments.some(byTeam) || !where;
    return !answered && stuck(issue.createdAt) ? "the App suggestions check has not answered it" : null;
  }
  const written = check.lastEditedAt ?? check.createdAt;
  const people = comments.filter((c) => !byBot(c) && c.createdAt > (check.body.startsWith(READY) ? written : check.createdAt));
  const last = people.at(-1);
  if (last && byTeam(last)) return null;

  const open = pulls.filter((p) => p.state === "OPEN");
  if (check.body.startsWith(READY)) {
    const failed = open.find((p) => failing.has(p.number));
    if (failed) return `the App suggestions check called it ready, but #${failed.number} does not pass: ${plain(failing.get(failed.number))}`;
    return open.length === 0 && stuck(written) ? `the App suggestions check called it ready on ${day(written)}, but nobody made a pull request` : null;
  }
  const confirm = check.body.match(new RegExp(`^- \\*\\*(\\S+)\\*\\*: .*${CONFIRMS}`, "m"));
  if (confirm) return `it waits for a maintainer to confirm that it is written in ${confirm[1]}, in \`registry/languages.toml\``;
  const measured = check.body.match(TOO_LITTLE);
  const claimed = measured && saysItIsWrittenIn(`${issue.title}\n${issue.body ?? ""}\n${about}`, languages);
  if (claimed && claimed !== measured[1]) {
    return `it says it is written in ${claimed}, but the App suggestions check found ${measured[2]}% ${measured[1]} and nothing larger that Rustyard lists`;
  }
  return last && stuck(last.createdAt) ? `someone answered the App suggestions check on ${day(last.createdAt)}, and nobody has replied` : null;
}

/** What does not add up about a pull request and its label, as turn.cjs returns them, or null. */
function pullProblem({ pr, next }, now) {
  const stuck = (time) => now - Date.parse(time) > STUCK_HOURS * HOUR;
  if (!next) return stuck(pr.pushedAt) ? `its checks have been running since ${day(pr.pushedAt)}` : null;
  if (next.why !== WAITS_FOR_CHECK) return null;
  const since = pr.labeled.filter((e) => e.name === next.label).at(-1)?.at ?? pr.pushedAt;
  return stuck(since) ? `it has waited for the New app check since ${day(since)}` : null;
}

function render(rows) {
  if (rows.length === 0) return null;
  return [
    "Rustyard's own checks and jobs contradict each other here, or something stopped without saying so. The rules are in `.github/triage/audit.cjs`.",
    "",
    ...rows.map(({ item, problem }) => `- ${link(item)} ${plain(item.title)}: ${problem}`),
    "",
    "Fix the rule or job behind it, or answer by hand. The label `hold` leaves a suggestion out. This issue closes itself once nothing is left.",
  ].join("\n");
}

async function openIssues(github, where) {
  const issues = [];
  let cursor = null;
  do {
    const { repository } = await github.graphql(QUERY, { ...where, cursor });
    issues.push(...repository.issues.nodes);
    cursor = repository.issues.pageInfo.hasNextPage ? repository.issues.pageInfo.endCursor : null;
  } while (cursor);
  return issues;
}

async function describe(github, issue) {
  const where = address(issue);
  const refused = issue.comments.nodes.some((c) => c.author?.login === BOT && c.body.startsWith(WAITS) && TOO_LITTLE.test(c.body));
  if (!where || !refused) return "";
  const gone = (error) => {
    if (error.status !== 404) throw error;
    return "";
  };
  const [description, readme] = await Promise.all([
    github.rest.repos.get(where).then((r) => r.data.description ?? "", gone),
    github.rest.repos.getReadme({ ...where, mediaType: { format: "raw" } }).then((r) => String(r.data), gone),
  ]);
  return `${description}\n${readme}`;
}

async function run({ github, context, core, turns, listed, languages, dryRun = false, now = Date.now() }) {
  const { owner, repo: name } = context.repo;
  const repo = { owner, repo: name };
  const failing = new Map(turns.filter(({ next }) => next?.why.startsWith("failed: ")).map(({ pr, next }) => [pr.number, next.why]));
  const rows = [];
  for (const issue of (await openIssues(github, repo)).filter(isSuggestion)) {
    const about = await describe(github, issue);
    rows.push({ item: issue, problem: suggestionProblem(issue, { listed, languages, about, failing, now }) });
  }
  rows.push(...turns.map((t) => ({ item: t.pr, problem: pullProblem(t, now) })));
  const body = render(rows.filter((r) => r.problem));
  core.info(body ?? "Everything adds up.");
  if (dryRun) return;
  const listedAlerts = await github.paginate(github.rest.issues.listForRepo, { ...repo, labels: LABEL, state: "open", creator: `${BOT}[bot]`, per_page: 100 });
  await sync({ github, repo, core, open: listedAlerts.filter((i) => !i.pull_request), title: PAGE, body });
}

module.exports = { suggestionProblem, pullProblem, render, run, PAGE };
