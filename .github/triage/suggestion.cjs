const { extname } = require("node:path");

const MARK = "<!-- rustyard-suggestion: ";
const WAITS = `${MARK}waits -->`;
const READY = `${MARK}ready -->`;
const TITLE = /^\s*app suggestion\b/i;
const TEAM = ["OWNER", "MEMBER", "COLLABORATOR"];
const BOT = "github-actions[bot]";
const BLOCKED = "blocked";
const CONFIRMS = "a maintainer confirms each one first";
const RUST = "Rust";
const MIN_PERCENT = 30;
const EMPTY_REPOSITORY = 409;
const ADDRESS = /https?:\/\/(?:www\.)?github\.com\/([A-Za-z0-9][A-Za-z0-9-]*)\/([A-Za-z0-9._-]+)/gi;
const PHONE = /\.(?:apk|aab|ipa)$/i;
const BESIDE = /\.(?:idsig|sig|asc|minisig|sha\d+|md5|txt|json|ya?ml)$/i;

const leads = ({ rank }) => [1, 2].includes(rank);
const qualifies = (share) => share.percent >= MIN_PERCENT && leads(share);

/** The first of these languages the text says something is written in. */
function saysItIsWrittenIn(text, names) {
  return names.find((name) => new RegExp(`\\b(?:written|built|made|coded|developed|implemented)(?: \\w+)? (?:in|with) (?:[\\w'’]+ )?\\W*${name}\\b`, "i").test(text));
}

const sharesOf = (repo) => [{ name: RUST, percent: repo.rustPercent, rank: repo.rustRank }, ...(repo.otherLanguages ?? [])];

/** The `language` line of the app's manifest, or null for a Rust app, which has none. */
function manifestLanguage(repo) {
  const name = repo && !repo.toConfirm && sharesOf(repo).find(qualifies)?.name;
  return name && name !== RUST ? name : null;
}

/** What stops a listing of this repository now, in the words the person who suggested it reads. */
function reasons(repo) {
  if (!repo) return ["**Repository**: the address in the suggestion is not a public repository on GitHub. Edit it to correct the address."];
  const found = [];
  const { release } = repo;
  const files = release?.files ?? [];
  if (files.some((f) => PHONE.test(f)) && files.every((f) => PHONE.test(f) || BESIDE.test(f))) {
    found.push("**Phone app**: Rustyard lists desktop and terminal apps, and the newest release only has files for phones.");
  }
  if (repo.archived) found.push("**Archived**: the repository is archived, so there will be no updates.");
  if (repo.fork) found.push("**Fork**: this is a fork. Suggest the original project, or say here why the fork should be listed.");
  if (!repo.license) found.push("**License**: GitHub finds no license in the repository. It needs a `LICENSE` file with an open source license.");
  if (repo.license === "NOASSERTION") found.push("**License**: GitHub does not recognise the license. The unchanged text of an open source license in `LICENSE` solves that.");
  const shares = sharesOf(repo);
  if (repo.toConfirm) {
    const { name, percent } = repo.toConfirm;
    const seen = percent ? `${percent}% of the code is ${name}` : `the project says it is written in ${name}, which GitHub counts as Rust`;
    found.push(`**${name}**: ${seen}. Rustyard lists ${name} apps, and ${CONFIRMS}.`);
  } else if (!shares.some(qualifies)) {
    const { name, percent } = shares.reduce((most, share) => (share.percent > most.percent ? share : most));
    found.push(
      `**${name}**: ${percent}% of the code is ${name}. A listing needs ${MIN_PERCENT}%, with ${name} as the largest or second largest language. Zig and Blood count the same way. Rattle apps can be listed too: comment here if this is one.`,
    );
  }
  if (!release) found.push("**Release**: there is no stable release on GitHub yet.");
  else if (files.length === 0) found.push("**Release**: the newest release has no files to download.");
  return found;
}

function comment(repo, found) {
  const name = repo ? ` \`${repo.fullName}\`` : "";
  if (found.length === 0) {
    return [READY, `Thanks for suggesting${name}! It meets the rules this check can look up. Next, a pull request is made for it, and the files are scanned there. You don't need to do anything.`].join("\n");
  }
  return [
    WAITS,
    `Thanks for suggesting${name}! It can't be listed yet:`,
    "",
    ...found.map((f) => `- ${f}`),
    "",
    "This is looked up again a few times a day, so you don't need to tell us when it changes. If something here is wrong, reply and it is read again.",
  ].join("\n");
}

function address(issue) {
  const rustyard = /^rustyardorg\/rustyard$/i;
  for (const [, owner, name] of `${issue.title}\n${issue.body ?? ""}`.matchAll(ADDRESS)) {
    const repo = name.replace(/\.+$/, "").replace(/\.git$/, "");
    if (!rustyard.test(`${owner}/${repo}`)) return { owner, repo };
  }
  return null;
}

const missing = (error) => {
  if (error.status !== 404) throw error;
  return null;
};

function measure({ name, github = [], extensions = [] }, sizes, files = []) {
  const sum = (numbers) => numbers.reduce((a, b) => a + b, 0);
  const isOwn = (language) => language === name || github.includes(language);
  const others = Object.keys(sizes).filter((l) => !isOwn(l)).map((l) => sizes[l]);
  const uncounted = name in sizes ? [] : files.filter((f) => extensions.includes(extname(f.path).slice(1))).map((f) => f.size);
  const own = sum(Object.keys(sizes).filter(isOwn).map((l) => sizes[l])) + sum(uncounted);
  return {
    name,
    percent: Math.floor((100 * own) / (own + sum(others) || 1)),
    rank: own === 0 ? 0 : others.filter((size) => size > own).length + 1,
  };
}

async function sourceFiles(github, at, branch) {
  const tree = await github.rest.git.getTree({ ...at, tree_sha: branch, recursive: "1" }).then((r) => r.data.tree, (error) => {
    if (error.status !== EMPTY_REPOSITORY) throw error;
    return [];
  });
  return tree.filter((entry) => entry.type === "blob");
}

async function ownWords(github, at, description) {
  const readme = await github.rest.repos.getReadme({ ...at, mediaType: { format: "raw" } }).then((r) => r.data, missing);
  return `${description ?? ""}\n${readme ?? ""}`;
}

async function lookUp(github, where, languages) {
  const data = await github.rest.repos.get(where).then((r) => r.data, missing);
  if (!data) return null;
  const at = { owner: data.owner.login, repo: data.name };
  const release = await github.rest.repos.getLatestRelease(at).then((r) => r.data, missing);
  const { data: sizes } = await github.rest.repos.listLanguages(at);
  const rust = measure({ name: RUST }, sizes);
  const others = qualifies(rust) ? [] : languages;
  const unconfirmed = languages.filter((l) => l.needsConfirmation);
  const files = others.some((l) => l.extensions.length > 0 && !(l.name in sizes)) ? await sourceFiles(github, at, data.default_branch) : [];
  const measured = others.filter((l) => !l.needsConfirmation).map((l) => measure(l, sizes, files));
  let toConfirm = null;
  if (qualifies(rust)) {
    const countedAsRust = unconfirmed.filter((l) => l.github.includes(RUST)).map((l) => l.name);
    const name = countedAsRust.length > 0 && saysItIsWrittenIn(await ownWords(github, at, data.description), countedAsRust);
    if (name) toConfirm = { name };
  } else if (!measured.some(qualifies)) {
    toConfirm = unconfirmed.map(({ name, extensions }) => measure({ name, extensions }, sizes, files)).find(leads) ?? null;
  }
  return {
    fullName: data.full_name,
    archived: data.archived,
    fork: data.fork,
    license: data.license?.spdx_id ?? null,
    rustPercent: rust.percent,
    rustRank: rust.rank,
    otherLanguages: measured,
    toConfirm,
    release: release && { files: release.assets.map((a) => a.name) },
  };
}

/** The check's own comment, and whether people have taken the suggestion over. */
function history(comments) {
  const own = comments.find((c) => c.user?.login === BOT && c.body.startsWith(MARK));
  return { own, byPeople: !own && comments.some((c) => c.user?.type !== "Bot" && TEAM.includes(c.author_association)) };
}

async function check({ github, repo, issue, listed, languages, core, dryRun }) {
  const issue_number = issue.number;
  const comments = await github.paginate(github.rest.issues.listComments, { ...repo, issue_number, per_page: 100 });
  const { own, byPeople } = history(comments);
  if (byPeople) return core.info(`#${issue_number}: a maintainer answers this one.`);
  const where = address(issue);
  if (!where) return core.info(`#${issue_number}: it names no repository, so it is read on a maintainer's computer.`);
  const app = await lookUp(github, where, languages);
  if (app && listed.has(app.fullName.toLowerCase())) return core.info(`#${issue_number}: ${app.fullName} is listed, so it asks for something else.`);
  const found = reasons(app);
  const body = comment(app, found);
  core.info(`#${issue_number}: ${found.length === 0 ? "ready" : `waits: ${found.join(" ")}`}`);
  if (dryRun || own?.body.replaceAll("\r\n", "\n") === body) return;
  if (own) await github.rest.issues.updateComment({ ...repo, comment_id: own.id, body });
  else await github.rest.issues.createComment({ ...repo, issue_number, body });
  const blocked = issue.labels.some((l) => l.name === BLOCKED);
  if (found.length > 0 && !blocked) await github.rest.issues.addLabels({ ...repo, issue_number, labels: [BLOCKED] });
  if (found.length === 0 && blocked && own) {
    await github.rest.issues.removeLabel({ ...repo, issue_number, name: BLOCKED }).catch(missing);
  }
}

const isSuggestion = (issue) =>
  !issue.pull_request && issue.state === "open" && TITLE.test(issue.title) && issue.user?.type !== "Bot" &&
  !TEAM.includes(issue.author_association) && !issue.labels.some((l) => l.name === "hold");

async function run({ github, context, core, listed, languages, dryRun = false }) {
  const { owner, repo: name } = context.repo;
  const repo = { owner, repo: name };
  const one = context.payload.issue;
  const issues = one ? [one] : await github.paginate(github.rest.issues.listForRepo, { ...repo, state: "open", per_page: 100 });
  let failed = 0;
  for (const issue of issues.filter(isSuggestion)) {
    try {
      await check({ github, repo, issue, listed, languages, core, dryRun });
    } catch (error) {
      failed += 1;
      core.warning(`#${issue.number}: ${error.message}`);
    }
  }
  if (failed > 0) core.setFailed(`${failed} suggestions could not be looked up.`);
}

/** The repositories in registry/apps, in lowercase. */
function listedIn(folder) {
  const { readdirSync, readFileSync } = require("node:fs");
  const found = readdirSync(folder).filter((f) => f.endsWith(".toml"))
    .map((f) => readFileSync(`${folder}/${f}`, "utf8").match(/^repository = "https:\/\/github\.com\/([^"]+?)\/?"/m)?.[1].toLowerCase());
  return new Set(found.filter(Boolean));
}

function listedLanguages(file) {
  const { readFileSync } = require("node:fs");
  return readFileSync(file, "utf8").split(/^\[\[language\]\]$/m).slice(1).map((section) => {
    const list = (key) => JSON.parse(section.match(new RegExp(`^${key}\\s*=\\s*(\\[[^\\]]*\\])`, "m"))?.[1] ?? "[]");
    return {
      name: section.match(/^name\s*=\s*"([^"]+)"/m)[1],
      github: list("github"),
      extensions: list("extensions"),
      needsConfirmation: /^confirmed\s*=/m.test(section),
    };
  });
}

module.exports = {
  reasons, comment, address, listedIn, listedLanguages, manifestLanguage, measure, qualifies, saysItIsWrittenIn, run,
  MARK, WAITS, READY, TITLE, TEAM, CONFIRMS,
};

/** The calls `lookUp` makes, through the `gh` command. */
function ghCommand() {
  const { promisify } = require("node:util");
  const execFile = promisify(require("node:child_process").execFile);
  const read = async (path, ...options) => {
    try {
      return (await execFile("gh", ["api", path, ...options], { maxBuffer: 1 << 28 })).stdout;
    } catch (error) {
      throw Object.assign(error, { status: Number(error.stderr?.match(/HTTP (\d+)/)?.[1]) });
    }
  };
  const at = ({ owner, repo }, path = "") => `repos/${owner}/${repo}${path}`;
  const json = async (path) => ({ data: JSON.parse(await read(path)) });
  return {
    rest: {
      repos: {
        get: (repo) => json(at(repo)),
        getLatestRelease: (repo) => json(at(repo, "/releases/latest")),
        listLanguages: (repo) => json(at(repo, "/languages")),
        getReadme: async (repo) => ({ data: await read(at(repo, "/readme"), "-H", "Accept: application/vnd.github.raw+json") }),
      },
      git: { getTree: (repo) => json(at(repo, `/git/trees/${encodeURIComponent(repo.tree_sha)}?recursive=1`)) },
    },
  };
}

async function main([address]) {
  const [owner, repo] = address.split("/");
  const app = await lookUp(ghCommand(), { owner, repo }, listedLanguages(`${__dirname}/../../registry/languages.toml`));
  process.stdout.write(JSON.stringify({ reasons: reasons(app), language: manifestLanguage(app) }));
}

if (require.main === module) main(process.argv.slice(2));
