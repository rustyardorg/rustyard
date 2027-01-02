use super::BuildOptions;
use super::reconcile::Alerts;
use rustyard_core::registry::{App, Index};
use rustyard_core::{receipts, virustotal};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

pub(super) const SCHEMA_VERSION: u32 = 1;
const FILE: &str = "alerts.json";

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Report {
    pub(super) schema_version: u32,
    pub(super) generated_at: String,
    pub(super) alerts: Vec<Alert>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Alert {
    pub(super) id: String,
    pub(super) previous_version: Option<String>,
    pub(super) candidate_version: Option<String>,
    pub(super) offered_version: Option<String>,
    pub(super) outcome: Outcome,
    pub(super) reasons: Vec<Reason>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Outcome {
    KeptPrevious,
    LeftOut,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(super) enum Reason {
    ArchitectureUnknown {
        target: String,
        assets: Vec<String>,
    },
    EqualCandidates {
        target: String,
        assets: Vec<String>,
    },
    FileReplaced {
        asset: String,
        previous_digest: Option<String>,
        candidate_digest: Option<String>,
    },
    RepositoryChanged {
        previous: u64,
        candidate: u64,
    },
    OwnerChanged {
        previous: u64,
        candidate: u64,
    },
    LanguageCheck {
        language: String,
        percent: u8,
        minimum: Option<u8>,
        larger_languages: usize,
    },
    PreviousBlocked,
    UploadSourceChanged,
    AttestationMissing,
    RollingCheckFailed,
    ScanFlagged,
    LookupFailed,
    NoInstallMethod,
    ResolutionFailed,
}

pub(super) fn asset_name(name: &str) -> String {
    if name.contains(['/', '\\', '?', ':']) || name.len() > 255 {
        return "unknown".into();
    }
    name.to_string()
}

pub(super) fn digest(value: &str) -> Option<String> {
    virustotal::sha256_of(value).map(|_| value.to_string())
}

fn version(tag: Option<&str>) -> Option<String> {
    tag.filter(|s| !s.starts_with('/') && !s.contains(['\\', '?', ':']) && s.len() <= 255)
        .map(str::to_string)
}

impl Report {
    pub(super) fn prepare(out: &Path, options: &BuildOptions) -> Result<(), Vec<String>> {
        if out.file_name().is_none_or(|name| name.eq_ignore_ascii_case(FILE)) || out.is_dir() {
            return Err(vec![format!("Choose an index file name other than {FILE}.")]);
        }
        let path = out.with_file_name(FILE);
        if let Ok(existing) = path.canonicalize()
            && [Some(out), options.previous, options.compat]
                .into_iter()
                .flatten()
                .any(|input| input.canonicalize().is_ok_and(|p| p == existing))
        {
            return Err(vec![format!(
                "{} is already in use. Choose another output directory.",
                path.display()
            )]);
        }
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(vec![format!("{}: {e}", path.display())]),
        }
    }

    pub(super) fn from_build(index: &Index, before: &BTreeMap<String, App>, alerts: Alerts) -> Self {
        let alerts = alerts
            .0
            .into_iter()
            .map(|(id, mut entry)| {
                let offered = index.app(&id);
                entry.reasons.sort();
                Alert {
                    previous_version: version(before.get(&id).and_then(|a| a.meta.latest_version.as_deref())),
                    candidate_version: version(entry.candidate_version.as_deref()),
                    offered_version: version(offered.and_then(|a| a.meta.latest_version.as_deref())),
                    outcome: if offered.is_some() {
                        Outcome::KeptPrevious
                    } else {
                        Outcome::LeftOut
                    },
                    reasons: entry.reasons,
                    id,
                }
            })
            .collect();
        Self {
            schema_version: SCHEMA_VERSION,
            generated_at: index.generated_at.clone(),
            alerts,
        }
    }

    pub(super) fn write(&self, out: &Path) -> Result<(), Vec<String>> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| vec![e.to_string()])?;
        receipts::write_atomic(&out.with_file_name(FILE), &bytes).map_err(|e| vec![e.to_string()])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_options;
    use crate::test_support::registry;
    use std::fs;

    #[test]
    fn a_report_must_not_overwrite_a_build_input_or_the_index() {
        let dir = registry("report-input", &[]);
        let file = dir.join(FILE);
        fs::write(&file, "input").unwrap();
        let mut options = build_options(&[]).unwrap();
        assert!(Report::prepare(&file, &options).is_err());
        options.previous = Some(&file);
        assert!(Report::prepare(&dir.join("index.json"), &options).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "input");
        fs::remove_dir_all(dir).unwrap();
    }
}
