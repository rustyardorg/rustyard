use crate::download::Folder;
use crate::request::Request;
use serde::Deserialize;
use std::path::Path;
use std::process::{Command, Stdio};

// EXTERNAL: a pull request can change its own `pull_request` workflows and upload an artifact with any name. A `pull_request_target` run always uses main's.
const CHECK: (&str, &str) = ("pull_request_target", ".github/workflows/review.yml");
// EXTERNAL: only people with write access can start a `workflow_dispatch` run, and it uses the workflow of the branch they name.
const ACCEPTED: (&str, &str) = ("workflow_dispatch", ".github/workflows/source-review.yml");
const REQUEST: &str = "source-request";

#[derive(Deserialize)]
struct Artifacts {
    artifacts: Vec<serde_json::Value>,
}

#[derive(Deserialize)]
struct Artifact {
    id: u64,
    name: String,
    expired: bool,
    created_at: String,
    workflow_run: RunId,
}

#[derive(Deserialize)]
struct RunId {
    id: u64,
    head_sha: String,
}

#[derive(Deserialize)]
struct Run {
    event: String,
    path: String,
    head_branch: Option<String>,
}

impl Run {
    fn is(&self, origin: (&str, &str)) -> bool {
        (self.event.as_str(), self.path.as_str()) == origin
    }

    fn reviews(&self) -> bool {
        self.is(CHECK) || self.is(ACCEPTED) && self.head_branch.as_deref() == Some("main")
    }
}

fn actions() -> Result<String, String> {
    let repo = std::env::var("GITHUB_REPOSITORY").map_err(|_| "GITHUB_REPOSITORY is not set")?;
    Ok(format!("repos/{repo}/actions"))
}

pub fn fetch_request(artifact: &str, out: &Path) -> Result<(), String> {
    let id: u64 = artifact.parse().map_err(|_| "the artifact is not a number")?;
    let actions = actions()?;
    let found = api(&format!("{actions}/artifacts/{id}")).ok_or("no such artifact")?;
    let found: Artifact = serde_json::from_slice(&found).map_err(|e| format!("the artifact: {e}"))?;
    let run = found.workflow_run;
    if found.name != REQUEST || found.expired {
        return Err("the artifact is not a request to read source".into());
    }
    if !run_of(&actions, run.id).is_some_and(|r| r.is(CHECK)) {
        return Err("the request does not come from the New app check".into());
    }
    let bytes = api(&format!("{actions}/artifacts/{id}/zip")).ok_or("the request could not be fetched")?;
    let work = Folder::new("source-request")?;
    let zip = work.0.join("request.zip");
    std::fs::write(&zip, bytes).map_err(|e| e.to_string())?;
    if !unzip(&zip, &work.0) {
        return Err("the request could not be unpacked".into());
    }
    let text = std::fs::read_to_string(work.0.join("request.json")).map_err(|e| format!("request.json: {e}"))?;
    let request: Request = serde_json::from_str(&text).map_err(|e| format!("request.json: {e}"))?;
    std::fs::write(out, text).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("pr={}\nrun={}\nsha={}", request.pr, run.id, run.head_sha);
    Ok(())
}

pub fn fetch(pr: &str, out: &Path) -> Result<(), String> {
    let actions = actions()?;
    std::fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let Some(listed) = api(&format!("{actions}/artifacts?name=source-reviews-{pr}&per_page=100")) else {
        println!("::warning::Could not list earlier source reviews.");
        return Ok(());
    };
    let work = Folder::new("kept-reviews")?;
    let zip = work.0.join("reviews.zip");
    for artifact in newest_first(&listed) {
        let run = artifact.workflow_run.id;
        if !run_of(&actions, run).is_some_and(|r| r.reviews()) {
            continue;
        }
        let Some(bytes) = api(&format!("{actions}/artifacts/{}/zip", artifact.id)) else {
            continue;
        };
        if std::fs::write(&zip, bytes).is_ok() && unzip(&zip, out) {
            println!("Reusing the source reviews of run {run}.");
            return Ok(());
        }
    }
    println!("No earlier source reviews.");
    Ok(())
}

fn newest_first(listed: &[u8]) -> Vec<Artifact> {
    let listed = serde_json::from_slice::<Artifacts>(listed).map_or_else(
        |e| {
            eprintln!("the list of source reviews: {e}");
            Vec::new()
        },
        |l| l.artifacts,
    );
    let mut artifacts: Vec<Artifact> = listed
        .into_iter()
        .filter_map(|a| serde_json::from_value(a).ok())
        .collect();
    artifacts.retain(|a| !a.expired);
    artifacts.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    artifacts.reverse();
    artifacts
}

fn run_of(actions: &str, run: u64) -> Option<Run> {
    serde_json::from_slice(&api(&format!("{actions}/runs/{run}"))?).ok()
}

fn unzip(zip: &Path, out: &Path) -> bool {
    Command::new("unzip")
        .arg("-qo")
        .arg(zip)
        .arg("-d")
        .arg(out)
        .stdin(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn api(path: &str) -> Option<Vec<u8>> {
    let out = Command::new("gh")
        .args(["api", path])
        .stderr(Stdio::inherit())
        .output()
        .ok()?;
    out.status.success().then_some(out.stdout)
}

#[cfg(test)]
mod tests {
    use super::newest_first;

    #[test]
    fn an_artifact_without_a_run_hides_no_other() {
        let listed = br#"{"artifacts":[
            {"id":1,"expired":false,"created_at":"2026-12-02","workflow_run":null},
            {"id":2,"name":"source-reviews-7","expired":false,"created_at":"2026-12-01",
             "workflow_run":{"id":9,"head_sha":"abc"}}]}"#;
        assert_eq!(newest_first(listed).iter().map(|a| a.id).collect::<Vec<_>>(), [2]);
    }
}
