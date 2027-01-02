use super::audit::{AppReview, Check, FileRef, Outcome, Target, plain};
use super::flagged::{self, Detections, Flagged, Submission};
use super::package_names::{self, PackageData, Upstream};
use super::reconcile::installable;
use super::release_files::{linux_file, offered_files};
use super::resolve::enrich;
use super::source_commit;
use rustyard_core::github;
use rustyard_core::good_to_know::Point;
use rustyard_core::languages::Languages;
use rustyard_core::manifest::{Kind, Manifest, Source};
use rustyard_core::net;
use rustyard_core::policy::{ESTABLISHED_DAYS, Policy, rfc3339};
use rustyard_core::registry::{self, App};
use rustyard_core::virustotal::{self, Lookup, MAX_OTHER_FLAGS, Scan};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

// EXTERNAL: VirusTotal's free API allows 4 requests a minute.
const PACE: Duration = Duration::from_secs(15);
const WAIT: Duration = Duration::from_secs(60);
const POLLS: u32 = 8;

// EXTERNAL: VirusTotal's free API also allows 500 requests a day, which every check and the registry build share.
const REVIEW_REQUESTS: u32 = 160;
const REVIEW_TIME: Duration = Duration::from_secs(40 * 60);
const RATE_LIMITED_WAIT: Duration = Duration::from_secs(60);
const OLD_SCAN_SECS: u64 = 6 * 3600;

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub name: String,
    pub url: String,
    pub sha256: Option<String>,
}

pub trait Scanner {
    fn lookup(&mut self, sha256: &str) -> Result<Lookup, String>;
    fn download(&mut self, url: &str) -> Result<Vec<u8>, String>;
    fn upload(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn scan_again(&mut self, sha256: &str) -> Result<(), String>;
    fn wait(&mut self);
    fn spent(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    Done(Scan),
    Pending,
    OutOfBudget,
    Failed(String),
}

pub type Scanned = (Option<String>, Verdict);

pub fn look_up_or_upload(file: &File, vt: &mut dyn Scanner) -> Scanned {
    if vt.spent() {
        return (file.sha256.clone(), Verdict::OutOfBudget);
    }
    let mut bytes = None;
    let sha = match &file.sha256 {
        Some(s) => s.to_ascii_lowercase(),
        None => match vt.download(&file.url) {
            Ok(b) => {
                let sha = net::hex(&<sha2::Sha256 as sha2::Digest>::digest(&b));
                bytes = Some(b);
                sha
            }
            Err(e) => return (None, Verdict::Failed(e)),
        },
    };
    let verdict = match vt.lookup(&sha) {
        Ok(Lookup::Done(scan)) => Verdict::Done(scan),
        Ok(Lookup::Pending) => Verdict::Pending,
        Ok(Lookup::Unknown) => upload(file, bytes, vt),
        Err(e) => failed(e, vt),
    };
    (Some(sha), verdict)
}

fn upload(file: &File, bytes: Option<Vec<u8>>, vt: &mut dyn Scanner) -> Verdict {
    if vt.spent() {
        return Verdict::OutOfBudget;
    }
    let bytes = match bytes.map_or_else(|| vt.download(&file.url), Ok) {
        Ok(b) => b,
        Err(e) => return Verdict::Failed(e),
    };
    match vt.upload(&file.name, &bytes) {
        Ok(()) => Verdict::Pending,
        Err(e) => failed(e, vt),
    }
}

fn scan_files(files: &[File], vt: &mut dyn Scanner, recheck_at: Option<u64>) -> Vec<Scanned> {
    let mut scans: Vec<Scanned> = files.iter().map(|f| look_up_or_upload(f, vt)).collect();
    let before: Vec<Option<u64>> = scans
        .iter_mut()
        .map(|(_, verdict)| recheck_at.and_then(|now| scan_old_flag_again(verdict, vt, now)))
        .collect();
    for _ in 0..POLLS {
        if vt.spent() || !scans.iter().any(|(_, v)| *v == Verdict::Pending) {
            break;
        }
        vt.wait();
        for ((sha, verdict), before) in scans.iter_mut().zip(&before) {
            let Some(sha) = sha.as_deref().filter(|_| *verdict == Verdict::Pending) else {
                continue;
            };
            if vt.spent() {
                break;
            }
            match vt.lookup(sha) {
                Ok(Lookup::Done(scan)) if before.is_none() || scan.scanned_at > *before => {
                    *verdict = Verdict::Done(scan);
                }
                Ok(_) => {}
                Err(e) => *verdict = failed(e, vt),
            }
        }
    }
    scans
}

fn scan_old_flag_again(verdict: &mut Verdict, vt: &mut dyn Scanner, now: u64) -> Option<u64> {
    let Verdict::Done(scan) = &*verdict else { return None };
    let scanned_at = scan.scanned_at.filter(|at| at + OLD_SCAN_SECS <= now)?;
    if scan.clean() || vt.spent() || vt.scan_again(&scan.sha256).is_err() {
        return None;
    }
    *verdict = Verdict::Pending;
    Some(scanned_at)
}

fn failed(why: String, vt: &dyn Scanner) -> Verdict {
    if vt.spent() {
        Verdict::OutOfBudget
    } else {
        Verdict::Failed(why)
    }
}

fn same_repository(a: &Manifest, b: &Manifest) -> bool {
    let canon = |u: &str| u.trim_end_matches('/').trim_end_matches(".git").to_lowercase();
    canon(&a.repository) == canon(&b.repository)
}

fn is_listed(submitted: &Manifest, base: Option<&Manifest>) -> bool {
    base.is_some_and(|b| same_repository(b, submitted))
}

pub fn reason(submitted: &Manifest, base: Option<&Manifest>, recheck: bool) -> Option<String> {
    match base {
        None => Some("New app".into()),
        Some(b) if !same_repository(b, submitted) => Some(format!(
            "Repository changed from {} to {}",
            plain(&b.repository),
            plain(&submitted.repository)
        )),
        Some(b) if b.install != submitted.install => Some("Listed app, with other download files".into()),
        Some(b) if b.build != submitted.build => Some("Listed app, with another build from source".into()),
        Some(b) if b.packages != submitted.packages => Some("Listed app, with other package names".into()),
        Some(_) if recheck => Some("Listed app, checked again".into()),
        Some(_) => None,
    }
}

impl From<rustyard_core::assets::Asset> for File {
    fn from(a: rustyard_core::assets::Asset) -> File {
        File {
            sha256: a
                .digest
                .as_deref()
                .and_then(virustotal::sha256_of)
                .map(str::to_ascii_lowercase),
            name: a.name,
            url: a.url,
        }
    }
}

pub struct ToCheck {
    pub files: Vec<File>,
    pub fits: bool,
}

pub fn to_check(app: &App, release: Option<&github::Release>) -> ToCheck {
    let offered = files(&app.manifest, &app.meta.assets);
    if !offered.is_empty() || app.manifest.kind != Kind::Application || has_package(app) {
        return ToCheck {
            files: offered,
            fits: true,
        };
    }
    let in_release = release.map(|r| r.assets()).unwrap_or_default();
    ToCheck {
        files: in_release
            .into_iter()
            .filter(|a| installable(&a.name))
            .map(File::from)
            .collect(),
        fits: false,
    }
}

fn has_package(app: &App) -> bool {
    let m = &app.manifest;
    !m.packages.is_empty()
        || app.meta.crate_name.is_some()
        || m.install.values().any(|o| matches!(o.source(), Ok(Source::Package(_))))
}

fn nothing_fits(app: &App, files: &[File], warnings: &[String]) -> String {
    const SHOWN: usize = 5;
    let quoted = |names: Vec<&str>| {
        let more = names.len().saturating_sub(SHOWN);
        let shown: Vec<String> = names.iter().take(SHOWN).map(|n| format!("`{}`", plain(n))).collect();
        match more {
            0 => shown.join(", "),
            _ => format!("{} and {more} more", shown.join(", ")),
        }
    };
    let release = app
        .meta
        .latest_version
        .as_deref()
        .map_or("The repository".to_string(), |v| format!("Release `{}`", plain(v)));
    let mut text = match files {
        [] => format!("{release} has no file Rustyard can install, and the entry names no package."),
        _ => format!(
            "{release} has no file that fits this entry, so there is nothing to install. It has {}.",
            quoted(files.iter().map(|f| f.name.as_str()).collect())
        ),
    };
    let patterns: Vec<&str> = app
        .manifest
        .install
        .values()
        .filter_map(|o| o.asset_pattern.as_deref())
        .collect();
    if !patterns.is_empty() {
        text.push_str(&format!(" The entry looks for {}.", quoted(patterns)));
    }
    for w in warnings {
        text.push_str(&format!(" Also, {}.", plain(w)));
    }
    text
}

pub fn files(m: &Manifest, assets: &[rustyard_core::assets::Asset]) -> Vec<File> {
    let mut out: Vec<File> = offered_files(m, assets).into_iter().map(File::from).collect();
    for o in m.install.values() {
        if let (Ok(Source::Url(_)), Some(url)) = (o.source(), &o.url)
            && !out.iter().any(|f| &f.url == url)
        {
            out.push(File {
                name: url.rsplit('/').next().unwrap_or(url).to_string(),
                sha256: o.sha256.as_deref().map(str::to_ascii_lowercase),
                url: url.clone(),
            });
        }
    }
    out
}

pub fn with_hashes(files: Vec<File>, download: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>) -> Vec<File> {
    files
        .into_iter()
        .map(|f| File {
            sha256: f.sha256.or_else(|| {
                let bytes = download(&f.url)
                    .map_err(|e| eprintln!("{}: not hashed: {e}", f.name))
                    .ok()?;
                Some(net::hex(&<sha2::Sha256 as sha2::Digest>::digest(&bytes)))
            }),
            ..f
        })
        .collect()
}

pub trait Lookups {
    fn attestation(&mut self, owner: &str, repo: &str, sha256: &str) -> Result<Option<github::Attestation>, String>;
    fn tag_commit(&mut self, owner: &str, repo: &str, tag: &str) -> Result<Option<String>, String>;
    fn first_release(&mut self, owner: &str, repo: &str) -> Result<Option<String>, String>;
    fn runs(&mut self, owner: &str, repo: &str, commit: Option<&str>, until: &str) -> Result<Vec<github::Run>, String>;
    fn jobs(&mut self, owner: &str, repo: &str, run: u64) -> Result<Vec<github::Job>, String>;
    fn release(&mut self, owner: &str, repo: &str, tag: &str) -> Result<Option<github::Release>, String>;
    fn tag_on_default_branch(&mut self, owner: &str, repo: &str, tag: &str) -> Result<bool, String>;
    fn account(&mut self, login: &str) -> Result<Option<github::Account>, String>;
    fn owned_repos(&mut self, login: &str) -> Result<Vec<github::OwnedRepo>, String>;
    fn public_orgs(&mut self, login: &str) -> Result<Vec<String>, String>;
}

#[derive(Default)]
pub struct GitHub {
    attestations: BTreeMap<String, Option<github::Attestation>>,
}

impl Lookups for GitHub {
    fn attestation(&mut self, owner: &str, repo: &str, sha256: &str) -> Result<Option<github::Attestation>, String> {
        let key = format!("{owner}/{repo}/{sha256}");
        if let Some(known) = self.attestations.get(&key) {
            return Ok(known.clone());
        }
        let found = github::attestation(owner, repo, sha256).map_err(|e| e.to_string())?;
        self.attestations.insert(key, found.clone());
        Ok(found)
    }
    fn tag_commit(&mut self, owner: &str, repo: &str, tag: &str) -> Result<Option<String>, String> {
        github::tag_commit(owner, repo, tag).map_err(|e| e.to_string())
    }
    fn first_release(&mut self, owner: &str, repo: &str) -> Result<Option<String>, String> {
        github::first_release(owner, repo).map_err(|e| e.to_string())
    }
    fn runs(&mut self, owner: &str, repo: &str, commit: Option<&str>, until: &str) -> Result<Vec<github::Run>, String> {
        github::runs_until(owner, repo, commit, until).map_err(|e| e.to_string())
    }
    fn jobs(&mut self, owner: &str, repo: &str, run: u64) -> Result<Vec<github::Job>, String> {
        github::run_jobs(owner, repo, run).map_err(|e| e.to_string())
    }
    fn release(&mut self, owner: &str, repo: &str, tag: &str) -> Result<Option<github::Release>, String> {
        github::release_by_tag(owner, repo, tag).map_err(|e| e.to_string())
    }
    fn tag_on_default_branch(&mut self, owner: &str, repo: &str, tag: &str) -> Result<bool, String> {
        let info = github::repo(owner, repo)
            .map_err(|e| e.to_string())?
            .ok_or("repository not found")?;
        github::tag_on_branch(owner, repo, &info.default_branch, tag).map_err(|e| e.to_string())
    }
    fn account(&mut self, login: &str) -> Result<Option<github::Account>, String> {
        github::account(login).map_err(|e| e.to_string())
    }

    fn owned_repos(&mut self, login: &str) -> Result<Vec<github::OwnedRepo>, String> {
        github::owned_repos(login).map_err(|e| e.to_string())
    }

    fn public_orgs(&mut self, login: &str) -> Result<Vec<String>, String> {
        Ok(github::public_orgs(login)
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|o| o.login)
            .collect())
    }
}

pub fn made_by(user: &str, owner: &str, repo: &str, tag: Option<&str>, gh: &mut dyn Lookups) -> bool {
    let same = |login: &str| login.eq_ignore_ascii_case(user);
    if same(owner) {
        return true;
    }
    if gh
        .public_orgs(user)
        .is_ok_and(|orgs| orgs.iter().any(|o| o.eq_ignore_ascii_case(owner)))
    {
        return true;
    }
    tag.and_then(|t| gh.release(owner, repo, t).ok().flatten())
        .is_some_and(|r| {
            r.assets
                .iter()
                .any(|a| a.uploader.as_ref().is_some_and(|u| same(&u.login)))
        })
}

pub fn is_login(s: &str) -> bool {
    (1..=39).contains(&s.len()) && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

const ACCOUNT_DAYS: u64 = 90;
const FOLLOWERS: u64 = 10;
const VT_RETRY_SECS: u64 = 3600;
const DAY_SECS: u64 = 86_400;

pub const PROVENANCE: &str = "Provenance";
pub const PUBLISHER: &str = "Publisher";
pub const VIRUSTOTAL: &str = "VirusTotal";
pub const MANIFEST: &str = "Manifest";

pub fn provenance(files: &[File], owner: &str, repo: &str, tag: Option<&str>, gh: &mut dyn Lookups) -> Check {
    if files.is_empty() {
        return Check::new(
            PROVENANCE,
            Outcome::Pass,
            "Nothing to download: it installs through package managers.",
        );
    }
    let prefix = format!("https://github.com/{owner}/{repo}/releases/download/").to_ascii_lowercase();
    let mut release: Option<Result<Option<github::Release>, String>> = None;
    let mut on_branch: Option<Result<bool, String>> = None;
    let mut found: Vec<(Outcome, String, Vec<String>)> = Vec::new();
    for f in files {
        let (outcome, why) = if !f.url.to_ascii_lowercase().starts_with(&prefix) {
            (
                Outcome::Human,
                "not a release file of the repository, so how it was built is unknown".to_string(),
            )
        } else {
            match f.sha256.as_deref().map(|sha| gh.attestation(owner, repo, sha)) {
                Some(Ok(Some(_))) => (
                    Outcome::Pass,
                    "GitHub attests that GitHub Actions built it in the repository".to_string(),
                ),
                Some(Err(e)) => (Outcome::Human, format!("attestation not looked up: {}", plain(&e))),
                _ => match tag {
                    None => (Outcome::Human, "no release tag to check".to_string()),
                    Some(tag) => {
                        let rel = release.get_or_insert_with(|| gh.release(owner, repo, tag));
                        let asset = match rel {
                            Ok(r) => r.as_ref().and_then(|r| r.assets.iter().find(|a| a.name == f.name)),
                            Err(_) => None,
                        };
                        match asset.and_then(|a| a.uploader.as_ref()) {
                            Some(_) if asset.is_some_and(|a| a.uploaded_by_actions()) => {
                                match on_branch.get_or_insert_with(|| gh.tag_on_default_branch(owner, repo, tag)) {
                                    Ok(true) => (
                                        Outcome::Pass,
                                        format!(
                                            "GitHub Actions uploaded it from {}, which is on the default branch",
                                            plain(tag)
                                        ),
                                    ),
                                    Ok(false) => (
                                        Outcome::Human,
                                        format!(
                                            "GitHub Actions uploaded it, but {} is not on the default branch",
                                            plain(tag)
                                        ),
                                    ),
                                    Err(e) => (Outcome::Human, format!("tag not checked: {}", plain(e))),
                                }
                            }
                            Some(u) if u.kind == "Bot" => (
                                Outcome::Human,
                                format!(
                                    "uploaded by the app {}, not GitHub Actions, with no proof it was built from the source",
                                    plain(&u.login)
                                ),
                            ),
                            Some(u) => (
                                Outcome::Human,
                                format!(
                                    "uploaded by hand by {}, with no proof it was built from the source",
                                    plain(&u.login)
                                ),
                            ),
                            None => (Outcome::Human, "who uploaded it is unknown".to_string()),
                        }
                    }
                },
            }
        };
        match found.iter_mut().find(|(o, w, _)| *o == outcome && *w == why) {
            Some((_, _, names)) => names.push(plain(&f.name)),
            None => found.push((outcome, why, vec![plain(&f.name)])),
        }
    }
    let outcome = found.iter().map(|(o, _, _)| *o).max().unwrap_or(Outcome::Pass);
    let detail = if found.len() == 1 {
        let (_, why, _) = &found[0];
        format!("{}: {why}.", if files.len() == 1 { "Its file" } else { "Every file" })
    } else {
        found
            .iter()
            .map(|(_, why, names)| format!("{}: {why}.", names.join(", ")))
            .collect::<Vec<_>>()
            .join(" ")
    };
    Check::new(PROVENANCE, outcome, detail)
}

pub fn publisher(owner: &str, repo: &str, now: u64, gh: &mut dyn Lookups) -> Check {
    let account = match gh.account(owner) {
        Ok(Some(a)) => a,
        Ok(None) => return Check::new(PUBLISHER, Outcome::Human, "The account was not found."),
        Err(e) => return Check::new(PUBLISHER, Outcome::Human, format!("Not looked up: {}", plain(&e))),
    };
    let since = account.created_at.as_deref().and_then(registry::month_year);
    let repos = account
        .public_repos
        .map(|n| format!(", {n} public repositories"))
        .unwrap_or_default();
    let about = format!(
        "{} since {}{repos}",
        plain(&account.login),
        since.as_deref().unwrap_or("an unknown date")
    );
    let cutoff = rfc3339(now.saturating_sub(ACCOUNT_DAYS * 86_400));
    if !account.created_at.as_deref().is_some_and(|c| c <= cutoff.as_str()) {
        return Check::new(
            PUBLISHER,
            Outcome::Human,
            format!("{about}: the account is younger than {ACCOUNT_DAYS} days."),
        );
    }
    let followers = account.followers.unwrap_or(0);
    if followers >= FOLLOWERS {
        return Check::new(PUBLISHER, Outcome::Pass, format!("{about}, {followers} followers."));
    }
    let older = match gh.owned_repos(owner) {
        Ok(repos) => repos.into_iter().find(|r| {
            !r.fork
                && !r.name.eq_ignore_ascii_case(repo)
                && r.created_at.as_deref().is_some_and(|c| c <= cutoff.as_str())
        }),
        Err(e) => {
            return Check::new(
                PUBLISHER,
                Outcome::Human,
                format!("{about}: repositories not looked up: {}", plain(&e)),
            );
        }
    };
    match older {
        Some(r) => Check::new(
            PUBLISHER,
            Outcome::Pass,
            format!(
                "{about}; it made {} in {}.",
                plain(&r.name),
                r.created_at
                    .as_deref()
                    .and_then(registry::month_year)
                    .unwrap_or_default()
            ),
        ),
        None => Check::new(
            PUBLISHER,
            Outcome::Human,
            format!(
                "{about}: no other repository of its own older than {ACCOUNT_DAYS} days, and \
                 {followers} followers. An old account with no track record may have been bought."
            ),
        ),
    }
}

struct ScanCheck {
    check: Check,
    table: String,
    flagged: Vec<(String, Scan)>,
    sha256: Vec<String>,
}

impl ScanCheck {
    fn nothing(check: Check) -> ScanCheck {
        ScanCheck {
            check,
            table: String::new(),
            flagged: Vec::new(),
            sha256: Vec::new(),
        }
    }

    fn detections(&self) -> Detections {
        self.flagged.iter().flat_map(|(_, s)| s.flagged_by.clone()).collect()
    }
}

const A_GUESS: &str = "The name ends in `!ml`: its machine learning guessed, and no known malware matched.";
const A_MAINTAINER_DECIDES: &str = "One engine alone is often wrong, so a maintainer decides.";

fn only_when_the_rest_holds(mut guess: Check, review: &AppReview) -> Check {
    if guess.outcome != Outcome::Noted {
        return guess;
    }
    let passed = |name: &str| {
        review
            .checks
            .iter()
            .any(|c| c.name == name && c.outcome == Outcome::Pass)
    };
    let left_out = |points: &Vec<Point>| !points.contains(&Point::DefenderWarning);
    let missing = if !passed(PROVENANCE) || !passed(source_commit::SOURCE_COMMIT) {
        "GitHub does not confirm that every file was built from the commit the source review reads."
    } else if review.good_to_know.as_ref().is_some_and(left_out) {
        "`good_to_know` in the app's file leaves out `defender-warning`, so its page would not say it."
    } else {
        return guess;
    };
    guess.outcome = Outcome::Human;
    guess.detail = guess
        .detail
        .replace(A_GUESS, &format!("{missing} {A_MAINTAINER_DECIDES}"));
    guess
}

fn virustotal_check(files: &[File], scanned: Option<Vec<Scanned>>, now: u64) -> ScanCheck {
    if files.is_empty() {
        return ScanCheck::nothing(Check::new(
            VIRUSTOTAL,
            Outcome::Unproven,
            "Not scanned: there is no file to scan, because it installs only through package managers.",
        ));
    }
    let Some(scanned) = scanned else {
        return ScanCheck::nothing(Check::new(
            VIRUSTOTAL,
            Outcome::Human,
            "Not scanned: `VIRUSTOTAL_API_KEY` is not set.",
        ));
    };
    let mut table = String::from("| File | VirusTotal |\n|---|---|\n");
    let mut outcome = Outcome::Pass;
    let mut flagged = Vec::new();
    let mut only_defender = Vec::new();
    let mut to_report = Vec::new();
    let mut most_flags = 0;
    let mut waits = false;
    let mut out_of_budget = Vec::new();
    let mut engines = Engines::default();
    let mut scans = Vec::new();
    let mut sha256 = Vec::new();
    for (f, (sha, verdict)) in files.iter().zip(scanned) {
        sha256.extend(sha.clone());
        if let Verdict::Done(s) = &verdict {
            engines.add(s.engines);
            most_flags = most_flags.max(s.flagged);
            if s.flagged > 0 {
                scans.push((f.name.clone(), s.clone()));
            }
        }
        let link = sha
            .as_deref()
            .map(|s| format!(" · [report]({})", virustotal::report_url(s)))
            .unwrap_or_default();
        let name = format!("`{}`", plain(&f.name));
        let (o, result) = match &verdict {
            Verdict::Done(s) if s.only_defender() => {
                let found = format!("{}, 1 of {} engines", defender_name(s), s.engines);
                only_defender.push(format!("{name} ({found})"));
                to_report.push(format!("{name} ({})", defender_name(s)));
                let (outcome, icon) = if s.only_defender_guesses() {
                    (Outcome::Noted, "⚠️")
                } else {
                    (Outcome::Human, "👀")
                };
                (outcome, format!("{icon} Only Microsoft Defender flags it: {found}"))
            }
            Verdict::Done(s) if !s.clean() => {
                let by = engine_list(s.flagged_by.keys());
                let defender = if s.defender {
                    format!(", Defender as {}", defender_name(s))
                } else {
                    String::new()
                };
                flagged.push(format!(
                    "{by} flag {name} ({} of {} engines{defender})",
                    s.flagged, s.engines
                ));
                (
                    Outcome::Fail,
                    format!("❌ {} of {} engines flag it: {by}", s.flagged, s.engines),
                )
            }
            Verdict::Done(s) if s.flagged > 0 => (
                Outcome::Pass,
                format!(
                    "✅ {} of {} engines flag it: {}",
                    s.flagged,
                    s.engines,
                    engine_list(s.flagged_by.keys())
                ),
            ),
            Verdict::Done(s) => (Outcome::Pass, format!("✅ 0 of {} engines flag it", s.engines)),
            Verdict::Pending => (Outcome::Wait, "⏳ VirusTotal is still analysing it".into()),
            Verdict::OutOfBudget => {
                out_of_budget.push(name.clone());
                (Outcome::Wait, "⏳ Not scanned yet".into())
            }
            Verdict::Failed(e) => (Outcome::Human, format!("👀 Not scanned: {}", plain(e))),
        };
        outcome = outcome.max(o);
        waits |= o == Outcome::Wait;
        table.push_str(&format!("| {name} | {result}{link} |\n"));
    }
    if waits && outcome == Outcome::Human {
        outcome = Outcome::Wait;
    }
    let n = files.len();
    let alone = format!(
        "Only Microsoft Defender flags {}: {} of its {n} files.",
        only_defender.join(", "),
        only_defender.len()
    );
    let detail = match outcome {
        Outcome::Noted => format!("{alone} {A_GUESS}"),
        Outcome::Pass | Outcome::Unproven if most_flags > 0 => format!(
            "No more than {MAX_OTHER_FLAGS} of {engines} engines flag any of its {n} files, and Microsoft Defender is \
             not one of them."
        ),
        Outcome::Pass | Outcome::Unproven => {
            format!("0 of {engines} engines flag any of its {n} files.")
        }
        Outcome::Fail => format!("{}.", flagged.join("; ")),
        Outcome::Wait if !out_of_budget.is_empty() => format!(
            "Not scanned yet: {} of its {n} files. VirusTotal's free requests for this check are used up, and there are \
             more after midnight UTC. A pull request with fewer apps needs fewer.",
            out_of_budget.len()
        ),
        Outcome::Wait => "Still analysing: see the table below.".to_string(),
        Outcome::Human if !only_defender.is_empty() => format!("{alone} {A_MAINTAINER_DECIDES}"),
        Outcome::Human => "Not scanned in full: see the table below.".to_string(),
    };
    let mut check = Check::new(VIRUSTOTAL, outcome, detail);
    if !to_report.is_empty() {
        check.points = Some(vec![Point::DefenderWarning]);
        check.to_report = to_report;
    }
    if outcome == Outcome::Wait {
        let next_day = (now / DAY_SECS + 1) * DAY_SECS;
        check.until = Some(rfc3339(if out_of_budget.is_empty() {
            now + VT_RETRY_SECS
        } else {
            next_day
        }));
    }
    ScanCheck {
        check,
        table,
        flagged: scans,
        sha256,
    }
}

pub fn ask_to_split(apps: &mut [AppReview]) {
    let scans = |c: &Check| c.name == VIRUSTOTAL && c.outcome != Outcome::Unproven;
    let files: usize = apps
        .iter()
        .filter(|a| a.checks.iter().any(scans))
        .filter_map(|a| Some(a.target.as_ref()?.files.len()))
        .sum();
    if files <= REVIEW_REQUESTS as usize {
        return;
    }
    let checks = apps.iter_mut().flat_map(|a| &mut a.checks);
    for c in checks.filter(|c| c.name == VIRUSTOTAL && c.outcome == Outcome::Wait) {
        c.until = None;
        c.detail = format!(
            "Not scanned in full: the pull request has {files} files to scan, and one check can ask VirusTotal about \
             {REVIEW_REQUESTS}. Split it into smaller pull requests."
        );
    }
}

#[derive(Default)]
struct Engines(Option<(u32, u32)>);

impl Engines {
    fn add(&mut self, count: u32) {
        let (least, most) = self.0.unwrap_or((count, count));
        self.0 = Some((least.min(count), most.max(count)));
    }
}

impl std::fmt::Display for Engines {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.0 {
            None => write!(f, "0"),
            Some((least, most)) if least == most => write!(f, "{least}"),
            Some((least, most)) => write!(f, "{least} to {most}"),
        }
    }
}

fn defender_name(s: &Scan) -> String {
    s.flagged_by
        .get("Microsoft Defender")
        .map_or("unnamed".to_string(), |n| format!("`{}`", plain(n)))
}

fn younger_than_established(date: Option<&str>, now: u64) -> bool {
    let cutoff = rfc3339(now.saturating_sub(ESTABLISHED_DAYS * DAY_SECS));
    date.is_none_or(|d| d > cutoff.as_str())
}

fn is_young(
    created: Option<&str>,
    now: u64,
    first_release: &mut dyn FnMut() -> Result<Option<String>, String>,
) -> bool {
    younger_than_established(created, now) || younger_than_established(first_release().ok().flatten().as_deref(), now)
}

fn why_scan(
    new_project: bool,
    listed: bool,
    young: bool,
    provenance: Outcome,
    commit: Option<Outcome>,
) -> Option<&'static str> {
    if new_project {
        Some("it is a new project")
    } else if !listed {
        Some("Rustyard does not list it yet")
    } else if young {
        Some("the repository or its first release is younger than 183 days")
    } else if provenance != Outcome::Pass {
        Some("its files have no proof of coming from the project's own CI")
    } else if commit.is_some_and(|o| o != Outcome::Pass) {
        Some("its files are not known to be built from the reviewed commit")
    } else {
        None
    }
}

fn not_needed() -> ScanCheck {
    ScanCheck::nothing(Check::new(
        VIRUSTOTAL,
        Outcome::Unproven,
        "Not scanned: Rustyard lists it already, and GitHub Actions made its files.",
    ))
}

fn engine_list<'a>(names: impl ExactSizeIterator<Item = &'a String>) -> String {
    const SHOWN: usize = 5;
    let more = names.len().saturating_sub(SHOWN);
    let mut shown: Vec<String> = names.take(SHOWN).map(|n| plain(n)).collect();
    if more > 0 {
        shown.push(format!("{more} more"));
    }
    match shown.split_last() {
        None => "unnamed engines".to_string(),
        Some((last, [])) => last.clone(),
        Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct PullRequest<'a> {
    pub recheck: bool,
    pub author: Option<&'a str>,
    pub number: Option<u64>,
}

fn new_entries(scanned: &ScanCheck, app: &App, list: &[Flagged], now: u64, number: Option<u64>) -> Option<String> {
    let entries: Vec<Flagged> = scanned
        .flagged
        .iter()
        .filter(|(_, s)| !s.clean() && !s.only_defender())
        .filter(|(_, s)| !list.iter().any(|f| f.sha256.eq_ignore_ascii_case(&s.sha256)))
        .map(|(name, s)| {
            Some(Flagged {
                app: app.id().to_string(),
                repository: plain(&app.manifest.repository),
                repo_id: app.meta.repo_id?,
                owner_id: app.meta.owner_id?,
                version: app.meta.latest_version.as_deref().map(plain),
                file: plain(name),
                sha256: s.sha256.clone(),
                date: rfc3339(now)[..10].to_string(),
                pull_request: number?,
                resolved: None,
                engines: s.flagged_by.iter().map(|(e, n)| (plain(e), plain(n))).collect(),
            })
        })
        .collect::<Option<_>>()?;
    if entries.is_empty() {
        return None;
    }
    let text = flagged::to_toml(entries).ok()?;
    Some(format!(
        "\n<details><summary>For maintainers: add this to <code>registry/{}</code></summary>\n\n```toml\n{text}```\n\n</details>\n",
        flagged::FILE
    ))
}

pub struct Services<'a> {
    pub gh: &'a mut dyn Lookups,
    pub packages: &'a mut dyn PackageData,
}

pub struct Prepared {
    review: AppReview,
    unscanned: Option<Unscanned>,
}

struct Unscanned {
    app: App,
    files: Vec<File>,
    needed: bool,
}

impl Prepared {
    fn to_scan(&self) -> &[File] {
        self.unscanned.as_ref().filter(|u| u.needed).map_or(&[], |u| &u.files)
    }

    fn finish(self, scanned: Option<Vec<Scanned>>, list: &[Flagged], now: u64, number: Option<u64>) -> AppReview {
        let Prepared { mut review, unscanned } = self;
        let Some(Unscanned { app, files, needed }) = unscanned else {
            return review;
        };
        let scanned = if needed || files.is_empty() {
            virustotal_check(&files, scanned, now)
        } else {
            not_needed()
        };
        review.notes = scanned.table.clone();
        review
            .notes
            .push_str(&new_entries(&scanned, &app, list, now, number).unwrap_or_default());
        let submission = Submission {
            repo_id: app.meta.repo_id,
            owner_id: app.meta.owner_id,
            sha256: files
                .iter()
                .filter_map(|f| f.sha256.clone())
                .chain(scanned.sha256.iter().cloned())
                .collect(),
        };
        let detections = scanned.detections();
        let check = only_when_the_rest_holds(scanned.check, &review);
        review
            .checks
            .push(flagged::compare(check, list, &submission, &detections));
        review
    }
}

pub fn scan_all(
    prepared: Vec<Prepared>,
    vt: Option<&mut dyn Scanner>,
    list: &[Flagged],
    now: u64,
    pr: PullRequest,
) -> Vec<AppReview> {
    let files: Vec<File> = prepared.iter().flat_map(Prepared::to_scan).cloned().collect();
    let mut scanned = vt.map(|vt| scan_files(&files, vt, pr.recheck.then_some(now)).into_iter());
    prepared
        .into_iter()
        .map(|p| {
            let its_own = scanned.as_mut().map(|s| s.by_ref().take(p.to_scan().len()).collect());
            p.finish(its_own, list, now, pr.number)
        })
        .collect()
}

pub fn prepare(
    dir: &Path,
    submitted: &Path,
    languages: &Languages,
    policy: &Policy,
    services: Services<'_>,
    now: u64,
    pr: PullRequest<'_>,
) -> Option<Prepared> {
    let Services { gh, packages } = services;
    let stem = submitted.file_stem()?.to_str()?;
    let failed = |check: Check| Prepared {
        review: AppReview {
            id: stem.to_string(),
            added: false,
            markdown: format!("### `{}`\n\n", plain(stem)),
            checks: vec![check],
            notes: String::new(),
            target: None,
            maker: None,
            good_to_know: None,
        },
        unscanned: None,
    };
    let unreadable = |what: String| failed(Check::new(MANIFEST, Outcome::Fail, plain(&what)));
    let manifest = match std::fs::read_to_string(submitted).map_err(|e| e.to_string()) {
        Ok(text) => match Manifest::parse(&text, stem) {
            Ok(m) => m,
            Err(e) => return Some(unreadable(format!("The manifest does not parse: {e}"))),
        },
        Err(e) => return Some(unreadable(e)),
    };
    let base = std::fs::read_to_string(dir.join("apps").join(format!("{stem}.toml")))
        .ok()
        .and_then(|t| Manifest::parse(&t, stem).ok());
    let why = reason(&manifest, base.as_ref(), pr.recheck)?;
    let added = base.is_none();
    let listed = is_listed(&manifest, base.as_ref());
    let title = format!("### `{}`\n\n", plain(&manifest.name));
    let resolved = match enrich(manifest, languages, policy) {
        Ok(Some(r)) => r,
        Ok(None) => return Some(unreadable("Every recent release is blocked.".into())),
        Err(e) => return Some(unreadable(e)),
    };
    let app = &resolved.app;
    let mut md = title;
    let since = app
        .meta
        .created_at
        .as_deref()
        .and_then(registry::month_year)
        .map(|m| format!(" · on GitHub since {m}"))
        .unwrap_or_default();
    let (owner, repo) = app.manifest.github()?;
    let tag = app.meta.latest_version.as_deref();
    let commit = tag.and_then(|t| {
        gh.tag_commit(owner, repo, t)
            .unwrap_or_else(|e| {
                println!("{stem}: the commit of {t}: {e}");
                None
            })
            .map(|c| c.to_ascii_lowercase())
    });
    let ToCheck { files, fits } = to_check(app, resolved.release.as_ref());
    let unfit = (!fits).then(|| Check::new(MANIFEST, Outcome::Fail, nothing_fits(app, &files, &resolved.warn)));
    if let Some(check) = unfit.clone().filter(|_| files.is_empty()) {
        return Some(failed(check));
    }
    let files = with_hashes(files, &mut |url| virustotal::download(url).map_err(|e| e.to_string()));
    let provenance = provenance(&files, owner, repo, tag, gh);
    let built = commit
        .as_deref()
        .and_then(|c| source_commit::check(&files, resolved.release.as_ref(), owner, repo, c, gh));
    let young = is_young(app.meta.created_at.as_deref(), now, &mut || {
        gh.first_release(owner, repo)
    });
    let scan = why_scan(
        app.new_project(),
        listed,
        young,
        provenance.outcome,
        built.as_ref().map(|c| c.outcome),
    );

    md.push_str(&format!("{why} · {}{since}", registry::stars(app.meta.stars)));
    md.push_str(&match scan {
        _ if app.new_project() => " · **New project**\n\n".to_string(),
        Some(why) => format!(" · established, but scanned because {why}\n\n"),
        None => " · established\n\n".to_string(),
    });
    if let Some(tag) = tag {
        let at = commit
            .as_deref()
            .map_or("a commit GitHub did not name".to_string(), |c| {
                format!(
                    "commit [`{}`](https://github.com/{owner}/{repo}/commit/{c})",
                    source_commit::short(c)
                )
            });
        md.push_str(&format!("Checked: release `{}` at {at}.\n\n", plain(tag)));
    }
    md.push_str("<details><summary>What installs on each platform</summary>\n\n```text\n");
    let status = |l: &&String| !matches!(l.as_str(), "new project" | "established");
    for line in resolved.report.iter().filter(status).chain(&resolved.warn) {
        md.push_str(&plain(line));
        md.push('\n');
    }
    md.push_str("```\n\n</details>\n\n");

    let mut checks: Vec<Check> = unfit.into_iter().chain([provenance]).chain(built).collect();
    if app.new_project() || young {
        checks.push(publisher(owner, repo, now, gh));
    }
    checks.extend(package_names::check(
        &app.manifest,
        &Upstream {
            owner,
            repo,
            repo_id: app.meta.repo_id,
            homepage: app.meta.homepage.as_deref(),
        },
        packages,
    ));
    let linux = linux_file(&app.manifest, &app.meta.assets).map(|a| FileRef {
        sha256: files.iter().find(|f| f.url == a.url).and_then(|f| f.sha256.clone()),
        name: a.name,
        url: a.url,
    });
    let maker = pr
        .author
        .filter(|a| is_login(a) && made_by(a, owner, repo, tag, gh))
        .map(str::to_string);
    let review = AppReview {
        id: app.manifest.id.clone(),
        added,
        markdown: md,
        checks,
        notes: String::new(),
        maker,
        good_to_know: app.manifest.good_to_know.clone(),
        target: Some(Target {
            owner: owner.to_string(),
            repo: repo.to_string(),
            tag: tag.map(str::to_string),
            commit,
            downloads: !files.is_empty(),
            linux,
            files: files
                .iter()
                .filter(|f| f.url.starts_with("https://"))
                .map(|f| FileRef {
                    name: f.name.clone(),
                    url: f.url.clone(),
                    sha256: f.sha256.clone(),
                })
                .collect(),
        }),
    };
    Some(Prepared {
        review,
        unscanned: Some(Unscanned {
            needed: scan.is_some(),
            app: resolved.app,
            files,
        }),
    })
}

pub struct VirusTotal {
    key: String,
    last: Option<Instant>,
    requests_left: Option<u32>,
    until: Option<Instant>,
}

impl VirusTotal {
    pub fn from_env() -> Option<VirusTotal> {
        std::env::var("VIRUSTOTAL_API_KEY")
            .ok()
            .filter(|k| !k.is_empty())
            .map(|key| VirusTotal {
                key,
                last: None,
                requests_left: None,
                until: None,
            })
    }

    pub fn for_a_review() -> Option<VirusTotal> {
        VirusTotal::with_limits(REVIEW_REQUESTS, REVIEW_TIME)
    }

    pub fn with_limits(requests: u32, time: Duration) -> Option<VirusTotal> {
        VirusTotal::from_env().map(|vt| VirusTotal {
            requests_left: Some(requests),
            until: Some(Instant::now() + time),
            ..vt
        })
    }

    fn ask<T>(&mut self, request: impl Fn(&str) -> rustyard_core::Result<T>) -> Result<T, String> {
        self.pace();
        let answer = request(&self.key).map_err(|e| e.to_string());
        if !answer.as_ref().is_err_and(|e| rate_limited(e)) {
            return answer;
        }
        std::thread::sleep(RATE_LIMITED_WAIT);
        self.pace();
        let answer = request(&self.key).map_err(|e| e.to_string());
        if answer.as_ref().is_err_and(|e| rate_limited(e)) {
            self.requests_left = Some(0);
        }
        answer
    }

    fn pace(&mut self) {
        self.requests_left = self.requests_left.map(|n| n.saturating_sub(1));
        if let Some(wait) = self.last.and_then(|t| PACE.checked_sub(t.elapsed())) {
            std::thread::sleep(wait);
        }
        self.last = Some(Instant::now());
    }
}

impl Scanner for VirusTotal {
    fn lookup(&mut self, sha256: &str) -> Result<Lookup, String> {
        self.ask(|key| virustotal::lookup(key, sha256))
    }
    fn download(&mut self, url: &str) -> Result<Vec<u8>, String> {
        virustotal::download(url).map_err(|e| e.to_string())
    }
    fn upload(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.ask(|key| virustotal::upload(key, name, bytes))
    }
    fn scan_again(&mut self, sha256: &str) -> Result<(), String> {
        self.ask(|key| virustotal::scan_again(key, sha256))
    }
    fn wait(&mut self) {
        std::thread::sleep(WAIT);
    }
    fn spent(&self) -> bool {
        self.requests_left == Some(0) || self.until.is_some_and(|t| Instant::now() >= t)
    }
}

fn rate_limited(error: &str) -> bool {
    error.contains("HTTP 429")
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::test_support;
    use super::*;

    const SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[derive(Default)]
    struct FakeVt {
        answers: Vec<Lookup>,
        lookups: u32,
        uploads: u32,
        downloads: u32,
        new_scans: u32,
        budget: Option<u32>,
    }

    impl Scanner for FakeVt {
        fn lookup(&mut self, _sha256: &str) -> Result<Lookup, String> {
            self.lookups += 1;
            Ok(if self.answers.is_empty() {
                Lookup::Pending
            } else {
                self.answers.remove(0)
            })
        }
        fn download(&mut self, _url: &str) -> Result<Vec<u8>, String> {
            self.downloads += 1;
            Ok(b"file".to_vec())
        }
        fn upload(&mut self, _name: &str, _bytes: &[u8]) -> Result<(), String> {
            self.uploads += 1;
            Ok(())
        }
        fn scan_again(&mut self, _sha256: &str) -> Result<(), String> {
            self.new_scans += 1;
            Ok(())
        }
        fn wait(&mut self) {}
        fn spent(&self) -> bool {
            self.budget.is_some_and(|b| self.lookups + self.uploads >= b)
        }
    }

    #[test]
    fn a_recheck_has_an_old_flag_scanned_again() {
        const NOW: u64 = 1_797_681_600;
        let hours_ago = |hours: u64, defender: bool| Scan {
            scanned_at: Some(NOW - hours * 3600),
            ..scan(defender)
        };
        let check = |answers: &[&Scan], recheck_at: Option<u64>| {
            let mut vt = FakeVt {
                answers: answers.iter().map(|s| Lookup::Done((*s).clone())).collect(),
                ..FakeVt::default()
            };
            let (_, verdict) = scan_files(&[file(Some(SHA))], &mut vt, recheck_at).remove(0);
            (verdict, vt.new_scans)
        };
        let (old, new) = (hours_ago(48, true), hours_ago(0, false));

        assert_eq!(check(&[&old, &old, &new], Some(NOW)), (Verdict::Done(new.clone()), 1));
        assert_eq!(check(&[&old, &old], Some(NOW)), (Verdict::Pending, 1));
        assert_eq!(check(&[&old], None), (Verdict::Done(old.clone()), 0));

        let recent = hours_ago(2, true);
        assert_eq!(check(&[&recent], Some(NOW)), (Verdict::Done(recent.clone()), 0));
        let clean = hours_ago(48, false);
        assert_eq!(check(&[&clean], Some(NOW)), (Verdict::Done(clean.clone()), 0));
    }

    fn named(engines: &[&str]) -> Detections {
        engines
            .iter()
            .map(|e| (e.to_string(), "Generic.ml".to_string()))
            .collect()
    }

    fn scan(defender: bool) -> Scan {
        Scan {
            sha256: SHA.into(),
            flagged: u32::from(defender),
            engines: 60,
            defender,
            flagged_by: if defender {
                named(&["Microsoft Defender"])
            } else {
                Detections::new()
            },
            scanned_at: None,
        }
    }

    fn file(sha256: Option<&str>) -> File {
        File {
            name: "tool.zip".into(),
            url: "https://example.com/tool.zip".into(),
            sha256: sha256.map(str::to_string),
        }
    }

    #[test]
    fn a_known_file_is_only_looked_up() {
        let mut vt = FakeVt {
            answers: vec![Lookup::Done(scan(false))],
            ..FakeVt::default()
        };
        let (sha, v) = look_up_or_upload(&file(Some(SHA)), &mut vt);
        assert_eq!((sha.as_deref(), v), (Some(SHA), Verdict::Done(scan(false))));
        assert_eq!((vt.lookups, vt.downloads, vt.uploads), (1, 0, 0));
    }

    #[test]
    fn an_unknown_file_is_uploaded_and_waited_for() {
        let mut vt = FakeVt {
            answers: vec![Lookup::Unknown, Lookup::Pending, Lookup::Done(scan(true))],
            ..FakeVt::default()
        };
        let scanned = scan_files(&[file(Some(SHA))], &mut vt, None);
        assert_eq!(scanned, [(Some(SHA.to_string()), Verdict::Done(scan(true)))]);
        assert_eq!((vt.lookups, vt.downloads, vt.uploads), (3, 1, 1));
    }

    #[test]
    fn defender_alone_goes_to_a_maintainer_and_more_engines_fail() {
        let flagged = |defender: bool, by: &[&str]| {
            Lookup::Done(Scan {
                flagged: by.len() as u32,
                defender,
                flagged_by: named(by),
                ..scan(false)
            })
        };
        let run = |answer: Lookup| {
            let mut vt = FakeVt {
                answers: vec![answer],
                ..FakeVt::default()
            };
            let files = [file(Some(SHA))];
            let s = virustotal_check(&files, Some(scan_files(&files, &mut vt, None)), 0);
            (s.check, s.table)
        };
        let (alone, _) = run(flagged(true, &["Microsoft Defender"]));
        assert_eq!(alone.outcome, Outcome::Human);
        assert!(
            alone.detail.starts_with(
                "Only Microsoft Defender flags `tool.zip` (`Generic.ml`, 1 of 60 engines): 1 of its 1 files."
            ),
            "{}",
            alone.detail
        );
        let (both, table) = run(flagged(true, &["Kaspersky", "Microsoft Defender"]));
        assert_eq!(both.outcome, Outcome::Fail);
        assert_eq!(
            both.detail,
            "Kaspersky and Microsoft Defender flag `tool.zip` (2 of 60 engines, Defender as `Generic.ml`)."
        );
        assert!(
            table.contains("❌ 2 of 60 engines flag it: Kaspersky and Microsoft Defender"),
            "{table}"
        );
        assert_eq!(run(flagged(false, &["A", "B", "C"])).0.outcome, Outcome::Fail);
        let (few, _) = run(flagged(false, &["A", "B"]));
        assert_eq!(few.outcome, Outcome::Pass);
        assert!(
            few.detail.starts_with("No more than 2 of 60 engines flag"),
            "{}",
            few.detail
        );
        let (none, _) = run(flagged(false, &[]));
        assert_eq!(none.detail, "0 of 60 engines flag any of its 1 files.");
    }

    #[test]
    fn a_guess_by_defender_passes_only_when_the_build_is_confirmed_and_the_page_says_it() {
        let run = |name: &str, commit: Outcome, provenance: Outcome, says: Option<Vec<Point>>, entries: &[Flagged]| {
            let mut review = test_support::review("tool");
            review.good_to_know = says;
            review.checks = vec![
                Check::new(PROVENANCE, provenance, "x"),
                Check::new(source_commit::SOURCE_COMMIT, commit, "x"),
            ];
            let mut vt = FakeVt {
                answers: vec![Lookup::Done(Scan {
                    flagged_by: [("Microsoft Defender".to_string(), name.to_string())].into(),
                    ..scan(true)
                })],
                ..FakeVt::default()
            };
            let prepared = Prepared {
                review,
                unscanned: Some(Unscanned {
                    app: test_support::app("v1.0.0", Some(1), Some(2), &[]),
                    files: vec![file(Some(SHA))],
                    needed: true,
                }),
            };
            let done = scan_all(vec![prepared], Some(&mut vt), entries, 0, PullRequest::default());
            (done[0].checks[2].clone(), done[0].notes.clone())
        };
        let guess = "Trojan:Win32/Wacatac.B!ml";
        let pass = Outcome::Pass;
        let (check, table) = run(guess, pass, pass, None, &[]);
        assert_eq!(check.outcome, Outcome::Noted, "{}", check.detail);
        assert!(check.detail.contains("machine learning guessed"), "{}", check.detail);
        assert!(!check.detail.contains("maintainer"), "{}", check.detail);
        assert_eq!(check.points, Some(vec![Point::DefenderWarning]));
        assert_eq!(check.to_report, ["`tool.zip` (`Trojan:Win32/Wacatac.B!ml`)"]);
        assert!(table.contains("⚠️ Only Microsoft Defender flags it"), "{table}");
        let says = Some(vec![Point::DefenderWarning]);
        assert_eq!(run(guess, pass, pass, says, &[]).0.outcome, Outcome::Noted);
        for (name, commit, provenance, says, why) in [
            ("Trojan:Win32/Wacatac.B", pass, pass, None, "One engine alone"),
            (guess, Outcome::Human, pass, None, "does not confirm"),
            (guess, Outcome::Unproven, pass, None, "does not confirm"),
            (guess, pass, Outcome::Unproven, None, "does not confirm"),
            (guess, pass, pass, Some(Vec::new()), "leaves out `defender-warning`"),
        ] {
            let (check, _) = run(name, commit, provenance, says, &[]);
            assert_eq!(check.outcome, Outcome::Human, "{why}");
            assert!(check.detail.contains(why), "{}", check.detail);
            assert!(check.detail.ends_with("so a maintainer decides."), "{}", check.detail);
            assert_eq!(check.points, Some(vec![Point::DefenderWarning]));
        }
    }

    #[test]
    fn a_failed_file_gets_an_entry_unless_it_is_listed() {
        const NOW: u64 = 1_797_897_600;
        let mut app = test_support::app("v1.0.0", Some(1), Some(2), &[]);
        app.manifest.id = "tool".into();
        let scanned = |by: &[&str], defender: bool| ScanCheck {
            flagged: vec![(
                "tool-setup.exe".into(),
                Scan {
                    flagged: by.len() as u32,
                    defender,
                    flagged_by: named(by),
                    scanned_at: None,
                    ..scan(false)
                },
            )],
            ..ScanCheck::nothing(Check::new(VIRUSTOTAL, Outcome::Fail, "x"))
        };
        let failed = scanned(&["APEX", "Microsoft Defender"], true);
        let text = new_entries(&failed, &app, &[], NOW, Some(7)).unwrap();
        let toml = text.split("```toml\n").nth(1).unwrap().split("```").next().unwrap();
        let dir = test_support::registry("new-entry", &[]);
        std::fs::write(dir.join(flagged::FILE), toml).unwrap();
        let list = flagged::read(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(flagged::validate(&list), Vec::<String>::new());
        assert_eq!(list[0].date, "2026-12-22");
        assert_eq!((list[0].pull_request, list[0].sha256.as_str()), (7, SHA));
        assert_eq!(list[0].engines, named(&["APEX", "Microsoft Defender"]));
        assert_eq!(new_entries(&failed, &app, &list, NOW, Some(7)), None);
        assert_eq!(
            new_entries(&scanned(&["Microsoft Defender"], true), &app, &[], NOW, Some(7)),
            None
        );
        assert_eq!(new_entries(&scanned(&["A", "B"], false), &app, &[], NOW, Some(7)), None);
    }

    #[test]
    fn a_skipped_scan_is_not_green() {
        use super::super::audit::{Part, PullRequest, SOURCE, verdict};
        for scanned in [not_needed(), virustotal_check(&[], None, NOW)] {
            assert_eq!(scanned.check.outcome, Outcome::Unproven);
            assert!(
                scanned.check.detail.starts_with("Not scanned: "),
                "{}",
                scanned.check.detail
            );
            let app = AppReview {
                id: "tool".into(),
                added: true,
                markdown: String::new(),
                checks: vec![scanned.check],
                notes: String::new(),
                target: None,
                maker: None,
                good_to_know: None,
            };
            let source = Part {
                app: "tool".into(),
                check: Check::new(SOURCE, Outcome::Pass, "Claude read 3 files."),
            };
            let pr = PullRequest {
                apps: 1,
                others: &[],
                merge_label: false,
                merges_clean_apps: false,
            };
            let v = verdict(vec![app], vec![source], &pr).unwrap();
            assert!(!v.scanned);
            assert!(v.comment.contains("| VirusTotal | ➖ Not scanned: "), "{}", v.comment);
            assert!(
                v.comment.contains("VirusTotal was not asked about `tool`"),
                "{}",
                v.comment
            );
        }

        use Outcome::{Human, Pass, Unproven};
        assert_eq!(why_scan(false, true, false, Pass, None), None);
        assert_eq!(why_scan(false, true, false, Pass, Some(Pass)), None);
        for (new_project, listed, young, provenance, commit) in [
            (true, true, false, Pass, None),
            (false, false, false, Pass, Some(Pass)),
            (false, true, true, Pass, None),
            (false, true, false, Human, None),
            (false, true, false, Pass, Some(Human)),
            (false, true, false, Pass, Some(Unproven)),
        ] {
            assert!(why_scan(new_project, listed, young, provenance, commit).is_some());
        }
    }

    #[test]
    fn an_app_counts_as_listed_only_under_its_own_repository() {
        let submitted = manifest("https://github.com/a/tool");
        assert!(!is_listed(&submitted, None));
        assert!(!is_listed(&submitted, Some(&manifest("https://github.com/b/tool"))));
        assert!(is_listed(&submitted, Some(&manifest("https://github.com/A/Tool"))));
    }

    #[test]
    fn a_repository_is_as_young_as_its_first_release() {
        let old = "2020-01-01T00:00:00Z";
        let fresh = "2026-12-01T00:00:00Z";
        let young = |created, first: Result<Option<&str>, String>| {
            is_young(created, NOW, &mut || first.clone().map(|d| d.map(str::to_string)))
        };
        assert!(!young(Some(old), Ok(Some(old))));
        assert!(young(Some(fresh), Ok(Some(old))));
        assert!(young(Some(old), Ok(Some(fresh))));
        assert!(young(None, Ok(Some(old))));
        assert!(young(Some(old), Ok(None)));
        assert!(young(Some(old), Err("HTTP 502".into())));
    }

    #[test]
    fn a_file_past_the_budget_waits_even_beside_one_a_maintainer_decides_on() {
        let files = [file(Some(SHA)), file(Some(SHA))];
        let mut vt = FakeVt {
            answers: vec![Lookup::Done(scan(true))],
            budget: Some(1),
            ..FakeVt::default()
        };
        let c = virustotal_check(&files, Some(scan_files(&files, &mut vt, None)), NOW).check;
        assert_eq!(c.outcome, Outcome::Wait);
        assert!(
            c.detail.starts_with("Not scanned yet: 1 of its 2 files."),
            "{}",
            c.detail
        );
        assert_eq!(c.until.as_deref(), Some("2026-12-20T00:00:00Z"));
        assert_eq!(vt.lookups, 1);

        let mut vt = FakeVt {
            answers: vec![Lookup::Unknown],
            budget: Some(1),
            ..FakeVt::default()
        };
        assert_eq!(look_up_or_upload(&files[0], &mut vt).1, Verdict::OutOfBudget);
        assert_eq!((vt.downloads, vt.uploads), (0, 0));
    }

    #[test]
    fn a_pull_request_with_more_files_than_one_check_scans_is_to_be_split() {
        use super::super::audit::{PullRequest, verdict};
        let app = |id: &str, files: usize, outcome: Outcome| {
            let mut check = Check::new(VIRUSTOTAL, outcome, "x");
            check.until = (outcome == Outcome::Wait).then(|| "2026-12-20T00:00:00Z".to_string());
            let file = FileRef {
                name: "a.zip".into(),
                url: "https://example.com/a.zip".into(),
                sha256: None,
            };
            AppReview {
                id: id.into(),
                added: true,
                markdown: String::new(),
                checks: vec![check],
                notes: String::new(),
                maker: None,
                good_to_know: None,
                target: Some(Target {
                    owner: "a".into(),
                    repo: id.into(),
                    tag: None,
                    commit: None,
                    downloads: true,
                    linux: None,
                    files: vec![file; files],
                }),
            }
        };
        let most = REVIEW_REQUESTS as usize;
        let mut fits = vec![
            app("a", most - 1, Outcome::Pass),
            app("b", 1, Outcome::Wait),
            app("c", 9, Outcome::Unproven),
        ];
        let before = fits.clone();
        ask_to_split(&mut fits);
        assert_eq!(fits, before);

        let mut many = vec![app("a", most, Outcome::Pass), app("b", 1, Outcome::Wait)];
        ask_to_split(&mut many);
        assert_eq!(many[0].checks[0].detail, "x");
        assert_eq!(many[1].checks[0].until, None);
        let pr = PullRequest {
            apps: many.len(),
            others: &[],
            merge_label: true,
            merges_clean_apps: false,
        };
        let v = verdict(many, Vec::new(), &pr).unwrap();
        assert!(!v.cleared && v.until.is_none());
        assert!(v.comment.contains("161 files to scan"), "{}", v.comment);
        assert!(v.comment.contains("Split it into smaller"), "{}", v.comment);
    }

    #[test]
    fn a_long_list_of_engines_is_cut_short() {
        let names: Vec<String> = ["A", "B", "C", "D", "E", "F", "G"].map(String::from).to_vec();
        assert_eq!(engine_list(names.iter()), "A, B, C, D, E and 2 more");
        assert_eq!(engine_list(names[..1].iter()), "A");
    }

    #[test]
    fn a_file_without_a_hash_is_downloaded_once() {
        let mut vt = FakeVt {
            answers: vec![Lookup::Unknown],
            ..FakeVt::default()
        };
        let (sha, v) = scan_files(&[file(None)], &mut vt, None).remove(0);
        assert_eq!(v, Verdict::Pending);
        assert_eq!(sha.unwrap().len(), 64);
        assert_eq!((vt.lookups, vt.downloads, vt.uploads), (1 + POLLS, 1, 1));
    }

    #[derive(Default)]
    struct Analyses {
        requests: Vec<String>,
        uploaded: Vec<String>,
        waits: usize,
        ready_after: usize,
        budget: Option<usize>,
    }

    impl Scanner for Analyses {
        fn lookup(&mut self, sha256: &str) -> Result<Lookup, String> {
            self.requests.push(format!("look up {sha256}"));
            Ok(if !self.uploaded.iter().any(|u| u == sha256) {
                Lookup::Unknown
            } else if self.waits < self.ready_after {
                Lookup::Pending
            } else {
                Lookup::Done(Scan {
                    sha256: sha256.into(),
                    ..scan(sha256 == "flagged")
                })
            })
        }
        fn download(&mut self, url: &str) -> Result<Vec<u8>, String> {
            Ok(url.as_bytes().to_vec())
        }
        fn upload(&mut self, name: &str, _bytes: &[u8]) -> Result<(), String> {
            self.requests.push(format!("upload {name}"));
            self.uploaded.push(name.into());
            Ok(())
        }
        fn scan_again(&mut self, sha256: &str) -> Result<(), String> {
            self.requests.push(format!("scan {sha256} again"));
            Ok(())
        }
        fn wait(&mut self) {
            self.waits += 1;
        }
        fn spent(&self) -> bool {
            self.budget.is_some_and(|b| self.requests.len() >= b)
        }
    }

    fn unknown(name: &str) -> File {
        File {
            name: name.into(),
            url: format!("https://example.com/{name}"),
            sha256: Some(name.into()),
        }
    }

    #[test]
    fn every_file_is_sent_before_the_first_result_is_asked_for() {
        let files = [unknown("a"), unknown("b")];
        let mut vt = Analyses {
            ready_after: 1,
            ..Analyses::default()
        };
        let scanned = scan_files(&files, &mut vt, None);
        assert!(scanned.iter().all(|(_, v)| matches!(v, Verdict::Done(_))));
        assert_eq!(
            vt.requests,
            [
                "look up a",
                "upload a",
                "look up b",
                "upload b",
                "look up a",
                "look up b"
            ]
        );

        let mut vt = Analyses {
            ready_after: 1,
            budget: Some(5),
            ..Analyses::default()
        };
        let verdicts: Vec<Verdict> = scan_files(&files, &mut vt, None).into_iter().map(|(_, v)| v).collect();
        assert!(matches!(verdicts[..], [Verdict::Done(_), Verdict::Pending]));
        assert_eq!(vt.requests.len(), 5);
    }

    #[test]
    fn each_app_gets_the_results_of_its_own_files() {
        let prepared = |id: &str, files: &[&str], needed: bool| Prepared {
            review: AppReview {
                id: id.into(),
                added: true,
                markdown: String::new(),
                checks: Vec::new(),
                notes: String::new(),
                target: None,
                maker: None,
                good_to_know: None,
            },
            unscanned: Some(Unscanned {
                app: test_support::app("v1.0.0", Some(1), Some(2), &[]),
                files: files.iter().map(|f| unknown(f)).collect(),
                needed,
            }),
        };
        let apps = || {
            vec![
                prepared("clean", &["a", "b"], true),
                prepared("listed", &["c"], false),
                prepared("packages", &[], true),
                prepared("bad", &["d", "flagged"], true),
            ]
        };
        let mut vt = Analyses::default();
        let done = scan_all(apps(), Some(&mut vt), &[], NOW, PullRequest::default());
        let outcomes: Vec<(&str, Outcome)> = done.iter().map(|a| (a.id.as_str(), a.checks[0].outcome)).collect();
        assert_eq!(
            outcomes,
            [
                ("clean", Outcome::Pass),
                ("listed", Outcome::Unproven),
                ("packages", Outcome::Unproven),
                ("bad", Outcome::Human),
            ]
        );
        assert!(done[0].checks[0].detail.contains("any of its 2 files"));
        assert!(done[3].checks[0].detail.contains("flags `flagged`"));
        assert!(!vt.uploaded.contains(&"c".to_string()));

        let without_key = scan_all(apps(), None, &[], NOW, PullRequest::default());
        assert_eq!(without_key[0].checks[0].outcome, Outcome::Human);
        assert!(without_key[0].checks[0].detail.contains("VIRUSTOTAL_API_KEY"));
    }

    fn manifest(repository: &str) -> Manifest {
        Manifest::parse(
            &format!("name = \"tool\"\nrepository = \"{repository}\"\nalternatives_to = [\"grep\"]\ncategory = \"terminal\"\n"),
            "tool",
        )
        .unwrap()
    }

    fn renamed(entry: &str, in_release: &[&str]) -> (App, github::Release) {
        let mut app = test_support::app("v1.3.1", Some(1), Some(2), &[]);
        let text = format!(
            "name = \"tool\"\nrepository = \"https://github.com/a/tool\"\nalternatives_to = [\"grep\"]\ncategory = \"terminal\"\n{entry}"
        );
        app.manifest = Manifest::parse(&text, "tool").unwrap();
        let mut release = test_support::release("v1.3.1", test_support::NEW);
        let one = release.assets.remove(0);
        release.assets = in_release
            .iter()
            .map(|name| github::ReleaseAsset {
                name: name.to_string(),
                ..one.clone()
            })
            .collect();
        app.meta.assets = release.assets();
        (app, release)
    }

    const OLD_NAME: &str = "[install.windows]\ntype = \"exe\"\nasset_pattern = \"Old_*_x64-setup.exe\"\n";

    #[test]
    fn an_app_whose_entry_fits_no_file_has_its_release_scanned_and_does_not_pass() {
        let (app, release) = renamed(OLD_NAME, &["New_1.3.1_x64-setup.exe", "SHA256SUMS.txt"]);
        let found = to_check(&app, Some(&release));
        let names: Vec<&str> = found.files.iter().map(|f| f.name.as_str()).collect();
        assert!(!found.fits);
        assert_eq!(names, ["New_1.3.1_x64-setup.exe"]);

        let moved = ["the repository is now https://github.com/a/new; update `repository` in the manifest".to_string()];
        let text = nothing_fits(&app, &found.files, &moved);
        for part in [
            "Release `v1.3.1`",
            "`New_1.3.1_x64-setup.exe`",
            "`Old_*_x64-setup.exe`",
            "github.com/a/new",
        ] {
            assert!(text.contains(part), "{text}");
        }

        let (app, release) = renamed(OLD_NAME, &["SHA256SUMS.txt"]);
        let found = to_check(&app, Some(&release));
        assert!(!found.fits && found.files.is_empty());
        assert!(nothing_fits(&app, &[], &[]).contains("no file Rustyard can install"));
    }

    #[test]
    fn a_fitting_file_or_a_package_is_enough_to_install() {
        let (app, release) = renamed(OLD_NAME, &["Old_1.3.1_x64-setup.exe", "extra.exe"]);
        let found = to_check(&app, Some(&release));
        assert!(found.fits);
        assert_eq!(found.files.len(), 1);

        for entry in [
            "[packages]\ncargo = \"tool\"\n",
            "[install.windows]\ntype = \"winget\"\npackage = \"A.Tool\"\n",
            "kind = \"library\"\n",
        ] {
            let (app, release) = renamed(entry, &["notes.txt"]);
            let found = to_check(&app, Some(&release));
            assert!(found.fits && found.files.is_empty(), "{entry}");
        }
    }

    #[test]
    fn only_new_apps_and_moved_repositories_are_reviewed() {
        let a = manifest("https://github.com/a/tool");
        assert_eq!(reason(&a, None, false).as_deref(), Some("New app"));
        assert_eq!(reason(&a, Some(&manifest("https://github.com/A/tool/")), false), None);
        assert!(
            reason(&a, Some(&manifest("https://github.com/b/tool")), false)
                .unwrap()
                .starts_with("Repository changed")
        );
    }

    #[test]
    fn a_listed_app_is_reviewed_when_its_download_files_change() {
        let with = |extra: &str| {
            let text = format!(
                "name = \"tool\"\nrepository = \"https://github.com/a/tool\"\n\
                 alternatives_to = [\"grep\"]\ncategory = \"terminal\"\n{extra}"
            );
            Manifest::parse(&text, "tool").unwrap()
        };
        let listed = with("[install.windows]\ntype = \"zip\"\nasset_pattern = \"tool-*.zip\"\n");
        for changed in [
            "",
            "[install.windows]\ntype = \"zip\"\nasset_pattern = \"other-*.zip\"\n",
            "[install.windows]\ntype = \"exe\"\nasset_pattern = \"tool-*.exe\"\n",
            "[install.windows]\ntype = \"zip\"\nurl = \"https://example.com/tool.zip\"\n",
            "[install.windows]\ntype = \"zip\"\nasset_pattern = \"tool-*.zip\"\n[install.linux]\ntype = \"deb\"\n",
        ] {
            assert_eq!(
                reason(&with(changed), Some(&listed), false).as_deref(),
                Some("Listed app, with other download files"),
                "{changed}"
            );
        }
        let described =
            with("description = \"Finds text.\"\n[install.windows]\ntype = \"zip\"\nasset_pattern = \"tool-*.zip\"\n");
        assert_eq!(reason(&described, Some(&listed), false), None);
    }

    #[test]
    fn a_recheck_reviews_a_listed_app_again() {
        let a = manifest("https://github.com/a/tool");
        assert_eq!(
            reason(&a, Some(&manifest("https://github.com/a/tool")), true).as_deref(),
            Some("Listed app, checked again")
        );
        assert_eq!(reason(&a, None, true).as_deref(), Some("New app"));
    }

    #[derive(Default)]
    pub(in super::super) struct FakeGitHub {
        pub(in super::super) attestation: Option<github::Attestation>,
        pub(in super::super) runs: Vec<github::Run>,
        pub(in super::super) jobs: Vec<github::Job>,
        pub(in super::super) uploader: Option<(&'static str, &'static str)>,
        pub(in super::super) on_default: bool,
        pub(in super::super) account_created: Option<&'static str>,
        pub(in super::super) followers: u64,
        pub(in super::super) orgs: Vec<&'static str>,
        pub(in super::super) other_repo: Option<(&'static str, &'static str)>,
        pub(in super::super) releases: u32,
        pub(in super::super) compares: u32,
    }

    impl Lookups for FakeGitHub {
        fn attestation(&mut self, _: &str, _: &str, _: &str) -> Result<Option<github::Attestation>, String> {
            Ok(self.attestation.clone())
        }
        fn tag_commit(&mut self, _: &str, _: &str, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn first_release(&mut self, _: &str, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn runs(&mut self, _: &str, _: &str, commit: Option<&str>, _: &str) -> Result<Vec<github::Run>, String> {
            let wanted = |r: &&github::Run| commit.is_none_or(|c| r.head_sha == c);
            Ok(self.runs.iter().filter(wanted).cloned().collect())
        }
        fn jobs(&mut self, _: &str, _: &str, _: u64) -> Result<Vec<github::Job>, String> {
            Ok(self.jobs.clone())
        }
        fn release(&mut self, _: &str, _: &str, tag: &str) -> Result<Option<github::Release>, String> {
            self.releases += 1;
            let uploader = self.uploader.map(|(login, kind)| github::Account {
                login: login.into(),
                kind: kind.into(),
                created_at: None,
                public_repos: None,
                followers: None,
            });
            Ok(Some(github::Release {
                tag_name: tag.into(),
                published_at: None,
                draft: false,
                prerelease: false,
                assets: ["tool.tar.gz", "tool.zip"]
                    .into_iter()
                    .map(|name| github::ReleaseAsset {
                        name: name.into(),
                        browser_download_url: String::new(),
                        size: 1,
                        digest: None,
                        uploader: uploader.clone(),
                        updated_at: None,
                    })
                    .collect(),
            }))
        }
        fn tag_on_default_branch(&mut self, _: &str, _: &str, _: &str) -> Result<bool, String> {
            self.compares += 1;
            Ok(self.on_default)
        }
        fn account(&mut self, login: &str) -> Result<Option<github::Account>, String> {
            Ok(self.account_created.map(|c| github::Account {
                login: login.into(),
                kind: "User".into(),
                created_at: Some(c.into()),
                public_repos: Some(12),
                followers: Some(self.followers),
            }))
        }

        fn public_orgs(&mut self, _: &str) -> Result<Vec<String>, String> {
            Ok(self.orgs.iter().map(|o| o.to_string()).collect())
        }

        fn owned_repos(&mut self, _: &str) -> Result<Vec<github::OwnedRepo>, String> {
            Ok(self
                .other_repo
                .iter()
                .map(|(name, created)| github::OwnedRepo {
                    name: (*name).into(),
                    fork: false,
                    created_at: Some((*created).into()),
                })
                .collect())
        }
    }

    pub(in super::super) fn release_file(name: &str) -> File {
        File {
            name: name.into(),
            url: format!("https://github.com/a/tool/releases/download/v1/{name}"),
            sha256: Some(SHA.into()),
        }
    }

    #[test]
    fn an_attested_file_passes_provenance() {
        let mut gh = FakeGitHub {
            attestation: Some(github::Attestation::default()),
            ..FakeGitHub::default()
        };
        let c = provenance(&[release_file("tool.tar.gz")], "a", "tool", Some("v1"), &mut gh);
        assert_eq!(c.outcome, Outcome::Pass);
        assert!(c.detail.contains("attests"), "{}", c.detail);
        assert_eq!(gh.releases, 0);
    }

    #[test]
    fn files_uploaded_by_actions_from_the_default_branch_pass() {
        let mut gh = FakeGitHub {
            uploader: Some(("github-actions[bot]", "Bot")),
            on_default: true,
            ..FakeGitHub::default()
        };
        let files = [release_file("tool.tar.gz"), release_file("tool.zip")];
        let c = provenance(&files, "a", "tool", Some("v1"), &mut gh);
        assert_eq!(c.outcome, Outcome::Pass, "{}", c.detail);
        assert!(
            c.detail.starts_with("Every file: GitHub Actions uploaded it from v1"),
            "{}",
            c.detail
        );
        assert_eq!((gh.releases, gh.compares), (1, 1));
        gh.on_default = false;
        gh.compares = 0;
        let c = provenance(&files, "a", "tool", Some("v1"), &mut gh);
        assert_eq!(c.outcome, Outcome::Human);
    }

    #[test]
    fn a_file_another_github_app_uploaded_needs_a_maintainer() {
        let mut gh = FakeGitHub {
            uploader: Some(("someones-app[bot]", "Bot")),
            on_default: true,
            ..FakeGitHub::default()
        };
        let c = provenance(&[release_file("tool.zip")], "a", "tool", Some("v1"), &mut gh);
        assert_eq!(c.outcome, Outcome::Human);
        assert!(c.detail.contains("not GitHub Actions"), "{}", c.detail);
    }

    #[test]
    fn a_file_uploaded_by_hand_or_from_elsewhere_needs_a_maintainer() {
        let mut gh = FakeGitHub {
            uploader: Some(("someone", "User")),
            ..FakeGitHub::default()
        };
        let c = provenance(&[release_file("tool.zip")], "a", "tool", Some("v1"), &mut gh);
        assert_eq!(c.outcome, Outcome::Human);
        assert!(c.detail.contains("by hand by someone"), "{}", c.detail);
        let elsewhere = File {
            name: "tool.zip".into(),
            url: "https://example.com/tool.zip".into(),
            sha256: None,
        };
        let c = provenance(&[elsewhere], "a", "tool", Some("v1"), &mut FakeGitHub::default());
        assert_eq!(c.outcome, Outcome::Human);
        assert!(provenance(&[], "a", "tool", None, &mut gh).outcome == Outcome::Pass);
    }

    const NOW: u64 = 1_797_681_600;

    #[test]
    fn a_young_account_needs_a_maintainer() {
        let now = NOW;
        let mut gh = FakeGitHub {
            account_created: Some("2019-03-01T00:00:00Z"),
            other_repo: Some(("dotfiles", "2020-05-01T00:00:00Z")),
            ..FakeGitHub::default()
        };
        let c = publisher("a", "tool", now, &mut gh);
        assert_eq!(c.outcome, Outcome::Pass);
        assert_eq!(
            c.detail,
            "a since March 2019, 12 public repositories; it made dotfiles in May 2020."
        );
        gh.account_created = Some("2026-12-01T00:00:00Z");
        assert_eq!(publisher("a", "tool", now, &mut gh).outcome, Outcome::Human);
        assert_eq!(
            publisher("a", "tool", now, &mut FakeGitHub::default()).outcome,
            Outcome::Human
        );
    }

    #[test]
    fn an_old_account_with_no_track_record_needs_a_maintainer() {
        let mut gh = FakeGitHub {
            account_created: Some("2019-03-01T00:00:00Z"),
            other_repo: Some(("tool", "2019-04-01T00:00:00Z")),
            ..FakeGitHub::default()
        };
        let c = publisher("a", "tool", NOW, &mut gh);
        assert_eq!(c.outcome, Outcome::Human);
        assert!(c.detail.contains("may have been bought"));
        gh.followers = 25;
        assert_eq!(publisher("a", "tool", NOW, &mut gh).outcome, Outcome::Pass);
    }

    #[test]
    fn the_owner_an_org_member_or_the_uploader_makes_the_app() {
        let mut gh = FakeGitHub::default();
        assert!(made_by("Acme", "acme", "tool", None, &mut gh));
        assert!(!made_by("someone", "acme", "tool", Some("v1"), &mut gh));
        gh.orgs = vec!["ACME"];
        assert!(made_by("someone", "acme", "tool", None, &mut gh));
        let mut gh = FakeGitHub {
            uploader: Some(("someone", "User")),
            ..FakeGitHub::default()
        };
        assert!(made_by("someone", "acme", "tool", Some("v1"), &mut gh));
        assert!(!made_by("someone", "acme", "tool", None, &mut gh));
    }

    #[test]
    fn only_a_github_login_can_be_mentioned() {
        assert!(is_login("bw-front") && is_login("A1"));
        assert!(!is_login("") && !is_login("-x") && !is_login("a b") && !is_login("a@b") && !is_login(&"a".repeat(40)));
    }
}
