# CI tools

The programs GitHub Actions runs to check and publish the registry. Maintainers can run them too.

## rustyard-registry

Registry maintenance tool, run by GitHub Actions (and by maintainers).

### `validate`

```
rustyard-registry validate <registry-dir>
```

Offline checks: every manifest parses and validates, ids match file names, no duplicate applications, incumbents are well-formed.

### `build`

```
rustyard-registry build <registry-dir> <out.json> [previous.json] [--full] [--releases] [--sample N] [--compat compat.json]
```

Everything `validate` does, plus for each application: confirm the repository exists and is mainly Rust, fetch its metadata and newest release that is not blocked, check that release-asset matching is unambiguous on every target platform, and write the compact index clients download. Applications whose manifest is the same in `previous.json` are taken from there, which saves GitHub's hourly request limit, unless `security.toml` has an `[[accept]]` for them that `previous.json` does not list under `accepted`. An accept is listed there once its application has no alert, so a lookup that failed is tried again by the next build. `--full` looks them all up, `--releases` those with a release `previous.json` does not offer yet (one request for 50 of them), and `--sample N` also looks up N applications spread evenly over the registry, so a change to the lookup code meets real releases without the cost of a full build. Every application looked up is compared with `previous.json`: one whose repository was re-created or changed owner, or whose release files were replaced, stays at its previous entry. The exception is a rolling tag a maintainer accepted, published again by its workflow (see `rolling`). Those holds go to `alerts.md` next to `out.json`; warnings only to the log. With `--full` and `previous.json`, `settled.txt` next to it lists each application now offered as this run found it and without an alert, with its version; the Registry workflow closes alert issues from that list. Applications that are not established (see `policy::established`) are marked as new projects, and the file each platform installs is checked for a GitHub build attestation; files seen before keep the answer they had. Every application gets the Verified build badge when its downloaded files came from GitHub Actions in its repository (see `verified`). An application that cannot be looked up keeps its previous entry, with an alert, unless many fail at once.

With `--compat compat.json`, the compatibility tests there that describe each offered release go into the index (see `compat`); without it, tests already in the index are kept while they still describe the offered release.

### `explain`

In [Actions → Registry](https://github.com/rustyardorg/rustyard/actions/workflows/registry.yml), open the successful run that raised the alert. Download its **index** artifact and extract it. Pull request checks do not upload this artifact. Older artifacts without `alerts.json` cannot be explained.

Run these commands in the extracted directory. The tool reads only the local report, by default `./alerts.json`. It needs no checkout, token, GitHub CLI or network access.

```sh
rustyard-registry explain barograph
rustyard-registry explain echoclip --json
```

For example, the test release has a single DMG with no CPU in its name.

```text
tool at 2027-01-01T10:00:00Z
Previous: v1
Candidate: v2
Offered: v1 (kept previous)
- No architecture stated for macos-x86_64: Sample.dmg
  Next: Check the publisher's supported CPUs against the manifest's arches.
```

To compare two runs, extract each into a separate directory and look up the same ID in both. Even the files under a single tag can change. Running `check` today queries the current release and cannot reconstruct what the earlier build saw.

```sh
rustyard-registry explain masstin --report ./run-1/alerts.json --json
rustyard-registry explain masstin --json --report ./run-2/alerts.json
```

From the source tree, use `cargo run -q -p rustyard-core --bin rustyard-registry -- explain <id> --report <path>`.

Each successful build writes `alerts.json` beside the index. Schema version 1 has `schema_version`, the index's `generated_at` and an `alerts` array. Each entry has an `id`, `previous_version`, `candidate_version`, `offered_version`, an `outcome` (`kept_previous` or `left_out`) and `reasons`. A reason has a `kind` and the facts recorded for it, such as a target and file names or the previous and candidate digests. A missing version or digest appears as `null`. Warnings alone produce no entry. A run with no alerts has an empty array.

`previous_blocked` explains why a previous release could not be kept. A `language_check` records the percentage, the applicable minimum and the number of languages with more code. This check comes before the release lookup, so the candidate can be unknown. An upload or attestation change describes the evidence available to this run. It does not establish who built a file or whether it is safe.

The build clears the old report before looking up apps and writes the new file atomically. If writing fails, the workflow stops before uploading the artifact. The published registry release does not include this report.

`--json` prints one object with the schema version, timestamp, requested ID, `alert`, one entry in `next_checks` per reason and a `message` when `alert` is null. Exit status 0 includes an ID with no recorded alert. This says nothing about whether the app was checked, listed or safe. Invalid arguments and missing, unreadable, malformed or unsupported reports exit with status 1 and write an error to stderr only.

### `check`

```
rustyard-registry check <registry-dir> [<id>...]
```

Everything `validate` does, plus the online checks of `build` for the named applications only. Writes nothing. Pull requests use it so a new manifest costs a few API requests instead of a full rebuild.

### `partials`

```
rustyard-registry partials <base-dir> <registry-dir> [<id>...]
```

For the named applications, every partial alternative that differs from `<base-dir>` must have `notes`, `compared_on` and `checked`. Pull requests run it with the base branch's registry. Offline.

### `suggest`

```
rustyard-registry suggest <registry-dir> <index.json> [<id>...] [--write | --ignore-claims]
```

Drafts claims for the named applications, or every one in the index, from the README on their default branch, when it is Markdown, and their GitHub topics (see `suggest`), and prints them as TOML with the heading each sentence is under. Features an application already has a claim for get no draft. `--write` adds the drafts to the end of `claims/<id>.toml` and writes nothing for an application whose file would then fail the checks. `--ignore-claims` drafts every feature as if there were no claims yet, to compare drafts with them; it cannot write.

### `quotes`

```
rustyard-registry quotes <registry-dir> [<id>...]
```

Fetches the evidence of every claim with a quote and checks that the quote is on the page, or for an upstream claim on the repository itself, that it is one of its topics or in its description. A page is read as HTML when it starts as one or its link is not a Markdown file. A missing quote or a page that is gone (HTTP 404 or 410) fails the check; pages that cannot be fetched for another reason are listed apart and do not.

### `attach`

```
rustyard-registry attach <registry-dir> <index.json> <out.json>
```

Writes `index.json` with the registry's features and claims in place of its own. Offline. CI uses it to test feature search on the bundled index, which has none.

### `incumbents-added`

```
rustyard-registry incumbents-added <base.toml> <head.toml> <app.toml>...
```

Passes when `incumbents.toml` only gains programs that a submitted app names in `alternatives_to`.

### `submitted`

```
rustyard-registry submitted <pull-request> <base-branch> <base-commit> <head-commit> <manifests-dir> <other-files.txt>
```

Sorts the files a pull request changes. Writes the manifests it adds or changes to `<manifests-dir>` and the names of the files a maintainer has to read to `<other-files.txt>`, and prints how many apps it touches as workflow outputs. Fails when GitHub's list is empty, broken or shorter than the pull request, when the pull request moved on from `<head-commit>` or goes into another branch than `<base-branch>`, or when a path below `registry/apps/` is not a manifest. Run it in a clone of the repository, with `gh` signed in.

### `same-release`

```
rustyard-registry same-release <registry-dir> <comment.md> <manifest.toml>...
```

Compares the release each manifest resolves to now with the tag, commit and file hashes the New app check recorded in its comment. Fails when one differs or was not recorded.

### `outdated`

```
rustyard-registry outdated <registry-dir> <comment.md> <manifest.toml>...
```

Makes the same comparison for the apps the comment recorded, and prints `outdated=true` when one is known to have another release, commit or files, and `outdated=false` when none has. Fails when it cannot tell. It also prints `recheck=` with a line for the comment that names the releases a check was started for, or nothing after the `=` when the comment already names each one that changed.

### `fits-main`

```
rustyard-registry fits-main <pull-request>
```

Lays a pull request's changes over the current main's registry and validates the result. Run it in a clone of the repository, with `gh` signed in.

### `objections`

```
rustyard-registry objections <pull-request> <head-commit>
```

Fails, and says why, when a pull request must not merge without a maintainer: it is closed or a draft, has a newer commit than `<head-commit>`, does not go into `main`, has the label `hold`, `blocked` or `waiting on author`, a person ever added `waiting on author`, a person took the `merge` label off, or a review asks for changes. Needs `gh` signed in.

### `scan-files`

```
rustyard-registry scan-files <file>...
```

Has VirusTotal scan files on this computer, uploading those it does not know, and prints a Markdown table of the results. Needs `VIRUSTOTAL_API_KEY`; without it, or when a scan does not finish, it only warns. When Microsoft Defender or more than two other engines flag a file, it asks for up to three new scans, and fails if the flag stays. A release runs it on its own Windows files.

### `published-file`

```
rustyard-registry published-file <name> <out>
```

Downloads a file of the `registry` release, and tries again when GitHub does not answer.

Set GITHUB_TOKEN to avoid the anonymous API rate limit.

## rustyard-compat

Compatibility tests, run by the Compat workflow on a machine of each platform (see `rustyard_core::compat`).

### `due`

```
rustyard-compat due <index.json> <compat.json>
```

Print, as a JSON array, the keys of the platforms (`linux-x86_64`) with at least one application due a test.

### `test`

```
rustyard-compat test <index.json> <compat.json> <out.json> [--minutes N] [--only id,id]
```

On this machine, install every application due a test here, most starred first, the way `rustyard install` would but into a folder of its own, and start each program it placed once. Write the reports to `out.json` after each application, and before it a failed report that the test did not finish, which stands if the machine stops. Stops starting new applications after `--minutes` (default 45). This runs other people's programs: run it only on a throwaway machine with no secrets.

### `merge`

```
rustyard-compat merge <index.json> <compat.json> <out.json> <platform>=<results.json>...
```

Take from each results file the reports for its platform about applications that were due there, and write the merged results to `out.json`. Lists the failures in `failures.md` next to `out.json`. Prints how many reports were taken.

### `published-file`

```
rustyard-compat published-file <name> <out>
```

Downloads a file of the `registry` release, and tries again when GitHub does not answer.

`compat.json` may be missing: nothing has been tested yet.

## app-check

The New app check's look at a submitted app's source, at the release tag Rustyard would install. Each command is its own job, so that the one with the Anthropic key touches nothing of the app but text already collected:

- `kept-reviews` fetches the source reviews earlier runs kept.
- `clone` fetches each app's source at its release tag, and leaves none when the tag no longer names the commit in `review.json`.
- `crates` lists the crates its programs were built with.
- `sandbox` runs each app's Linux programs, cut off from everything.
- `collect` picks the files Claude reads.
- `inspect` runs the free checks: cargo-deny, the fixed rules and the build.
- `source` makes the source review, once no other check of the pull request has failed or waits. With `SOURCE_REVIEWS` set to a folder, it reuses the review of the same release kept there. With `SOURCE_REQUEST` set to a file, it writes what Claude should read there, for a maintainer's computer: the whole app up to 10 parts, or the 4 riskiest parts of a larger one. Without it, Claude reads the first three parts through the API, and the review is kept in `SOURCE_REVIEWS`.
- `request` fetches such a file from the artifact of a New app check run, and refuses any other artifact.
- `accept` turns the answers to a request into reviews and keeps them. The Source review workflow runs these two.

All read the apps from the `review` job's `review.json` (`source` from the one `rustyard-registry before-source` adds the free checks to) and find each one's clone in `<src-root>/<id>`. `inspect` and `source` write one part per app and check for the `verdict` job. Only `sandbox` runs any of the app's code.
