mod build;
mod clone;
mod collect;
mod crates;
mod deny;
mod download;
mod flags;
mod included;
mod kept;
mod kept_reviews;
mod patches;
mod request;
mod review;
mod sandbox;

use collect::Collected;
use request::{Request, Wanted};
use rustyard_core::good_to_know::Point;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::ExitCode;

#[derive(Deserialize)]
struct App {
    id: String,
    target: Option<Target>,
    #[serde(default)]
    checks: Vec<Prior>,
}

#[derive(Deserialize)]
struct Prior {
    outcome: String,
}

#[derive(Deserialize)]
struct Target {
    owner: String,
    repo: String,
    tag: Option<String>,
    commit: Option<String>,
    linux: Option<File>,
    #[serde(default)]
    files: Vec<File>,
}

#[derive(Deserialize)]
pub struct File {
    name: String,
    url: String,
    sha256: Option<String>,
}

#[derive(Serialize)]
struct Part {
    app: String,
    check: Check,
}

#[derive(Debug, Serialize)]
pub struct Check {
    name: &'static str,
    outcome: Outcome,
    detail: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    points: Option<Vec<Point>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Pass,
    Noted,
    Wait,
    Human,
    Fail,
}

pub const SOURCE: &str = "Source review";
pub const DEPENDENCIES: &str = "Dependencies";
pub const BUILD: &str = "Build match";
pub const FLAGS: &str = "Red flags";

const READ_ELSEWHERE: &str = "Not run yet: Claude reads the source on a maintainer's computer, \
within minutes while that is on. Adding `merge` has it read here instead, but not all of a large app.";

const USAGE: &str = "usage: rustyard-app-check kept-reviews <pull-request> <out-dir> \
| clone <review.json> <src-root> \
| crates <review.json> <out-dir> \
| sandbox <review.json> <runs-dir> <bait-list> \
| collect <review.json> <src-root> <files.json> \
| inspect <review.json> <src-root> <crates-dir> <deny.toml> <out.json> \
| source <review.json> <files.json> <out.json> \
| request <artifact> <request.json> \
| accept <request.json> <answers.json> <out-dir>";

#[derive(Serialize, Deserialize)]
struct Material {
    app: String,
    commit: Option<String>,
    collected: Collected,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args.as_slice() {
        ["kept-reviews", pr, out] => kept_reviews::fetch(pr, Path::new(out)),
        ["clone", review, root] => clone::clone_all(review, Path::new(root)),
        ["crates", review, out] => crates::list_all(review, Path::new(out)),
        ["sandbox", review, runs, bait] => sandbox::run_all(review, Path::new(runs), Path::new(bait)),
        ["collect", review, root, out] => collect_all(review, Path::new(root), out).await,
        ["inspect", review, root, crates, deny_toml, out] => {
            inspect_all(review, Path::new(root), Path::new(crates), Path::new(deny_toml), out).await
        }
        ["source", review, files, out] => review_all(review, files, out).await,
        ["request", artifact, out] => kept_reviews::fetch_request(artifact, Path::new(out)),
        ["accept", request, answers, out] => accept(request, answers, Path::new(out)),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn read_json<T: serde::de::DeserializeOwned>(path: &str) -> Result<T, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("{path}: {e}"))
}

fn write_json(path: &str, value: &impl Serialize) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| format!("{path}: {e}"))
}

fn add(parts: &mut Vec<Part>, app: &str, checks: Vec<Check>) {
    for check in checks {
        println!("{app}: {}: {:?}: {}", check.name, check.outcome, check.detail);
        parts.push(Part {
            app: app.to_string(),
            check,
        });
    }
}

fn no_source(target: &Target) -> &'static str {
    match target.tag {
        None => "No release tag to read the source at.",
        Some(_) => "The source could not be read at the commit the release tag named when the check began.",
    }
}

async fn collect_all(review: &str, root: &Path, out: &str) -> Result<(), String> {
    let mut found = Vec::new();
    for app in read_json::<Vec<App>>(review)? {
        let src = root.join(&app.id);
        if app.target.is_none() || !src.join(".git").exists() {
            continue;
        }
        let patches = patches::check(&src).await;
        let collected = collect::collect(&src, &patches);
        println!("{}: {} files to read", app.id, collected.files().count());
        found.push(Material {
            commit: kept::commit(&src),
            collected,
            app: app.id,
        });
    }
    write_json(out, &found)
}

async fn inspect_all(review: &str, root: &Path, crates: &Path, deny_toml: &Path, out: &str) -> Result<(), String> {
    let mut parts = Vec::new();
    for app in read_json::<Vec<App>>(review)? {
        let Some(target) = app.target else { continue };
        let src = root.join(&app.id);
        let checks = if src.join(".git").exists() {
            let patches = patches::check(&src).await;
            let mut checks = vec![flags::check(&src)];
            if !target.files.is_empty() {
                checks.push(build::check(&src, &crates.join(&app.id)));
            }
            checks.push(deny::check(&src, deny_toml, &patches));
            checks
        } else {
            [DEPENDENCIES, FLAGS, BUILD]
                .map(|name| Check::new(name, Outcome::Human, no_source(&target)))
                .into()
        };
        add(&mut parts, &app.id, checks);
    }
    write_json(out, &parts)
}

fn accept(request: &str, answers: &str, out: &Path) -> Result<(), String> {
    request::accept(read_json(request)?, read_json(answers)?, out)
}

fn setting(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

async fn review_all(review: &str, files: &str, out: &str) -> Result<(), String> {
    let mut found: Vec<Material> = read_json(files)?;
    let client = setting("ANTHROPIC_API_KEY").and_then(|_| anthropic::Client::from_env().ok());
    let limit = setting("CLAUDE_LIMIT");
    let reviews = setting("SOURCE_REVIEWS").map(std::path::PathBuf::from);
    let request = setting("SOURCE_REQUEST");
    let mut wanted = Vec::new();
    let mut parts = Vec::new();
    let apps = read_json::<Vec<App>>(review)?;
    let held = held(apps.iter().flat_map(|a| &a.checks));
    for app in apps {
        let Some(target) = &app.target else { continue };
        let check = match found
            .iter()
            .position(|m| m.app == app.id)
            .map(|at| found.swap_remove(at))
        {
            None => Check::new(SOURCE, Outcome::Human, no_source(target)),
            Some(m) if m.commit.is_none() || m.commit != target.commit => Check::new(
                SOURCE,
                Outcome::Human,
                "Not run: the source fetched is not the commit under review.",
            ),
            Some(m) => {
                let repo = format!("{}/{}", target.owner, target.repo);
                let release = reviews.as_deref().zip(m.commit.as_deref());
                let earlier = release
                    .and_then(|(dir, commit)| kept::read(dir, &repo, commit))
                    .filter(|c| c.points.is_some() || request.is_none() || limit.is_some());
                match (gate(held, limit.as_deref(), earlier), &client) {
                    (Some(held), _) => held,
                    (None, _) if m.collected.prompts.is_empty() => {
                        Check::new(SOURCE, Outcome::Human, "No source files to read.")
                    }
                    (None, _) if request.is_some() => {
                        let commit = m.commit.as_deref().unwrap_or_default();
                        wanted.push(Wanted::new(&app, &repo, commit, &m.collected));
                        Check::new(SOURCE, Outcome::Human, READ_ELSEWHERE)
                    }
                    (None, Some(c)) => {
                        let check = review::review(c, &repo, m.collected).await;
                        if let Some((dir, commit)) = release {
                            kept::write(dir, &repo, commit, &check);
                        }
                        check
                    }
                    (None, None) => Check::new(SOURCE, Outcome::Human, "Not reviewed: `ANTHROPIC_API_KEY` is not set."),
                }
            }
        };
        add(&mut parts, &app.id, vec![check]);
    }
    if let Some(path) = request.filter(|_| !wanted.is_empty()) {
        let pr = setting("PR")
            .and_then(|pr| pr.parse().ok())
            .ok_or("PR is not a number")?;
        write_json(&path, &Request::new(pr, wanted))?;
    }
    write_json(out, &parts)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Held {
    Failed,
    Waiting,
}

fn held<'a>(checks: impl Iterator<Item = &'a Prior> + Clone) -> Option<Held> {
    let any = |o: &str| checks.clone().any(|c| c.outcome == o);
    if any("fail") {
        Some(Held::Failed)
    } else if any("wait") {
        Some(Held::Waiting)
    } else {
        None
    }
}

fn gate(held: Option<Held>, limit: Option<&str>, earlier: Option<Check>) -> Option<Check> {
    let not_run = |why: &str| Some(Check::new(SOURCE, Outcome::Human, format!("Not run: {why}")));
    match held {
        Some(Held::Failed) => not_run("another check failed."),
        Some(Held::Waiting) => Some(Check::new(SOURCE, Outcome::Wait, "Runs once the other checks pass.")),
        None if earlier.is_some() => earlier,
        None => limit.and_then(|why| not_run(&plain(why))),
    }
}

impl Check {
    pub fn new(name: &'static str, outcome: Outcome, detail: impl Into<String>) -> Check {
        Check {
            name,
            outcome,
            detail: detail.into(),
            points: None,
        }
    }
}

pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '`' => out.push('\''),
            '|' => out.push('/'),
            '<' => out.push('‹'),
            '>' => out.push('›'),
            '[' => out.push('('),
            ']' => out.push(')'),
            '@' => out.push_str("@\u{2060}"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyard_core::manifest::is_valid_id;

    fn prior(outcomes: &[&str]) -> Vec<Prior> {
        outcomes.iter().map(|o| Prior { outcome: o.to_string() }).collect()
    }

    fn outcome(held: Option<Held>, earlier: Option<Check>) -> Option<Outcome> {
        gate(held, None, earlier).map(|c| c.outcome)
    }

    #[test]
    fn an_id_cannot_leave_its_folder() {
        for id in ["ripgrep-2", "amdgpu_top", "a.b"] {
            assert!(is_valid_id(id), "{id}");
        }
        for id in ["", "-x", "..", ".x", "a/b", "A"] {
            assert!(!is_valid_id(id), "{id}");
        }
    }

    #[test]
    fn only_a_failed_or_waiting_check_holds_the_source_review_back() {
        let held = |outcomes: &[&str]| held(prior(outcomes).iter());
        assert_eq!(held(&["pass", "noted", "unproven"]), None);
        assert_eq!(held(&["pass", "human"]), None);
        assert_eq!(held(&["human", "wait"]), Some(Held::Waiting));
        assert_eq!(held(&["wait", "fail"]), Some(Held::Failed));

        assert_eq!(outcome(None, None), None);
        assert_eq!(outcome(Some(Held::Waiting), None), Some(Outcome::Wait));
        assert_eq!(outcome(Some(Held::Failed), None), Some(Outcome::Human));
    }

    #[test]
    fn the_workflow_limit_stops_a_review() {
        let held = gate(None, Some("the pull request is a draft."), None).unwrap();
        assert_eq!(
            (held.outcome, held.detail.as_str()),
            (Outcome::Human, "Not run: the pull request is a draft.")
        );
    }

    #[test]
    fn a_job_that_runs_again_does_not_hide_its_new_artifact() {
        let workflow = include_str!("../../../.github/workflows/review.yml");
        let uploads: Vec<&str> = workflow
            .split("- uses: ")
            .filter(|step| step.starts_with("actions/upload-artifact@") && step.contains("\n        id: upload\n"))
            .collect();
        assert_eq!(uploads.len(), 5);
        for step in uploads {
            assert!(step.contains("-${{ github.run_attempt }}\n"), "{step}");
        }
    }

    #[test]
    fn a_push_does_not_keep_a_verdict_without_a_source_review() {
        let workflow = include_str!("../../../.github/workflows/review.yml");
        let (start, _) = READ_ELSEWHERE.split_at("Not run yet: ".len());
        assert_eq!(start, "Not run yet: ");
        assert!(workflow.contains(&format!("grep -qF -e \"{start}\"")));
    }

    #[test]
    fn an_earlier_review_of_the_release_stands_in() {
        let earlier = || {
            Some(Check::new(
                SOURCE,
                Outcome::Pass,
                "From the last review of this release: clean.",
            ))
        };
        let draft = gate(None, Some("the pull request is a draft."), earlier()).unwrap();
        assert_eq!(draft.outcome, Outcome::Pass);
        assert_eq!(outcome(None, earlier()), Some(Outcome::Pass));
        assert_eq!(outcome(Some(Held::Failed), earlier()), Some(Outcome::Human));
        assert_eq!(outcome(Some(Held::Waiting), earlier()), Some(Outcome::Wait));
    }
}
