use super::report::{Outcome, Reason, Report, SCHEMA_VERSION};
use rustyard_core::manifest::{hides_text, is_valid_id};
use serde_json::json;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::Path;

const NO_ALERT: &str =
    "No alert was recorded for this app in this run. This says nothing about whether it was checked, listed or safe.";

pub(super) fn explain(args: &[&str]) -> Result<String, Vec<String>> {
    let usage = || vec!["usage: rustyard-registry explain <id> [--report <path>] [--json]".into()];
    let mut args = args.iter().copied();
    let id = args.next().filter(|id| is_valid_id(id)).ok_or_else(usage)?;
    let mut path = None;
    let mut json = false;
    while let Some(arg) = args.next() {
        match arg {
            "--json" if !json => json = true,
            "--report" if path.is_none() => {
                let file = args.next().filter(|p| !p.is_empty() && !p.starts_with('-'));
                path = Some(file.ok_or_else(usage)?);
            }
            _ => return Err(usage()),
        }
    }

    let report = read(Path::new(path.unwrap_or("alerts.json")))?;
    let alert = report.alerts.iter().find(|a| a.id == id);
    if json {
        let checks: Vec<_> = alert.iter().flat_map(|a| &a.reasons).map(|r| describe(r).1).collect();
        let result = json!({
            "schema_version": report.schema_version,
            "generated_at": report.generated_at,
            "id": id,
            "alert": alert,
            "next_checks": checks,
            "message": alert.is_none().then_some(NO_ALERT),
        });
        return Ok(visible(&result.to_string()));
    }

    let header = format!("{id} at {}", visible(&report.generated_at));
    let Some(a) = alert else {
        return Ok(format!("{header}\n{NO_ALERT}"));
    };
    let version = |v: &Option<String>| visible(v.as_deref().unwrap_or("unknown"));
    let offered = match a.outcome {
        Outcome::KeptPrevious => format!("{} (kept previous)", version(&a.offered_version)),
        Outcome::LeftOut => "none (left out)".into(),
    };
    let mut text = format!(
        "{header}\nPrevious: {}\nCandidate: {}\nOffered: {offered}",
        version(&a.previous_version),
        version(&a.candidate_version)
    );
    for reason in &a.reasons {
        let (fact, check) = describe(reason);
        write!(text, "\n- {}\n  Next: {check}", visible(&fact)).unwrap();
    }
    Ok(text)
}

fn read(path: &Path) -> Result<Report, Vec<String>> {
    #[derive(serde::Deserialize)]
    struct Header {
        schema_version: u32,
    }

    let bytes = std::fs::read(path).map_err(|e| vec![format!(
        "could not read {} ({e}). Use --report with alerts.json from the index artifact. Older runs have no report.",
        visible(&path.to_string_lossy())
    )])?;
    let invalid = || vec!["invalid registry report. Extract alerts.json again from the index artifact.".into()];
    let Header { schema_version } = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    if schema_version != SCHEMA_VERSION {
        return Err(vec![format!(
            "unsupported report schema {schema_version}. Use a rustyard-registry that reads this version."
        )]);
    }
    let report: Report = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
    let mut ids = BTreeSet::new();
    if report.generated_at.trim().is_empty()
        || report.alerts.iter().any(|a| {
            !is_valid_id(&a.id)
                || !ids.insert(&a.id)
                || a.reasons.is_empty()
                || match a.outcome {
                    Outcome::LeftOut => a.offered_version.is_some(),
                    Outcome::KeptPrevious => a.offered_version != a.previous_version,
                }
        })
    {
        return Err(invalid());
    }
    Ok(report)
}

fn visible(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if hides_text(c) || matches!(c, '\u{2028}' | '\u{2029}') {
            write!(out, "\\u{:04x}", c as u32).unwrap();
        } else {
            out.push(c);
        }
    }
    out
}

fn describe(reason: &Reason) -> (String, &'static str) {
    match reason {
        Reason::ArchitectureUnknown { target, assets } => (
            format!("No architecture stated for {target}: {}", assets.join(", ")),
            "Check the publisher's supported CPUs against the manifest's arches.",
        ),
        Reason::EqualCandidates { target, assets } => (
            format!("Equally good matches for {target}: {}", assets.join(", ")),
            "Compare the file names with the manifest's asset_pattern for that platform.",
        ),
        Reason::FileReplaced {
            asset,
            previous_digest,
            candidate_digest,
        } => (
            format!(
                "Replaced {asset}: {} -> {}",
                previous_digest.as_deref().unwrap_or("unknown"),
                candidate_digest.as_deref().unwrap_or("unknown")
            ),
            "Check the recorded digests against the publisher's release records for this tag.",
        ),
        Reason::RepositoryChanged { previous, candidate } => (
            format!("GitHub repository ID changed from {previous} to {candidate}"),
            "Check the manifest's repository against the publisher's project and transfer history.",
        ),
        Reason::OwnerChanged { previous, candidate } => (
            format!("GitHub owner ID changed from {previous} to {candidate}"),
            "Check who owned the repository when the release was published.",
        ),
        Reason::LanguageCheck {
            language,
            percent,
            minimum,
            larger_languages,
        } => {
            let threshold = minimum
                .map(|m| format!(" (minimum {m}%, must rank first or second)"))
                .unwrap_or_default();
            (
                format!(
                    "Language check failed: {language} accounts for {percent}%{threshold}. Languages with more code: {larger_languages}"
                ),
                "Check the repository's language totals and rank against the registry rules.",
            )
        }
        Reason::PreviousBlocked => (
            "The previous version was blocked, so it could not be kept.".into(),
            "Check the block for that version in registry/security.toml at the run's commit.",
        ),
        Reason::UploadSourceChanged => (
            "The files no longer all show a GitHub Actions upload.".into(),
            "Compare the uploaders of the previous and candidate release files.",
        ),
        Reason::AttestationMissing => (
            "The candidate lacks previously recorded build attestations.".into(),
            "Compare the GitHub attestations for each offered file and its replacement.",
        ),
        Reason::RollingCheckFailed => (
            "The rolling release check failed.".into(),
            "Compare the tag, upload times and workflow run in this build's log.",
        ),
        Reason::ScanFlagged => (
            "VirusTotal flagged release files.".into(),
            "Review the file names and scan results in this run's alerts.md.",
        ),
        Reason::LookupFailed => (
            "The registry could not retrieve data for this app.".into(),
            "Find the failed request for this ID in the Registry run log.",
        ),
        Reason::NoInstallMethod => (
            "No installation method matched any platform.".into(),
            "Compare this release's files with the manifest's packages and install settings.",
        ),
        Reason::ResolutionFailed => (
            "The registry could not resolve the app. Further details are unknown.".into(),
            "Find this ID in the Registry run log for the failed check.",
        ),
    }
}
