use super::BuildOptions;
use super::json::write_json;
use super::new_projects::{SCAN_BUDGET, check_attestations, hold_weaker_releases, leave_out_unscanned_listings};
use super::new_releases::with_new_releases;
use super::reconcile::{Alerts, keep_failed, reconcile, release_blocked};
use super::report::{Reason, Report};
use super::resolve::{Failure, resolve_each};
use super::validate::{features, read_languages, validate, without_blocked};
use super::{advisories, known_points, review, rolling, verified};
use rustyard_core::good_to_know::Point;
use rustyard_core::manifest::{Build, Manifest};
use rustyard_core::policy::{Accept, Policy, established, large, now_secs, rfc3339};
use rustyard_core::registry::{App, Index, SCHEMA};
use rustyard_core::{assets, compat, github, self_update};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn reuse(
    manifests: Vec<Manifest>,
    previous: Vec<App>,
    accepted: &[Accept],
    policy: &Policy,
) -> (Vec<App>, Vec<Manifest>) {
    let mut known: BTreeMap<String, App> = previous.into_iter().map(|a| (a.manifest.id.clone(), a)).collect();
    let (mut same, mut changed) = (Vec::new(), Vec::new());
    for m in manifests {
        match known.remove(&m.id) {
            Some(mut a)
                if same_manifest(&a, &m)
                    && !release_blocked(&a, policy)
                    && !newly_accepted(&m.id, accepted, policy) =>
            {
                relabel(&mut a, now_secs());
                same.push(a)
            }
            _ => changed.push(m),
        }
    }
    (same, changed)
}

fn newly_accepted(id: &str, accepted: &[Accept], policy: &Policy) -> bool {
    policy.accept.iter().any(|a| a.app == id && !accepted.contains(a))
}

fn accepts_taken_into_account(policy: &Policy, alerts: &Alerts) -> Vec<Accept> {
    policy
        .accept
        .iter()
        .filter(|a| !alerts.0.contains_key(&a.app))
        .cloned()
        .collect()
}

pub(super) fn same_manifest(previous: &App, m: &Manifest) -> bool {
    let mut known = previous.manifest.clone();
    known.unofficial.clone_from(&previous.meta.unofficial);
    known.keywords.clone_from(&previous.meta.keywords);
    known.language.clone_from(&previous.meta.language);
    known.good_to_know.clone_from(&m.good_to_know);
    known.build = previous.meta.source_build.as_ref().map(|b| Build {
        package: b.package.clone(),
        platforms: b.platforms.clone(),
    });
    for (os, o) in &mut known.install {
        o.emulation = !previous.meta.native_only.contains(os);
    }
    known == *m
}

fn relabel(app: &mut App, now: u64) {
    if let Some(created) = app.meta.created_at.as_deref() {
        app.meta.new_project = !established(app.meta.stars, Some(created), now);
        app.meta.large_repo = large(app.meta.stars, Some(created), now);
    }
}

fn sample(manifests: &[Manifest], n: usize) -> BTreeSet<String> {
    let mut ids: Vec<&str> = manifests.iter().map(|m| m.id.as_str()).collect();
    ids.sort_unstable();
    if n == 0 || ids.is_empty() {
        return BTreeSet::new();
    }
    let step = (ids.len() / n).max(1);
    ids.into_iter().step_by(step).take(n).map(str::to_string).collect()
}

pub(super) fn attach(dir: &Path, index: &Path, out: &Path) -> Result<(), Vec<String>> {
    let (manifests, incumbents, _) = validate(dir)?;
    let (features, mut claims) = features(dir, &manifests, &incumbents)?;
    let at = |e: String| vec![format!("{}: {e}", index.display())];
    let bytes = std::fs::read(index).map_err(|e| at(e.to_string()))?;
    let mut index = Index::parse(&bytes).map_err(|e| at(e.to_string()))?;
    for app in index.every_app_mut() {
        app.meta.features = claims.remove(app.id()).unwrap_or_default();
    }
    index.features = features;
    index.validate().map_err(|e| vec![e.to_string()])?;
    write_json(out, &index)
}

pub(super) fn build(dir: &Path, out: &Path, options: &BuildOptions) -> Result<(), Vec<String>> {
    Report::prepare(out, options)?;
    let BuildOptions {
        previous,
        full,
        releases,
        sample: sample_size,
        compat,
    } = *options;
    let (manifests, incumbents, policy) = validate(dir)?;
    let languages = read_languages(dir)?;
    let (features, mut claims) = features(dir, &manifests, &incumbents)?;
    let mut in_files: BTreeMap<String, Vec<Point>> = manifests
        .iter()
        .filter_map(|m| Some((m.id.clone(), m.good_to_know.clone()?)))
        .collect();
    let compat = match compat {
        Some(p) => {
            let at = |e: String| vec![format!("{}: {e}", p.display())];
            let bytes = std::fs::read(p).map_err(|e| at(e.to_string()))?;
            Some(compat::Results::parse(&bytes).map_err(|e| at(e.to_string()))?)
        }
        None => None,
    };
    let (previous, accepted, written) = match previous {
        Some(p) => {
            let at = |e: String| vec![format!("{}: {e}", p.display())];
            let bytes = std::fs::read(p).map_err(|e| at(e.to_string()))?;
            let mut index = Index::parse(&bytes).map_err(|e| at(e.to_string()))?;
            let written = index.generated_at.clone();
            let accepted = std::mem::take(&mut index.accepted);
            (index.into_every_app(), accepted, written)
        }
        None => (Vec::new(), Vec::new(), String::new()),
    };
    let before: BTreeMap<String, App> = previous.iter().map(|a| (a.manifest.id.clone(), a.clone())).collect();
    let manifests = without_blocked(manifests, &policy);
    let (mut apps, changed) = if full {
        (Vec::new(), manifests)
    } else {
        let mut chosen = sample(&manifests, sample_size);
        if releases {
            chosen.extend(with_new_releases(&previous, &written, now_secs()));
        }
        let (fresh, rest): (Vec<_>, Vec<_>) = manifests.into_iter().partition(|m| chosen.contains(&m.id));
        let (apps, mut changed) = reuse(rest, previous, &accepted, &policy);
        changed.extend(fresh);
        (apps, changed)
    };
    println!("{} applications unchanged, {} to look up", apps.len(), changed.len());
    let new_or_edited = new_or_edited(&changed, &before);
    let mut alerts = Alerts::default();
    let (mut resolved, mut failed) = resolve_each(changed, &languages, &policy);
    let mut reviewed = BTreeMap::new();
    resolved.retain(|r| {
        let id = r.app.id();
        if !new_or_edited.contains(id) {
            return true;
        }
        match known_points::reviewed(id) {
            Ok(found) => {
                reviewed.extend(found.map(|g| (id.to_string(), g)));
                true
            }
            Err(e) => {
                failed.push((
                    id.to_string(),
                    Failure {
                        message: e,
                        reason: Reason::LookupFailed,
                        version: r.app.meta.latest_version.clone(),
                    },
                ));
                false
            }
        }
    });
    apps.extend(keep_failed(failed, &before, &policy, &mut alerts)?);
    let found: Option<BTreeMap<String, App>> = (full && !before.is_empty()).then(|| {
        resolved
            .iter()
            .map(|r| (r.app.id().to_string(), r.app.clone()))
            .collect()
    });
    let mut budget = verified::BUDGET;
    verified::mark(&mut resolved, &before, &mut verified::GitHub, &mut budget);
    let db = if resolved.is_empty() {
        None
    } else {
        advisories::Db::download()
            .inspect_err(|e| println!("advisory database not read, so apps keep their advisories: {e}"))
            .ok()
    };
    advisories::mark(
        &mut resolved,
        &before,
        db.as_ref(),
        &mut advisories::GitHub,
        &mut advisories::CratesIo::default(),
    );
    let followed = rolling::accept_rebuilds(&policy, &resolved, &before, &mut rolling::GitHub, &mut alerts);
    apps.extend(reconcile(resolved, &before, &followed, &mut alerts));
    if let Some(a) = apps.iter().find(|a| release_blocked(a, &policy)) {
        return Err(vec![format!("{}: the index would offer a blocked release", a.id())]);
    }
    check_attestations(&mut apps, &before, &policy, &mut |owner, repo, sha| {
        github::attested(owner, repo, sha).map_err(|e| e.to_string())
    });
    hold_weaker_releases(&mut apps, &before, &policy, &mut alerts);
    match review::VirusTotal::from_env() {
        Some(mut vt) => {
            let mut budget = SCAN_BUDGET;
            leave_out_unscanned_listings(&mut apps, &before, &policy, &mut alerts, &mut vt, &mut budget);
        }
        None => println!("VIRUSTOTAL_API_KEY is not set: new listings are offered without a scan"),
    }
    let settled = found.map(|found| settled(&apps, &found, &alerts));
    let rustyard = github::latest_release(self_update::OWNER, self_update::REPO)
        .map_err(|e| vec![format!("Rustyard's own release: {e}")])?
        .map(|r| self_update::Release {
            version: r.tag_name.clone(),
            assets: r.assets(),
        });
    for a in &mut apps {
        assets::prune(&a.manifest, &mut a.meta.assets);
        a.meta.tested = tests_of(a, compat.as_ref());
        a.meta.features = claims.remove(a.id()).unwrap_or_default();
        let (file, review) = (in_files.remove(a.id()), reviewed.remove(a.id()));
        a.meta.good_to_know = known_points::chosen(file.as_deref(), review, before.get(a.id()));
    }
    apps.sort_by(|a, b| a.manifest.id.cmp(&b.manifest.id));
    let sections = languages.sections(&mut apps);
    let index = Index {
        schema: SCHEMA,
        generated_at: rfc3339(now_secs()),
        apps,
        sections,
        incumbents,
        rustyard,
        blocked: policy.block.clone(),
        accepted: accepts_taken_into_account(&policy, &alerts),
        features,
    };
    index.validate().map_err(|e| vec![e.to_string()])?;
    write_build(out, &index, &before, alerts, settled)
}

fn write_build(
    out: &Path,
    index: &Index,
    before: &BTreeMap<String, App>,
    alerts: Alerts,
    settled: Option<String>,
) -> Result<(), Vec<String>> {
    let json = serde_json::to_string(index).map_err(|e| vec![e.to_string()])?;
    std::fs::write(out, json + "\n").map_err(|e| vec![format!("{}: {e}", out.display())])?;
    println!("wrote {} applications to {}", index.every_app().count(), out.display());
    let alerts_file = out.with_file_name("alerts.md");
    if alerts.0.is_empty() {
        let _ = std::fs::remove_file(&alerts_file);
    } else {
        std::fs::write(&alerts_file, alerts.markdown()).map_err(|e| vec![format!("{}: {e}", alerts_file.display())])?;
        println!(
            "{} applications need a maintainer: see {}",
            alerts.0.len(),
            alerts_file.display()
        );
    }
    let settled_file = out.with_file_name("settled.txt");
    match settled {
        Some(list) => {
            std::fs::write(&settled_file, list).map_err(|e| vec![format!("{}: {e}", settled_file.display())])?
        }
        None => {
            let _ = std::fs::remove_file(&settled_file);
        }
    }
    Report::from_build(index, before, alerts).write(out)
}

fn settled(apps: &[App], found: &BTreeMap<String, App>, alerts: &Alerts) -> String {
    apps.iter()
        .filter(|a| !alerts.0.contains_key(a.id()))
        .filter(|a| found.get(a.id()).is_some_and(|f| verified::same_files(a, f)))
        .map(|a| match a.meta.latest_version.as_deref() {
            Some(version) => format!("{} {version}\n", a.id()),
            None => format!("{}\n", a.id()),
        })
        .collect()
}

fn new_or_edited(manifests: &[Manifest], before: &BTreeMap<String, App>) -> BTreeSet<String> {
    if before.is_empty() {
        println!("no published index to start from, so no application gets its Good to know points");
        return BTreeSet::new();
    }
    manifests
        .iter()
        .filter(|m| !before.get(&m.id).is_some_and(|prev| same_manifest(prev, m)))
        .map(|m| m.id.clone())
        .collect()
}

fn tests_of(app: &App, compat: Option<&compat::Results>) -> Vec<compat::Report> {
    match compat {
        Some(results) => results.current(app),
        None => app.meta.tested.iter().filter(|r| r.describes(app)).cloned().collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::explain::explain;
    use crate::release_files::files;
    use crate::report::Outcome;
    use crate::test_support::{NEW, SHA, TAR, app, new_project, registry, release, snapshot};
    use rustyard_core::platform::{Os, Platform};
    use rustyard_core::registry::{SourceBuild, bundled};
    use std::fs;

    #[test]
    fn explain_reads_the_build_decision_and_a_clean_rerun_clears_it() {
        let dir = registry("explain", &[]);
        let out = dir.join("index.json");
        let path = dir.join("alerts.json");
        let md = dir.join("alerts.md");
        let settled_file = dir.join("settled.txt");
        let old = app("v1", None, None, &[]);
        let before = BTreeMap::from([("tool".into(), old.clone())]);
        let mut candidate = release("v2", NEW);
        candidate.assets[0].name = "Sample.dmg".into();
        candidate.assets[0].browser_download_url = "https://example.com/file?token=private".into();
        let failure = files(&old.manifest, Some(&candidate)).err().unwrap();
        let mut alerts = Alerts::default();
        let apps = keep_failed(vec![("tool".into(), failure)], &before, &Policy::default(), &mut alerts).unwrap();
        assert_eq!(apps, [old]);
        let index = snapshot(apps);
        let list = settled(&index.apps, &before, &alerts);
        let markdown = alerts.markdown();
        write_build(&out, &index, &before, alerts, Some(list)).unwrap();
        assert_eq!(Index::parse(&fs::read(&out).unwrap()).unwrap(), index);
        assert_eq!(fs::read_to_string(&md).unwrap(), markdown);
        assert_eq!(fs::read_to_string(&settled_file).unwrap(), "");
        assert!(!fs::read_to_string(&path).unwrap().contains("private"));
        let report = path.to_str().unwrap();
        let text = explain(&["tool", "--report", report]).unwrap();
        assert!(text.contains("Previous: v1\nCandidate: v2\nOffered: v1 (kept previous)"));
        assert!(text.contains("No architecture stated for macos-x86_64: Sample.dmg"));
        let json = explain(&["tool", "--json", "--report", report]).unwrap();
        let result: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(result["generated_at"], index.generated_at);
        assert_eq!(result["alert"]["reasons"][0]["kind"], "architecture_unknown");

        write_build(&out, &index, &before, Alerts::default(), None).unwrap();
        assert!(!md.exists() && !settled_file.exists());
        let empty: Report = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert!(empty.alerts.is_empty());
        let options = crate::build_options(&[]).unwrap();
        assert!(build(&dir.join("missing"), &out, &options).is_err());
        assert!(!path.exists());
        fs::create_dir(&path).unwrap();
        assert!(write_build(&out, &index, &before, Alerts::default(), None).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_report_follows_the_final_index_and_includes_only_recorded_alerts() {
        let a = app("v1", None, None, &[]);
        let mut other = a.clone();
        other.manifest.id = "other".into();
        let before = BTreeMap::from([("tool".into(), a), ("other".into(), other.clone())]);
        let blocked =
            Policy::parse("[[block]]\napp = \"tool\"\nversions = [\"v1\"]\nreason = \"x\"\ndate = \"2026-12-17\"\n")
                .unwrap();
        let run = |order: [&str; 3]| {
            let failed = order.map(|id| {
                (
                    id.to_string(),
                    Failure {
                        message: "private response and local path".into(),
                        reason: Reason::LookupFailed,
                        version: None,
                    },
                )
            });
            let mut alerts = Alerts::default();
            let apps = keep_failed(failed.into(), &before, &blocked, &mut alerts).unwrap();
            assert_eq!(apps, [other.clone()]);
            let ids: Vec<_> = alerts.0.keys().cloned().collect();
            let report = Report::from_build(&snapshot(apps), &before, alerts);
            assert_eq!(ids, report.alerts.iter().map(|a| a.id.clone()).collect::<Vec<_>>());
            assert_eq!(report.alerts[0].previous_version, None);
            assert_eq!(report.alerts[0].reasons, [Reason::LookupFailed]);
            assert_eq!(report.alerts[0].outcome, Outcome::LeftOut);
            assert_eq!(report.alerts[1].outcome, Outcome::KeptPrevious);
            assert_eq!(report.alerts[2].previous_version.as_deref(), Some("v1"));
            assert_eq!(report.alerts[2].outcome, Outcome::LeftOut);
            assert!(report.alerts[2].offered_version.is_none());
            assert!(report.alerts[2].reasons.contains(&Reason::PreviousBlocked));
            let json = serde_json::to_string(&report).unwrap();
            assert!(!json.contains("private"));
            json
        };
        assert_eq!(run(["tool", "other", "first"]), run(["first", "tool", "other"]));
    }

    #[test]
    fn only_changed_manifests_are_looked_up() {
        let previous = Index::parse(bundled().as_bytes()).unwrap().apps;
        let mut manifests: Vec<_> = previous.iter().map(|a| a.manifest.clone()).collect();
        manifests[0].name.push('!');
        manifests[1].id = "new-app".into();
        let (same, changed) = reuse(manifests, previous.clone(), &[], &Policy::default());
        assert_eq!(same, previous[2..]);
        assert_eq!(changed.len(), 2);
    }

    #[test]
    fn an_entry_with_unofficial_and_keywords_is_reused_until_they_change() {
        let mut m = app("v1", Some(1), Some(9), &[]).manifest;
        m.unofficial = Some("Discord".into());
        m.keywords = vec!["chat".into()];
        let mut prev = app("v1", Some(1), Some(9), &[]);
        prev.meta.unofficial.clone_from(&m.unofficial);
        prev.meta.keywords.clone_from(&m.keywords);
        assert!(same_manifest(&prev, &m));
        m.keywords.push("voice".into());
        assert!(!same_manifest(&prev, &m));
    }

    #[test]
    fn only_new_and_edited_apps_have_their_review_read() {
        let known = app("v1", Some(1), Some(9), &[]);
        let before = BTreeMap::from([(known.manifest.id.clone(), known.clone())]);
        let mut manifests = vec![known.manifest.clone(), known.manifest.clone()];
        manifests[1].id = "new-app".into();
        assert_eq!(
            new_or_edited(&manifests, &before),
            BTreeSet::from(["new-app".to_string()])
        );
        manifests[0].name.push('!');
        assert_eq!(new_or_edited(&manifests, &before).len(), 2);
        assert!(new_or_edited(&manifests, &BTreeMap::new()).is_empty());
    }

    #[test]
    fn an_entry_is_built_again_when_emulation_changes() {
        let install = |emulation: &str| {
            Manifest::parse(
                &format!("name = \"x\"\nrepository = \"https://github.com/a/x\"\n[install.windows]\ntype = \"zip\"\n{emulation}"),
                "x",
            )
            .unwrap()
        };
        let (usual, native) = (install(""), install("emulation = false"));
        let mut prev = app("v1", Some(1), Some(9), &[]);
        prev.manifest = serde_json::from_value(serde_json::to_value(&native).unwrap()).unwrap();
        prev.meta.native_only = native.native_only();
        assert!(same_manifest(&prev, &native));
        assert!(!same_manifest(&prev, &usual));
    }

    #[test]
    fn an_entry_is_built_again_when_its_source_build_changes() {
        let on = |platforms: &str| {
            let text = format!(
                "name = \"x\"\nrepository = \"https://github.com/a/x\"\n[build]\npackage = \"x\"\nplatforms = [{platforms}]\n"
            );
            Manifest::parse(&text, "x").unwrap()
        };
        let (mac, both) = (on("\"macos\""), on("\"macos\", \"linux\""));
        let mut prev = app("v1", Some(1), Some(9), &[]);
        prev.manifest = serde_json::from_value(serde_json::to_value(&mac).unwrap()).unwrap();
        prev.meta.source_build = Some(SourceBuild {
            package: "x".into(),
            commit: "a1".repeat(20),
            platforms: vec![Os::Macos],
        });
        assert!(same_manifest(&prev, &mac));
        assert!(!same_manifest(&prev, &both));
    }

    #[test]
    fn reused_entries_are_relabelled() {
        let mut a = new_project(&[TAR]);
        a.meta.new_project = false;
        a.meta.stars = 5;
        a.meta.created_at = Some("2026-12-01T00:00:00Z".into());
        relabel(&mut a, 1_797_500_000);
        assert!(a.meta.new_project);
        a.meta.stars = 500;
        a.meta.created_at = Some("2024-01-01T00:00:00Z".into());
        relabel(&mut a, 1_797_500_000);
        assert!(!a.meta.new_project);
        assert!(!a.meta.large_repo);
        a.meta.stars = 12_000;
        relabel(&mut a, 1_797_500_000);
        assert!(a.meta.large_repo);
        a.meta.created_at = None;
        a.meta.new_project = true;
        relabel(&mut a, 1_797_500_000);
        assert!(a.meta.new_project);
    }

    #[test]
    fn a_newly_blocked_release_is_looked_up_again() {
        let previous = vec![app("v1", None, None, &[])];
        let manifests = vec![previous[0].manifest.clone()];
        let policy =
            Policy::parse("[[block]]\napp = \"tool\"\nversions = [\"v1\"]\nreason = \"x\"\ndate = \"2026-12-17\"\n")
                .unwrap();
        let (same, changed) = reuse(manifests.clone(), previous.clone(), &[], &policy);
        assert!(same.is_empty());
        assert_eq!(changed.len(), 1);
        assert_eq!(reuse(manifests, previous, &[], &Policy::default()).0.len(), 1);
    }

    #[test]
    fn an_app_is_looked_up_once_for_each_new_accept() {
        let previous = vec![app("v1", None, None, &[])];
        let manifests = vec![previous[0].manifest.clone()];
        let looked_up = |accepted: &[Accept], policy: &Policy| {
            reuse(manifests.clone(), previous.clone(), accepted, policy).1.len() == 1
        };
        let older = "[[accept]]\napp = \"tool\"\nrepo_id = 1\n";
        let before = Policy::parse(older).unwrap().accept;
        for change in [
            format!("sha256 = [\"{SHA}\"]"),
            "version = \"v1\"".into(),
            "repo_id = 2".into(),
            "owner_id = 2".into(),
            "rolling = \"nightly\"\nworkflow = \".github/workflows/nightly.yml\"".into(),
        ] {
            let policy = Policy::parse(&format!("{older}[[accept]]\napp = \"tool\"\n{change}\n")).unwrap();
            assert!(looked_up(&before, &policy), "{change}");
            assert!(!looked_up(&policy.accept, &policy), "{change}");
        }
        let other_app = Policy::parse("[[accept]]\napp = \"other\"\nversion = \"v1\"\n").unwrap();
        assert!(!looked_up(&[], &other_app));
    }

    #[test]
    fn an_accept_waits_for_a_lookup_without_an_alert() {
        let policy =
            Policy::parse("[[accept]]\napp = \"tool\"\nrepo_id = 1\n[[accept]]\napp = \"other\"\nversion = \"v1\"\n")
                .unwrap();
        assert_eq!(accepts_taken_into_account(&policy, &Alerts::default()), policy.accept);
        let mut alerts = Alerts::default();
        alerts.add("tool", "Not looked up: x".into());
        assert_eq!(accepts_taken_into_account(&policy, &alerts), policy.accept[1..]);
    }

    #[test]
    fn only_an_app_offered_as_found_and_without_an_alert_is_settled() {
        let (old, new) = (format!("sha256:{SHA}"), format!("sha256:{}", "b".repeat(64)));
        let offered = app("v2", None, None, &[(TAR, &new)]);
        let as_found = BTreeMap::from([("tool".to_string(), offered.clone())]);
        let apps = [offered];
        assert_eq!(settled(&apps, &as_found, &Alerts::default()), "tool v2\n");

        let mut alerts = Alerts::default();
        alerts.add("tool", "Held: x".into());
        assert_eq!(settled(&apps, &as_found, &alerts), "");
        assert_eq!(settled(&apps, &BTreeMap::new(), &Alerts::default()), "");
        assert_eq!(settled(&[], &as_found, &Alerts::default()), "");

        let previous_release = [app("v1", None, None, &[(TAR, &old)])];
        assert_eq!(settled(&previous_release, &as_found, &Alerts::default()), "");
        let previous_files = [app("v2", None, None, &[(TAR, &old)])];
        assert_eq!(settled(&previous_files, &as_found, &Alerts::default()), "");
    }

    #[test]
    fn an_app_without_a_release_is_settled_by_its_id() {
        let mut a = app("v1", None, None, &[]);
        a.meta.latest_version = None;
        let as_found = BTreeMap::from([("tool".to_string(), a.clone())]);
        assert_eq!(settled(&[a], &as_found, &Alerts::default()), "tool\n");
    }

    #[test]
    fn a_sample_is_spread_over_the_registry_and_the_same_each_time() {
        let manifests: Vec<Manifest> = Index::parse(bundled().as_bytes())
            .unwrap()
            .apps
            .into_iter()
            .map(|a| a.manifest)
            .collect();
        let picked = sample(&manifests, 10);
        assert_eq!(picked.len(), 10);
        assert_eq!(picked, sample(&manifests, 10));
        let mut ids: Vec<&str> = manifests.iter().map(|m| m.id.as_str()).collect();
        ids.sort_unstable();
        let last = ids.iter().rposition(|id| picked.contains(*id)).unwrap();
        assert!(last >= ids.len() * 8 / 10, "the sample reaches the end of the alphabet");
        assert!(sample(&manifests, 0).is_empty());
        assert_eq!(sample(&manifests, 10_000).len(), manifests.len());
    }

    #[test]
    fn the_index_carries_only_tests_of_the_offered_release() {
        use rustyard_core::platform::Arch;
        let linux = Platform {
            os: Os::Linux,
            arch: Arch::X86_64,
        };
        let test = |version: &str| compat::Report {
            platform: linux,
            version: version.into(),
            sha256: Some(SHA.into()),
            outcome: compat::Outcome::Starts,
            tested_at: "2026-12-18T10:00:00Z".into(),
            detail: None,
        };
        let digest = format!("sha256:{SHA}");
        let mut a = app("v2", None, None, &[(TAR, &digest)]);
        let mut results = compat::Results::new();
        results.record("tool", test("v1"));
        assert!(tests_of(&a, Some(&results)).is_empty());
        results.record("tool", test("v2"));
        assert_eq!(tests_of(&a, Some(&results)), vec![test("v2")]);

        a.meta.tested = vec![test("v2")];
        assert_eq!(tests_of(&a, None), vec![test("v2")], "kept without a results file");
        a.meta.latest_version = Some("v3".into());
        assert!(tests_of(&a, None).is_empty(), "dropped once a newer release is offered");
    }
}
