use crate::assets::Asset;
use crate::good_to_know::GoodToKnow;
use crate::manifest::{Alternative, Manifest, Relation, is_commit, is_valid_crate};
use crate::paths::Paths;
use crate::platform::Os;
use crate::policy::{Accept, Block};
use crate::{Error, Result, bail, funding, net, receipts, self_update};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

pub const SCHEMA: u32 = 1;

// EXTERNAL: GitHub serves release assets uncompressed whatever the client asks for.
pub const DEFAULT_URL: &str = "https://github.com/rustyardorg/rustyard/releases/download/registry/index.json.gz";

// EXTERNAL: released versions of Rustyard fetch this one, and saved it in settings files even when the user never
// changed it.
pub const LEGACY_URL: &str = "https://github.com/rustyardorg/rustyard/releases/download/registry/index.json";

const MAX_INDEX: u64 = 64 * 1024 * 1024;

const BUNDLED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/index.json.deflate"));

const BUNDLED_GENERATED_AT: &str = include_str!(concat!(env!("OUT_DIR"), "/generated_at"));

/// The snapshot compiled into the binary: the newest published index in a
/// release, `registry/index.json` in any other build.
pub fn bundled() -> String {
    use std::io::Read;
    let mut json = String::new();
    flate2::read::DeflateDecoder::new(BUNDLED)
        .read_to_string(&mut json)
        .expect("bundled registry index inflates");
    json
}

/// Popular swaps the app and the website show first, by incumbent id. Each
/// shows only if the registry still lists an alternative for it.
pub const FEATURED: [&str; 4] = ["vscode", "grep", "tmux", "bash"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Index {
    pub schema: u32,
    /// RFC 3339 UTC timestamp. Used to refuse rollbacks to older indexes.
    pub generated_at: String,
    /// Written in Rust.
    pub apps: Vec<App>,
    // EXTERNAL: released versions of Rustyard show everything in `apps` as Rust, and ignore fields they do not know.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub incumbents: Vec<Incumbent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rustyard: Option<self_update::Release>,
    /// Applications and releases maintainers pulled. The builder already leaves
    /// them out; clients refuse them and warn about copies already installed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<Block>,
    /// Upstream changes maintainers accepted that this index already takes into
    /// account. The next build looks up the applications of any other.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::features::lenient"
    )]
    pub accepted: Vec<Accept>,
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::features::lenient"
    )]
    pub features: Vec<crate::features::Feature>,
}

/// The apps written in one other language than Rust.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub language: String,
    pub about: String,
    /// What to know before installing its apps. Set, the section is marked
    /// as experimental.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    pub apps: Vec<App>,
}

impl Section {
    pub fn id(&self) -> String {
        crate::languages::section_id(&self.language)
    }
    pub fn experimental(&self) -> bool {
        self.warning.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct App {
    pub manifest: Manifest,
    #[serde(default)]
    pub meta: Meta,
}

/// A label on an app that its makers can clear.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fix {
    pub label: &'static str,
    pub note: String,
    /// GitHub's form for a new issue in the app's repository, filled in.
    pub issue: String,
}

const CONTRIBUTING: &str = "https://github.com/rustyardorg/rustyard/blob/main/CONTRIBUTING.md";

fn new_issue(owner: &str, repo: &str, title: &str, body: &str) -> String {
    use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
    format!(
        "https://github.com/{owner}/{repo}/issues/new?title={}&body={}",
        utf8_percent_encode(title, NON_ALPHANUMERIC),
        utf8_percent_encode(body, NON_ALPHANUMERIC)
    )
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Advisory {
    /// `RUSTSEC-YYYY-NNNN`.
    pub id: String,
    #[serde(rename = "crate")]
    pub krate: String,
    pub version: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meta {
    pub description: String,
    pub stars: u64,
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub archived: bool,
    pub pushed_at: Option<String>,
    /// Share of the repository's code that is in the app's language, 0–100.
    pub rust_percent: u8,
    pub crate_name: Option<String>,
    pub latest_version: Option<String>,
    pub released_at: Option<String>,
    /// Installable assets of the latest release, plus checksum and signature files.
    pub assets: Vec<Asset>,
    /// Operating systems with a resolvable installation method.
    pub platforms: Vec<Os>,
    /// Logo: the manifest's `icon`, else the owning organisation's avatar,
    /// else a square icon found among the repository's files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// The service this is an unofficial client for.
    // EXTERNAL: Rustyard 0.4 rejects unknown fields in a manifest but ignores them here, so this, `keywords` and `native_only` are here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unofficial: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub native_only: Vec<Os>,
    /// GitHub's ids for the repository and its owner. They survive renames;
    /// the registry builder holds an application whose ids change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_id: Option<u64>,
    /// The language it is written in, when that is not Rust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// The app's language is the repository's second largest, not its largest.
    /// Such apps are listed and labelled, but Oxidize never suggests them
    /// as replacements. Derived from GitHub, never set in a manifest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial_rust: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    /// The repository is not established (`policy::established`): few
    /// people use it yet, so a bad release is less likely to be noticed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub new_project: bool,
    /// The repository is large (`policy::large`): many stars and over a year
    /// old.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub large_repo: bool,
    /// SHA-256 (hex) of offered files that GitHub has a build attestation
    /// for: built by GitHub Actions in the application's repository.
    /// Looked up for new projects only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attested: Vec<String>,
    /// For a new project: the sha256 of each kept file that GitHub Actions
    /// uploaded, rather than a person.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uploaded_by_actions: Vec<String>,
    /// Every file Rustyard downloads for the offered release is attested by
    /// GitHub, or GitHub Actions uploaded it from a tag on the default branch.
    /// `None` when nothing is downloaded, or GitHub has not been asked yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_build: Option<bool>,
    /// Crates the app's own package depends on in the offered release's
    /// `Cargo.lock` with a serious RustSec vulnerability, when the advisory and
    /// a fixed version of the crate both came out at least 90 days before the
    /// release.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub advisories: Vec<Advisory>,
    /// Where to give money to the project, from its GitHub funding file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub funding: Vec<funding::Link>,
    /// Compatibility tests of the offered release, one per platform tested
    /// (`compat`). A failed test is a label only.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tested: Vec<crate::compat::Report>,
    /// What the app is known to have or lack, from
    /// `registry/claims/<id>.toml`, in the order of [`Index::features`].
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "crate::features::lenient"
    )]
    pub features: Vec<crate::features::Claim>,
    /// What a person should know before installing: the manifest's
    /// `good_to_know`, else what the source review found. `None` when neither
    /// says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub good_to_know: Option<GoodToKnow>,
    /// How to build the offered release where it has no file to install.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_build: Option<SourceBuild>,
}

/// A build of the offered release from its source, with Cargo.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceBuild {
    pub package: String,
    /// The commit the release's tag pointed at when the registry read it.
    pub commit: String,
    // EXTERNAL: Rustyard before source builds shows an app as installable on every system in `Meta::platforms`, so
    // these are apart from them.
    pub platforms: Vec<Os>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Incumbent {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Executable names that reveal it is installed.
    #[serde(default)]
    pub commands: Vec<String>,
    /// Names it has in the Start menu, /Applications or a Linux app menu.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub apps: Vec<String>,
    /// Limit detection to these systems (a `find.exe` on Windows is not GNU find).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub os: Vec<Os>,
    /// The company behind it when its name does not say (`"JetBrains"` for
    /// IntelliJ IDEA), so searching for the company finds what replaces it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maker: Option<String>,
}

impl App {
    pub fn alternative_to(&self, inc: &Incumbent) -> Option<&Alternative> {
        self.manifest.alternatives_to.iter().find(|alt| inc.matches(alt.name()))
    }

    pub fn id(&self) -> &str {
        &self.manifest.id
    }
    pub fn description(&self) -> &str {
        self.manifest.description.as_deref().unwrap_or(&self.meta.description)
    }
    pub fn supports(&self, os: Os) -> bool {
        self.meta.platforms.contains(&os) || self.source_build(os).is_some()
    }
    pub fn source_build(&self, os: Os) -> Option<&SourceBuild> {
        self.meta.source_build.as_ref().filter(|b| b.platforms.contains(&os))
    }
    pub fn native_only(&self, os: Os) -> bool {
        self.meta.native_only.contains(&os) || self.manifest.install.get(&os).is_some_and(|o| !o.emulation)
    }

    pub fn keywords(&self) -> &[String] {
        if self.meta.keywords.is_empty() {
            &self.manifest.keywords
        } else {
            &self.meta.keywords
        }
    }
    pub fn unofficial(&self) -> Option<&str> {
        self.meta.unofficial.as_deref().or(self.manifest.unofficial.as_deref())
    }
    pub fn unofficial_note(&self) -> Option<String> {
        self.unofficial()
            .map(|s| format!("Unofficial {s} client: not made or approved by {s}."))
    }
    pub fn language(&self) -> &str {
        self.meta.language.as_deref().unwrap_or(crate::languages::RUST)
    }
    pub fn partial_rust(&self) -> bool {
        self.meta.partial_rust
    }
    /// What to know before installing it, when there is something.
    pub fn good_to_know(&self) -> Option<&GoodToKnow> {
        self.meta.good_to_know.as_ref().filter(|g| !g.points.is_empty())
    }
    pub fn new_project(&self) -> bool {
        self.meta.new_project
    }
    pub fn verified_build(&self) -> bool {
        self.meta.verified_build == Some(true)
    }
    pub fn verified_build_note(&self) -> Option<String> {
        let (owner, repo) = self.manifest.github()?;
        self.verified_build()
            .then(|| format!("Verified build: every file Rustyard downloads came from GitHub Actions in {owner}/{repo}, not from someone's own computer."))
    }
    fn unproven_build(&self) -> bool {
        self.meta.verified_build == Some(false)
    }
    /// Shown as the Unverified build label: the registry looked, and at
    /// least one downloaded file has no proof of where it was built. A large
    /// repository gets the Large repo label instead.
    pub fn unverified_build_note(&self) -> Option<String> {
        let (owner, repo) = self.manifest.github()?;
        (self.unproven_build() && !self.meta.large_repo).then(|| {
            format!(
                "Unverified build: nothing shows that the files Rustyard downloads were built from the source in {owner}/{repo}. \
                 They may have been built and uploaded from someone's own computer."
            )
        })
    }
    pub fn large_repo_note(&self) -> Option<String> {
        let (owner, repo) = self.manifest.github()?;
        (self.unproven_build() && self.meta.large_repo).then(|| {
            format!(
                "Large repo: {owner}/{repo} has at least 10,000 stars and is more than a year old. \
                 Nothing shows where its release files were built, but so many people use it that a bad release would be noticed quickly."
            )
        })
    }
    pub fn advisories_note(&self) -> Option<String> {
        if self.meta.advisories.is_empty() {
            return None;
        }
        let mut crates: Vec<(String, Vec<&str>)> = Vec::new();
        for a in &self.meta.advisories {
            let name = format!("{} {}", a.krate, a.version);
            match crates.iter_mut().find(|(n, _)| *n == name) {
                Some((_, ids)) => ids.push(&a.id),
                None => crates.push((name, vec![&a.id])),
            }
        }
        let list = crates
            .iter()
            .map(|(name, ids)| format!("{name} ({})", ids.join(", ")))
            .collect::<Vec<_>>()
            .join("; ");
        let release = self
            .meta
            .latest_version
            .as_deref()
            .map(|v| format!("{} came", crate::version::display(v)))
            .unwrap_or_else(|| "This release came".to_string());
        Some(format!(
            "Vulnerable dependencies: {release} out with crates that had a serious known vulnerability, \
             with a fixed version out for at least 3 months by then: {list}. The app is not always affected; updating the crates fixes it."
        ))
    }
    pub fn fixes(&self) -> Vec<Fix> {
        let Some((owner, repo)) = self.manifest.github() else {
            return Vec::new();
        };
        let page = format!("{}/apps/{}/", crate::api::SITE, self.id());
        let release = self
            .meta
            .latest_version
            .as_deref()
            .map_or("the latest release", crate::version::display)
            .to_string();
        let mut fixes = Vec::new();
        if let Some(note) = self.unverified_build_note() {
            let body = format!(
                "[Rustyard]({page}) labels {name} **Unverified build**: nothing shows that the files of {release} were built from the source in this repository.\n\n\
                 Building the release files in GitHub Actions and attesting them with \
                 [`actions/attest-build-provenance`](https://github.com/actions/attest-build-provenance) fixes it. \
                 GitHub then records which workflow run built each file, and anyone can check it with `gh attestation verify`. \
                 Rustyard checks each new release and shows a **Verified build** badge instead.\n\n\
                 More: {CONTRIBUTING}#verified-build",
                name = self.manifest.name,
            );
            fixes.push(Fix {
                label: "Unverified build",
                note,
                issue: new_issue(owner, repo, "Attest the release files' build provenance", &body),
            });
        }
        if let Some(note) = self.advisories_note() {
            let list: String = self
                .meta
                .advisories
                .iter()
                .map(|a| {
                    format!(
                        "- `{} {}`: [{id}](https://rustsec.org/advisories/{id}.html)\n",
                        a.krate,
                        a.version,
                        id = a.id
                    )
                })
                .collect();
            let body = format!(
                "[Rustyard]({page}) labels {name} **Vulnerable dependencies**: {release} uses crates with a serious known vulnerability \
                 (reachable over the network, with high impact on the data the app handles), with a fixed version out for at least 3 months before the release:\n\n\
                 {list}\n\
                 The app is not always affected. Updating the crates (`cargo update`, or a newer version in `Cargo.toml`) and making a new release removes the label. \
                 `cargo audit` lists them too.\n\n\
                 More: {CONTRIBUTING}#vulnerable-dependencies",
                name = self.manifest.name,
            );
            fixes.push(Fix {
                label: "Vulnerable dependencies",
                note,
                issue: new_issue(owner, repo, "Update crates with known vulnerabilities", &body),
            });
        }
        fixes
    }
    pub fn new_project_note(&self) -> Option<String> {
        self.new_project_detail().map(|d| format!("New project: {d}"))
    }
    /// The new project note without its label, for a page that shows the
    /// label itself.
    pub fn new_project_detail(&self) -> Option<String> {
        self.new_project().then(|| {
            format!(
                "{}{}. Few people use it yet, so a bad release may go unnoticed for a while.",
                stars(self.meta.stars),
                self.meta
                    .created_at
                    .as_deref()
                    .and_then(month_year)
                    .map(|m| format!(", on GitHub since {m}"))
                    .unwrap_or_default()
            )
        })
    }
    /// What to tell someone about to install a new project's file
    /// (`sha256`, when it is known) at `now` (Unix seconds). Empty for
    /// other apps.
    pub fn new_project_warning(&self, sha256: Option<&str>, now: u64) -> Vec<String> {
        let Some(note) = self.new_project_note() else {
            return Vec::new();
        };
        let mut lines = vec![note];
        if let Some(line) = self.fresh_release_note(now) {
            lines.push(line);
        }
        let source = self.manifest.github().map(|(owner, repo)| format!("{owner}/{repo}"));
        if let Some(source) = &source {
            lines.push(format!(
                "Published by {} on GitHub: {}",
                source, self.manifest.repository
            ));
        }
        if let Some(sha) = sha256 {
            let attested = self.meta.attested.iter().any(|a| a.eq_ignore_ascii_case(sha));
            lines.push(match (attested, &source) {
                (true, Some(source)) => format!("GitHub confirms this file was built by GitHub Actions in {source}."),
                _ => "GitHub has no build record for this file, so it may have been built on the publisher's own computer."
                    .to_string(),
            });
        }
        lines
    }
    /// The project's donation links that are safe to open: https only.
    pub fn funding(&self) -> impl Iterator<Item = &funding::Link> {
        self.meta.funding.iter().filter(|l| l.is_valid())
    }
    pub fn tested_on(&self, platform: crate::platform::Platform) -> Option<&crate::compat::Report> {
        self.meta
            .tested
            .iter()
            .find(|r| r.platform == platform && r.describes(self))
    }
    /// "Installs and starts on Linux x86-64 and macOS ARM64; failed on Windows
    /// ARM64", from the install checks of the offered release. None when it was
    /// not checked.
    pub fn tested_summary(&self) -> Option<String> {
        use crate::compat::Outcome;
        let on = |outcome: Outcome| -> Vec<String> {
            let mut list: Vec<_> = self
                .meta
                .tested
                .iter()
                .filter(|r| r.outcome == outcome && r.describes(self))
                .map(|r| r.platform)
                .collect();
            list.sort_by_key(|p| (p.os, p.arch));
            list.iter().map(ToString::to_string).collect()
        };
        let and = |l: Vec<String>| match l.split_last() {
            Some((last, [])) => last.clone(),
            Some((last, rest)) => format!("{} and {last}", rest.join(", ")),
            None => String::new(),
        };
        let parts: Vec<String> = [
            (on(Outcome::Starts), "Installs and starts on"),
            (on(Outcome::Fails), "Failed on"),
        ]
        .into_iter()
        .filter(|(l, _)| !l.is_empty())
        .map(|(l, what)| format!("{what} {}", and(l)))
        .collect();
        (!parts.is_empty()).then(|| {
            let mut s = parts.join("; ");
            if parts.len() == 2 {
                s = s.replacen("; Failed", "; failed", 1);
            }
            s
        })
    }
    pub fn partial_rust_note(&self) -> Option<String> {
        self.partial_rust().then(|| {
            format!(
                "Partly written in {0}: {0} is {1}% of the code, and another language makes up more.",
                self.language(),
                self.meta.rust_percent
            )
        })
    }
}

impl App {
    fn fresh_release_note(&self, now: u64) -> Option<String> {
        let published = self.meta.released_at.as_deref()?;
        let days = (0..FRESH_DAYS)
            .find(|d| published >= crate::policy::rfc3339(now.saturating_sub((d + 1) * 86_400)).as_str())?;
        let when = match days {
            0 => "today".to_string(),
            1 => "yesterday".to_string(),
            d => format!("{d} days ago"),
        };
        let version = self
            .meta
            .latest_version
            .as_deref()
            .map(crate::version::display)
            .unwrap_or("This release");
        Some(format!(
            "New release: {version} came out {when}, so few people have tried it yet."
        ))
    }
}

pub const FRESH_DAYS: u64 = 7;

pub fn stars(n: u64) -> String {
    if n == 1 { "1 star".into() } else { format!("{n} stars") }
}

pub fn month_year(rfc3339: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let year = rfc3339.get(0..4)?;
    let month: usize = rfc3339.get(5..7)?.parse().ok()?;
    Some(format!("{} {year}", MONTHS.get(month.checked_sub(1)?)?))
}

fn normalized(s: &str) -> impl Iterator<Item = char> {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase)
}

fn normalized_ascii(s: &str) -> impl Iterator<Item = u8> {
    s.bytes()
        .filter(u8::is_ascii_alphanumeric)
        .map(|b| b.to_ascii_lowercase())
}

/// Lowercase alphanumerics only: "VS Code" and "vscode" compare equal.
pub fn normalize(s: &str) -> String {
    if !s.is_ascii() {
        return normalized(s).collect();
    }
    let mut out = String::with_capacity(s.len());
    out.extend(normalized_ascii(s).map(char::from));
    out
}

pub(crate) fn normal_form(s: &str) -> Cow<'_, str> {
    if s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
        s.into()
    } else {
        normalize(s).into()
    }
}

pub(crate) fn normalizes_to(s: &str, n: &str) -> bool {
    if s.is_ascii() {
        normalized_ascii(s).eq(n.bytes())
    } else {
        normalized(s).eq(n.chars())
    }
}

pub(crate) fn normalizes_to_start(s: &str, n: &str) -> bool {
    let mut chars = normalized(s);
    n.chars().all(|c| chars.next() == Some(c))
}

impl Incumbent {
    pub fn matches(&self, name: &str) -> bool {
        self.matches_normalized(&normal_form(name))
    }

    pub(crate) fn matches_normalized(&self, n: &str) -> bool {
        let same = |s: &str| normalizes_to(s, n);
        !n.is_empty() && (same(&self.id) || same(&self.name) || self.aliases.iter().any(|a| same(a)))
    }
}

impl Index {
    pub fn parse(bytes: &[u8]) -> Result<Index> {
        let index: Index = serde_json::from_slice(bytes)?;
        index.validate()?;
        Ok(index)
    }

    /// Client-side checks on a downloaded index: supported schema, and
    /// every manifest passes the same validation CI applies.
    pub fn validate(&self) -> Result<()> {
        if self.schema != SCHEMA {
            bail!(
                "registry schema {} is not supported by this version of Rustyard; please update",
                self.schema
            );
        }
        for app in self.every_app() {
            let problems = app.manifest.validate();
            if !problems.is_empty() {
                bail!(
                    "registry entry `{}` is invalid: {}",
                    app.manifest.id,
                    problems.join("; ")
                );
            }
            for a in &app.meta.assets {
                if !a.url.starts_with("https://") {
                    bail!("registry entry `{}` has a non-HTTPS asset URL", app.manifest.id);
                }
            }
            if let Some(build) = &app.meta.source_build
                && !(is_valid_crate(&build.package) && is_commit(&build.commit))
            {
                bail!("registry entry `{}` has an invalid source build", app.manifest.id);
            }
        }
        Ok(())
    }

    pub fn block(&self, id: &str, version: Option<&str>, sha256: Option<&str>) -> Option<&Block> {
        self.blocked.iter().find(|b| b.covers(id, version, sha256))
    }

    pub fn blocked_installs<'a>(
        &'a self,
        installed: &'a [receipts::Receipt],
    ) -> Vec<(&'a receipts::Receipt, &'a Block)> {
        installed
            .iter()
            .filter_map(|r| Some((r, self.block(&r.id, Some(&r.version), r.sha256.as_deref())?)))
            .collect()
    }

    pub fn app(&self, id: &str) -> Option<&App> {
        self.every_app().find(|a| a.manifest.id == id)
    }

    /// The Rust apps, then those of each section.
    pub fn every_app(&self) -> impl Iterator<Item = &App> {
        self.apps.iter().chain(self.sections.iter().flat_map(|s| &s.apps))
    }

    pub fn every_app_mut(&mut self) -> impl Iterator<Item = &mut App> {
        self.apps
            .iter_mut()
            .chain(self.sections.iter_mut().flat_map(|s| &mut s.apps))
    }

    pub fn into_every_app(self) -> Vec<App> {
        self.apps
            .into_iter()
            .chain(self.sections.into_iter().flat_map(|s| s.apps))
            .collect()
    }

    /// For an app that is not written in Rust: its language, and what to know
    /// about that language before installing the app.
    pub fn language_note(&self, app: &App) -> Option<String> {
        let section = self.section(&crate::languages::section_id(app.language()))?;
        let warning = section.warning.as_deref().map(|w| format!(" {w}")).unwrap_or_default();
        Some(format!("Written in {}, not Rust.{warning}", section.language))
    }

    pub fn section(&self, id: &str) -> Option<&Section> {
        self.sections.iter().find(|s| s.id() == id)
    }

    /// The index with the section's apps in place of the Rust ones, to search
    /// or list it the same way.
    pub fn of_section(&self, section: &Section) -> Index {
        Index {
            schema: self.schema,
            generated_at: self.generated_at.clone(),
            apps: section.apps.clone(),
            sections: Vec::new(),
            incumbents: self.incumbents.clone(),
            rustyard: None,
            blocked: self.blocked.clone(),
            accepted: Vec::new(),
            features: self.features.clone(),
        }
    }

    pub fn incumbent(&self, name: &str) -> Option<&Incumbent> {
        let n = normal_form(name);
        self.incumbents.iter().find(|i| i.matches_normalized(&n))
    }

    pub fn incumbent_name<'a>(&'a self, alt: &'a str) -> &'a str {
        self.incumbent(alt).map(|i| i.name.as_str()).unwrap_or(alt)
    }

    pub fn feature(&self, id: &str) -> Option<&crate::features::Feature> {
        self.features.iter().find(|f| f.id == id)
    }

    /// The feature's name, or its id when the index does not list it.
    pub fn feature_name<'a>(&'a self, id: &'a str) -> &'a str {
        self.feature(id).map(|f| f.name.as_str()).unwrap_or(id)
    }

    pub fn alternatives_for(&self, inc: &Incumbent) -> Vec<(&App, Relation, Option<&str>)> {
        let mut out: Vec<_> = self
            .apps
            .iter()
            .filter_map(|app| app.alternative_to(inc).map(|alt| (app, alt.relation(), alt.notes())))
            .collect();
        out.sort_by(|a, b| {
            (a.0.partial_rust().cmp(&b.0.partial_rust()))
                .then(a.1.cmp(&b.1))
                .then(b.0.meta.stars.cmp(&a.0.meta.stars))
        });
        out
    }
}

/// Load the newest index of the registry at `url` available locally: the
/// cached download, or the snapshot compiled into the binary. The snapshot is
/// the official registry's, so another registry's download is used whatever
/// its date.
pub fn load(paths: &Paths, url: &str) -> Index {
    if !is_official(url)
        && let Some(own) = cached(paths, url)
    {
        return own;
    }
    match cached(paths, DEFAULT_URL) {
        Some(c) if c.generated_at.as_str() >= BUNDLED_GENERATED_AT => c,
        _ => Index::parse(bundled().as_bytes()).expect("bundled registry index is valid"),
    }
}

fn cached(paths: &Paths, url: &str) -> Option<Index> {
    Index::parse(&std::fs::read(cache_file(paths, url)).ok()?).ok()
}

fn is_official(url: &str) -> bool {
    let plain = url.trim().split(['?', '#']).next().unwrap_or_default();
    [DEFAULT_URL, LEGACY_URL].iter().any(|u| u.eq_ignore_ascii_case(plain))
}

fn cache_name(url: &str) -> String {
    if is_official(url) {
        "index".into()
    } else {
        format!("index-{}", &net::sha256(url.as_bytes())[..16])
    }
}

fn cache_file(paths: &Paths, url: &str) -> std::path::PathBuf {
    paths.cache.join(cache_name(url) + ".json")
}

// EXTERNAL: older versions of Rustyard keep the ETag alone in `index.etag`, and send that file as it is.
fn synced_file(paths: &Paths, url: &str) -> std::path::PathBuf {
    paths.cache.join(cache_name(url) + ".synced")
}

struct Synced {
    etag: String,
    generated_at: String,
}

impl Synced {
    fn read(paths: &Paths, url: &str) -> Option<Synced> {
        let text = std::fs::read_to_string(synced_file(paths, url)).ok()?;
        let (etag, generated_at) = text.split_once('\n')?;
        Some(Synced {
            etag: etag.into(),
            generated_at: generated_at.into(),
        })
    }

    fn write(&self, paths: &Paths, url: &str) -> Result<()> {
        let text = format!("{}\n{}", self.etag, self.generated_at);
        receipts::write_atomic(&synced_file(paths, url), text.as_bytes())
    }

    fn is_covered_by(&self, current: &Index) -> bool {
        self.generated_at <= current.generated_at
    }
}

pub enum SyncOutcome {
    Unchanged,
    Updated(Box<Index>),
}

/// Download the index if it changed. Refuses indexes that fail validation
/// or that are older than the one already held from `url` (rollback
/// protection).
pub fn sync(paths: &Paths, url: &str, current: &Index) -> Result<SyncOutcome> {
    sync_with(paths, url, current, &|url, etag| net::get_if_changed(url, etag))
}

type Get<'a> = &'a dyn Fn(&str, Option<&str>) -> Result<net::Fetched>;

fn sync_with(paths: &Paths, url: &str, current: &Index, get: Get) -> Result<SyncOutcome> {
    let held = if is_official(url) {
        Some(current.generated_at.clone())
    } else {
        cached(paths, url)
            .map(|i| i.generated_at)
            .or_else(|| Synced::read(paths, url).map(|s| s.generated_at))
    };
    let synced =
        Synced::read(paths, url).filter(|s| held.as_ref() == Some(&current.generated_at) && s.is_covered_by(current));
    let etag = synced.as_ref().map(|s| s.etag.as_str()).filter(|tag| !tag.is_empty());
    let mut fetched = get(url, etag)?;
    // EXTERNAL: a mirror may have only the uncompressed file, and then the ETag belongs to that one.
    if let (net::Fetched::NotFound, Some(plain)) = (&fetched, url.strip_suffix(".gz")) {
        fetched = get(plain, etag)?;
    }
    match fetched {
        net::Fetched::NotModified => Ok(SyncOutcome::Unchanged),
        net::Fetched::NotFound => bail!("{url}: HTTP 404 Not Found"),
        net::Fetched::Body { bytes, etag } => {
            let bytes = gunzip(&bytes, MAX_INDEX).map_err(|e| Error::new(format!("registry rejected: {e}")))?;
            let index = Index::parse(&bytes).map_err(|e| Error::new(format!("registry rejected: {e}")))?;
            if held.as_ref().is_some_and(|h| &index.generated_at < h) {
                bail!("registry rejected: it is older than the registry already in use");
            }
            let retire = synced
                .as_ref()
                .is_none_or(|s| !s.etag.is_empty() && etag.as_ref() != Some(&s.etag));
            if retire && synced_file(paths, url).try_exists()? {
                Synced {
                    etag: String::new(),
                    generated_at: held.unwrap_or_default(),
                }
                .write(paths, url)?;
            }
            receipts::write_atomic(&cache_file(paths, url), &bytes)?;
            Synced {
                etag: etag.unwrap_or_default(),
                generated_at: index.generated_at.clone(),
            }
            .write(paths, url)?;
            if index.generated_at == current.generated_at && index == *current {
                return Ok(SyncOutcome::Unchanged);
            }
            Ok(SyncOutcome::Updated(Box::new(index)))
        }
    }
}

// EXTERNAL: a mirror, or a server that already decoded it, sends plain JSON.
fn gunzip(bytes: &[u8], max: u64) -> Result<Cow<'_, [u8]>> {
    use std::io::Read;
    if !bytes.starts_with(&[0x1f, 0x8b]) {
        return Ok(bytes.into());
    }
    let mut out = Vec::new();
    flate2::read::GzDecoder::new(bytes)
        .take(max + 1)
        .read_to_end(&mut out)
        .map_err(|e| Error::new(format!("not a valid gzip file: {e}")))?;
    if out.len() as u64 > max {
        bail!("larger than {max} bytes uncompressed");
    }
    Ok(out.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new_project() -> App {
        let mut app = Index::parse(bundled().as_bytes()).unwrap().apps.remove(0);
        app.manifest.repository = "https://github.com/someone/tool".into();
        app.meta.new_project = true;
        app.meta.stars = 1;
        app.meta.created_at = Some("2026-02-11T08:00:00Z".into());
        app
    }

    #[test]
    fn each_label_its_makers_can_clear_opens_an_issue_in_their_repository() {
        let mut app = new_project();
        assert!(app.fixes().is_empty());
        app.meta.latest_version = Some("v1.2.0".into());
        app.meta.verified_build = Some(false);
        app.meta.advisories = vec![Advisory {
            id: "RUSTSEC-2024-0001".into(),
            krate: "url".into(),
            version: "2.1.0".into(),
        }];
        let fixes = app.fixes();
        assert_eq!(
            fixes.iter().map(|f| f.label).collect::<Vec<_>>(),
            ["Unverified build", "Vulnerable dependencies"]
        );
        assert_eq!(Some(fixes[1].note.clone()), app.advisories_note());
        let issue = &fixes[1].issue;
        let (form, query) = issue.split_once('?').unwrap();
        assert_eq!(form, "https://github.com/someone/tool/issues/new");
        let field = |key: &str| {
            let value = query.split('&').find_map(|p| p.strip_prefix(key)).unwrap();
            percent_encoding::percent_decode_str(value)
                .decode_utf8()
                .unwrap()
                .into_owned()
        };
        assert_eq!(field("title="), "Update crates with known vulnerabilities");
        let body = field("body=");
        assert!(
            body.contains(
                "- `url 2.1.0`: [RUSTSEC-2024-0001](https://rustsec.org/advisories/RUSTSEC-2024-0001.html)\n"
            ),
            "{body}"
        );
        assert!(
            body.starts_with(&format!("[Rustyard](https://rustyard.store/apps/{}/)", app.id())),
            "{body}"
        );
        assert!(body.contains("1.2.0 uses crates"), "{body}");
        assert!(!query.contains(' ') && !query.contains('\n'));

        app.manifest.repository = "https://codeberg.org/someone/tool".into();
        assert!(app.fixes().is_empty());
    }

    #[test]
    fn the_test_summary_lists_platforms_by_outcome() {
        use crate::compat::{Outcome, Report};
        use crate::platform::{Arch, Platform};
        let mut app = new_project();
        assert_eq!(app.tested_summary(), None);
        let version = app.meta.latest_version.clone().unwrap_or_default();
        app.meta.latest_version = Some(version.clone());
        let test = |os, arch, outcome| Report {
            platform: Platform { os, arch },
            version: version.clone(),
            sha256: None,
            outcome,
            tested_at: "2026-12-18T10:00:00Z".into(),
            detail: None,
        };
        app.meta.tested = vec![
            test(Os::Windows, Arch::Aarch64, Outcome::Fails),
            test(Os::Linux, Arch::X86_64, Outcome::Starts),
            test(Os::Macos, Arch::Aarch64, Outcome::Starts),
            test(Os::Linux, Arch::Aarch64, Outcome::Starts),
        ];
        assert_eq!(
            app.tested_summary().unwrap(),
            "Installs and starts on macOS ARM64, Linux x86-64 and Linux ARM64; failed on Windows ARM64"
        );
        app.meta.tested.truncate(1);
        assert_eq!(app.tested_summary().unwrap(), "Failed on Windows ARM64");
    }

    #[test]
    fn a_new_project_says_what_is_known_about_its_file() {
        let sha = "ab".repeat(32);
        let mut app = new_project();
        let warning = app.new_project_warning(Some(&sha), NOW);
        assert!(
            warning[0].starts_with("New project: 1 star, on GitHub since February 2026."),
            "{warning:?}"
        );
        assert_eq!(
            warning[1],
            "Published by someone/tool on GitHub: https://github.com/someone/tool"
        );
        assert!(warning[2].starts_with("GitHub has no build record"), "{warning:?}");

        app.meta.attested = vec![sha.clone()];
        let warning = app.new_project_warning(Some(&sha), NOW);
        assert_eq!(
            warning[2],
            "GitHub confirms this file was built by GitHub Actions in someone/tool."
        );
        assert_eq!(app.new_project_warning(None, NOW).len(), 2);
    }

    const NOW: u64 = 1_797_500_000;

    #[test]
    fn funding_links_round_trip_and_are_left_out_when_empty() {
        let mut index = Index::parse(bundled().as_bytes()).unwrap();
        let json = serde_json::to_string(&index).unwrap();
        assert!(!json.contains("\"funding\""), "an index without links writes no field");

        index.apps[0].meta.funding = vec![
            funding::Link {
                label: "Liberapay".into(),
                url: "https://liberapay.com/a".into(),
            },
            funding::Link {
                label: "Bad".into(),
                url: "http://example.com".into(),
            },
        ];
        let json = serde_json::to_string(&index).unwrap();
        let back = Index::parse(json.as_bytes()).unwrap();
        assert_eq!(back, index);
        let shown: Vec<&str> = back.apps[0].funding().map(|l| l.url.as_str()).collect();
        assert_eq!(shown, ["https://liberapay.com/a"]);

        #[derive(Deserialize)]
        struct OldMeta {
            #[allow(dead_code)]
            stars: u64,
        }
        #[derive(Deserialize)]
        struct OldApp {
            #[allow(dead_code)]
            meta: OldMeta,
        }
        #[derive(Deserialize)]
        struct OldIndex {
            apps: Vec<OldApp>,
        }
        let old: OldIndex = serde_json::from_str(&json).unwrap();
        assert_eq!(old.apps.len(), index.apps.len());
    }

    #[test]
    fn a_fresh_release_of_a_new_project_is_called_out() {
        let mut app = new_project();
        app.meta.latest_version = Some("v0.4.0".into());
        let at = |secs_ago: u64| Some(crate::policy::rfc3339(NOW - secs_ago));
        app.meta.released_at = at(3_600);
        assert_eq!(
            app.new_project_warning(None, NOW)[1],
            "New release: 0.4.0 came out today, so few people have tried it yet."
        );
        app.meta.released_at = at(86_400 + 60);
        assert!(app.new_project_warning(None, NOW)[1].contains("came out yesterday"));
        app.meta.released_at = at(3 * 86_400 + 60);
        assert!(app.new_project_warning(None, NOW)[1].contains("came out 3 days ago"));
        app.meta.released_at = at(8 * 86_400);
        assert!(
            !app.new_project_warning(None, NOW)
                .iter()
                .any(|l| l.starts_with("New release"))
        );
    }

    #[test]
    fn established_projects_have_no_warning() {
        let mut app = new_project();
        app.meta.new_project = false;
        assert!(app.new_project_note().is_none());
        assert!(app.new_project_warning(Some(&"ab".repeat(32)), NOW).is_empty());
    }

    #[test]
    fn bundled_index_is_valid() {
        let index = Index::parse(bundled().as_bytes()).unwrap();
        assert_eq!(index.generated_at, BUNDLED_GENERATED_AT);
        assert!(!index.apps.is_empty());
        let mut ids: Vec<_> = index.apps.iter().map(|a| a.id()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), index.apps.len(), "duplicate ids");
    }

    #[test]
    fn normalize_names() {
        assert_eq!(normalize("VS Code"), "vscode");
        assert_eq!(normalize("Visual-Studio Code"), "visualstudiocode");
    }

    #[test]
    fn every_way_to_compare_normalized_names_agrees() {
        let names = [
            "",
            "-",
            "grep",
            "VS Code",
            "7-Zip",
            "Größe",
            "İstanbul",
            "ΣΑΣ",
            "K8s",
            "\u{212a}8s",
            "日本語 IME",
            "e\u{301}t",
        ];
        for s in names {
            let slow: String = normalized(s).collect();
            assert_eq!(normalize(s), slow);
            assert_eq!(normal_form(s), slow);
            for n in names.map(normalize) {
                assert_eq!(normalizes_to(s, &n), slow == n, "{s} {n}");
                assert_eq!(normalizes_to_start(s, &n), slow.starts_with(&n), "{s} {n}");
            }
        }
    }

    #[test]
    fn unofficial_reaches_clients_through_meta() {
        let mut index = Index::parse(bundled().as_bytes()).unwrap();
        let app = &mut index.apps[0];
        app.manifest.unofficial = Some("Instagram".into());
        app.meta.unofficial = Some("Instagram".into());
        let json = serde_json::to_string(&index).unwrap();
        let parsed = Index::parse(json.as_bytes()).unwrap();
        let app = &parsed.apps[0];
        assert_eq!(app.unofficial(), Some("Instagram"));
        assert_eq!(
            app.unofficial_note().as_deref(),
            Some("Unofficial Instagram client: not made or approved by Instagram.")
        );
        // EXTERNAL: Rustyard 0.4 refuses unknown fields in `manifest` and ignores them in `meta`.
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(value["apps"][0]["manifest"].get("unofficial").is_none());
        assert_eq!(value["apps"][0]["meta"]["unofficial"], "Instagram");
        assert_eq!(parsed.apps[1].unofficial(), None);
    }

    #[test]
    fn native_only_reaches_clients_through_meta() {
        let mut index = Index::parse(bundled().as_bytes()).unwrap();
        let app = &mut index.apps[0];
        app.manifest.install = Manifest::parse(
            "name = \"x\"\nrepository = \"https://github.com/a/x\"\n[install.windows]\ntype = \"zip\"\nemulation = false\n",
            "x",
        )
        .unwrap()
        .install;
        app.meta.native_only = app.manifest.native_only();
        let json = serde_json::to_string(&index).unwrap();
        assert!(!json.contains("\"emulation\""));
        let parsed = Index::parse(json.as_bytes()).unwrap();
        assert!(parsed.apps[0].native_only(Os::Windows));
        assert!(!parsed.apps[0].native_only(Os::Macos));
        assert!(!parsed.apps[1].native_only(Os::Windows));
    }

    #[test]
    fn blocks_reach_new_clients_and_older_ones_still_accept_the_index() {
        let mut index = Index::parse(bundled().as_bytes()).unwrap();
        index.blocked.push(Block {
            app: "foo".into(),
            versions: vec!["v1.4.0".into()],
            sha256: vec![],
            reason: "Compromised.".into(),
            date: "2026-12-17".into(),
        });
        let json = serde_json::to_string(&index).unwrap();
        let parsed = Index::parse(json.as_bytes()).unwrap();
        assert_eq!(parsed.block("foo", Some("1.4.0"), None).unwrap().reason, "Compromised.");
        assert!(parsed.block("foo", Some("1.4.1"), None).is_none());
        assert!(parsed.block("bar", Some("1.4.0"), None).is_none());

        // EXTERNAL: Rustyard before 0.6 reads the index without `blocked` and ignores unknown fields.
        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct OldIndex {
            schema: u32,
            generated_at: String,
            apps: Vec<App>,
            #[serde(default)]
            incumbents: Vec<Incumbent>,
            #[serde(default)]
            rustyard: Option<self_update::Release>,
        }
        let old: OldIndex = serde_json::from_str(&json).unwrap();
        assert_eq!(old.apps.len(), index.apps.len());
        let receipt = |version: &str, sha256: Option<&str>| receipts::Receipt {
            id: "foo".into(),
            name: "Foo".into(),
            version: version.into(),
            method: receipts::Method::Managed {
                format: crate::assets::Format::Zip,
            },
            source: String::new(),
            verification: receipts::Verification::Unverified,
            installed_at: 0,
            files: vec![],
            executables: vec![],
            launch: None,
            gui: false,
            replaces: vec![],
            copies: Default::default(),
            sha256: sha256.map(str::to_string),
        };
        let mut parsed = parsed;
        parsed.blocked[0].sha256.push("ab".repeat(32));
        let installed = [
            receipt("v1.4.0", None),
            receipt("v1.3.0", Some(&"AB".repeat(32))),
            receipt("v1.3.0", None),
        ];
        let hits = parsed.blocked_installs(&installed);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[1].0.version, "v1.3.0");
        index.blocked.clear();
        assert!(!serde_json::to_string(&index).unwrap().contains("\"blocked\""));
    }

    #[test]
    fn accepts_survive_the_index_and_an_unreadable_one_is_dropped() {
        let policy = crate::policy::Policy::parse(
            "[[accept]]\napp = \"foo\"\nrepo_id = 1\nowner_id = 2\nversion = \"v1\"\n\
             [[accept]]\napp = \"bar\"\nrolling = \"nightly\"\nworkflow = \".github/workflows/nightly.yml\"\n",
        )
        .unwrap();
        let mut index = Index::parse(bundled().as_bytes()).unwrap();
        index.accepted.clone_from(&policy.accept);
        let mut json = serde_json::to_value(&index).unwrap();
        assert_eq!(
            Index::parse(json.to_string().as_bytes()).unwrap().accepted,
            policy.accept
        );
        json["accepted"][0]["added_later"] = true.into();
        assert_eq!(
            Index::parse(json.to_string().as_bytes()).unwrap().accepted,
            policy.accept[1..]
        );
    }

    #[test]
    fn partial_rust_comes_last_and_is_left_out_of_old_indexes() {
        let mut index = Index::parse(bundled().as_bytes()).unwrap();
        let grep = index.incumbent("grep").unwrap().clone();
        let first = index.alternatives_for(&grep)[0].0.id().to_string();
        index
            .apps
            .iter_mut()
            .find(|a| a.id() == first)
            .unwrap()
            .meta
            .partial_rust = true;
        let after = index.alternatives_for(&grep);
        assert_eq!(after.last().unwrap().0.id(), first);
        let json = serde_json::to_value(&index).unwrap();
        let apps = json["apps"].as_array().unwrap();
        assert_eq!(
            apps.iter().filter(|a| a["meta"].get("partial_rust").is_some()).count(),
            1
        );
        let app = index.app(&first).unwrap();
        assert!(
            app.partial_rust_note()
                .unwrap()
                .contains(&format!("{}%", app.meta.rust_percent))
        );
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        use std::io::Write;
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
        e.write_all(bytes).unwrap();
        e.finish().unwrap()
    }

    fn respond(status: &'static str, etag: &'static str, body: Vec<u8>) -> net::tests::Reply {
        Box::new(move |s| {
            use std::io::Write;
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nETag: {etag}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            s.write_all(head.as_bytes()).unwrap();
            s.write_all(&body).unwrap();
        })
    }

    fn newer() -> (Index, Vec<u8>) {
        let mut index = Index::parse(bundled().as_bytes()).unwrap();
        index.generated_at = "2999-01-01T00:00:00Z".into();
        let json = serde_json::to_vec(&index).unwrap();
        (index, json)
    }

    fn sync_from(paths: &Paths, served: &str, current: &Index) -> Result<SyncOutcome> {
        let client = net::tests::test_client();
        sync_with(paths, DEFAULT_URL, current, &|url, etag| {
            let url = if url == DEFAULT_URL {
                served
            } else {
                served.trim_end_matches(".gz")
            };
            net::get_if_changed_with(&client, url, etag)
        })
    }

    const OWN: &str = "https://example.org/index.json";

    fn sync_offline(paths: &Paths, url: &str, index: &Index, etag: &str) -> (Result<SyncOutcome>, Option<String>) {
        let sent = std::cell::RefCell::new(None);
        let outcome = sync_with(paths, url, &load(paths, url), &|_, tag| {
            *sent.borrow_mut() = tag.map(str::to_owned);
            Ok(net::Fetched::Body {
                bytes: serde_json::to_vec(index).unwrap(),
                etag: Some(etag.into()),
            })
        });
        (outcome, sent.into_inner())
    }

    fn dated(generated_at: &str) -> Index {
        let mut index = Index::parse(bundled().as_bytes()).unwrap();
        index.apps.truncate(1);
        index.generated_at = generated_at.into();
        index
    }

    fn accepted(outcome: Result<SyncOutcome>, index: &Index) -> bool {
        matches!(outcome, Ok(SyncOutcome::Updated(ref i)) if **i == *index)
    }

    fn rejected_as_older(outcome: Result<SyncOutcome>) -> bool {
        outcome.is_err_and(|e| e.to_string().contains("older than the registry"))
    }

    #[test]
    fn another_registry_is_used_though_its_index_is_older_than_the_snapshot() {
        let dir = crate::archive::tests::temp_dir("registry-own");
        let paths = Paths::under(dir.clone());
        let snapshot = Index::parse(bundled().as_bytes()).unwrap();
        let own = dated("2000-01-02T00:00:00Z");

        let (outcome, sent) = sync_offline(&paths, OWN, &own, "own");
        assert!(accepted(outcome, &own));
        assert_eq!(sent, None);
        assert_eq!(load(&paths, OWN), own);
        assert_eq!(load(&paths, DEFAULT_URL), snapshot);

        let (outcome, sent) = sync_offline(&paths, OWN, &dated("2000-01-01T00:00:00Z"), "old");
        assert!(rejected_as_older(outcome));
        assert_eq!(sent.as_deref(), Some("own"));

        std::fs::write(cache_file(&paths, OWN), "damaged").unwrap();
        assert_eq!(load(&paths, OWN), snapshot);
        let older = dated("2000-01-01T00:00:00Z");
        assert!(rejected_as_older(sync_offline(&paths, OWN, &older, "old").0));
        let (outcome, sent) = sync_offline(&paths, OWN, &own, "own");
        assert!(accepted(outcome, &own));
        assert_eq!(sent, None);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_older_official_index_is_refused_after_using_another_registry() {
        let dir = crate::archive::tests::temp_dir("registry-rollback");
        let paths = Paths::under(dir.clone());
        let newest = dated("2999-01-01T00:00:00Z");
        assert!(accepted(sync_offline(&paths, DEFAULT_URL, &newest, "a").0, &newest));
        let own = dated("2000-01-01T00:00:00Z");
        assert!(accepted(sync_offline(&paths, OWN, &own, "b").0, &own));
        let older = dated("2998-01-01T00:00:00Z");
        for url in [DEFAULT_URL, LEGACY_URL, &DEFAULT_URL.replace("github", "GitHub")] {
            assert!(rejected_as_older(sync_offline(&paths, url, &older, "c").0), "{url}");
            assert_eq!(load(&paths, url), newest);
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_older_index_is_refused_when_the_record_lags_behind_the_cache() {
        let dir = crate::archive::tests::temp_dir("registry-lag");
        let paths = Paths::under(dir.clone());
        for url in [DEFAULT_URL, OWN] {
            let first = dated("2997-01-01T00:00:00Z");
            assert!(accepted(sync_offline(&paths, url, &first, "a").0, &first));
            let newest = serde_json::to_vec(&dated("2999-01-01T00:00:00Z")).unwrap();
            std::fs::write(cache_file(&paths, url), newest).unwrap();
            let older = dated("2998-01-01T00:00:00Z");
            assert!(rejected_as_older(sync_offline(&paths, url, &older, "b").0), "{url}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn an_index_without_an_etag_retires_the_previous_validator() {
        let dir = crate::archive::tests::temp_dir("registry-no-tag");
        let paths = Paths::under(dir.clone());
        let first = dated("2998-01-01T00:00:00Z");
        let next = dated("2999-01-01T00:00:00Z");
        assert!(accepted(sync_offline(&paths, OWN, &first, "first").0, &first));

        let untagged = |_: &str, sent: Option<&str>| {
            assert_eq!(sent, Some("first"));
            Ok(net::Fetched::Body {
                bytes: serde_json::to_vec(&next).unwrap(),
                etag: None,
            })
        };
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            const SHARE_READ: u32 = 1;
            let _lock = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(SHARE_READ)
                .open(synced_file(&paths, OWN))
                .unwrap();
            assert!(sync_with(&paths, OWN, &first, &untagged).is_err());
            assert_eq!(load(&paths, OWN), first);
        }
        assert!(accepted(sync_with(&paths, OWN, &first, &untagged), &next));
        assert_eq!(load(&paths, OWN), next);
        assert_eq!(Synced::read(&paths, OWN).unwrap().generated_at, next.generated_at);
        let (outcome, sent) = sync_offline(&paths, OWN, &next, "next");
        assert_eq!(sent, None);
        assert!(matches!(outcome, Ok(SyncOutcome::Unchanged)));
        assert_eq!(sync_offline(&paths, OWN, &next, "next").1.as_deref(), Some("next"));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn syncs_the_gzipped_index_and_its_etag() {
        let dir = crate::archive::tests::temp_dir("registry-gz");
        let paths = Paths::under(dir.clone());
        let current = Index::parse(bundled().as_bytes()).unwrap();
        let (index, json) = newer();
        let (url, server) = net::tests::serve(vec![
            respond("200 OK", "\"gz1\"", gzip(&json)),
            respond("304 Not Modified", "\"gz1\"", Vec::new()),
        ]);
        let url = format!("{url}.json.gz");
        let SyncOutcome::Updated(got) = sync_from(&paths, &url, &current).unwrap() else {
            panic!("expected an update");
        };
        assert_eq!(*got, index);
        assert_eq!(std::fs::read(cache_file(&paths, DEFAULT_URL)).unwrap(), json);
        assert!(matches!(sync_from(&paths, &url, &got).unwrap(), SyncOutcome::Unchanged));
        let requests = server.join().unwrap();
        assert!(requests[0].starts_with("get /file.json.gz "), "{}", requests[0]);
        assert!(!requests[0].contains("if-none-match"));
        assert!(requests[1].contains("if-none-match: \"gz1\"\r\n"), "{}", requests[1]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn falls_back_to_the_uncompressed_index() {
        let dir = crate::archive::tests::temp_dir("registry-gz-404");
        let paths = Paths::under(dir.clone());
        let current = Index::parse(bundled().as_bytes()).unwrap();
        let (index, json) = newer();
        let (url, server) = net::tests::serve(vec![
            respond("404 Not Found", "\"x\"", Vec::new()),
            respond("200 OK", "\"plain\"", json.clone()),
            respond("404 Not Found", "\"x\"", Vec::new()),
            respond("304 Not Modified", "\"plain\"", Vec::new()),
        ]);
        let url = format!("{url}.json.gz");
        assert!(matches!(sync_from(&paths, &url, &current).unwrap(), SyncOutcome::Updated(ref i) if **i == index));
        assert!(matches!(
            sync_from(&paths, &url, &index).unwrap(),
            SyncOutcome::Unchanged
        ));
        let requests = server.join().unwrap();
        assert!(requests[1].starts_with("get /file.json "), "{}", requests[1]);
        for r in &requests[2..] {
            assert!(r.contains("if-none-match: \"plain\"\r\n"), "{r}");
        }
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_damaged_cache_is_downloaded_again() {
        for damaged in ["{\"generated_at\": \"2999", "", "not json"] {
            let dir = crate::archive::tests::temp_dir("registry-damaged");
            let paths = Paths::under(dir.clone());
            let (index, json) = newer();
            let (url, server) = net::tests::serve(vec![
                respond("200 OK", "\"e1\"", json.clone()),
                respond("200 OK", "\"e1\"", json),
                respond("304 Not Modified", "\"e1\"", Vec::new()),
            ]);
            sync_from(&paths, &url, &load(&paths, DEFAULT_URL)).unwrap();
            std::fs::write(cache_file(&paths, DEFAULT_URL), damaged).unwrap();
            let outcome = sync_from(&paths, &url, &load(&paths, DEFAULT_URL)).unwrap();
            assert!(
                matches!(outcome, SyncOutcome::Updated(ref i) if **i == index),
                "{damaged}"
            );
            assert_eq!(load(&paths, DEFAULT_URL), index);
            let outcome = sync_from(&paths, &url, &index).unwrap();
            assert!(matches!(outcome, SyncOutcome::Unchanged));
            let requests = server.join().unwrap();
            assert!(!requests[1].contains("if-none-match"), "{}", requests[1]);
            assert!(requests[2].contains("if-none-match: \"e1\"\r\n"), "{}", requests[2]);
            std::fs::remove_dir_all(dir).ok();
        }
    }

    #[test]
    fn an_etag_is_sent_only_for_an_index_not_newer_than_the_one_in_use() {
        let current = Index::parse(bundled().as_bytes()).unwrap();
        let recorded = |generated_at: &str| format!("\"e1\"\n{generated_at}");
        for (record, sent) in [
            (recorded("2000-01-01T00:00:00Z"), true),
            (recorded(&current.generated_at), true),
            (recorded("2999-01-01T00:00:00Z"), false),
            ("\"e1\"".into(), false),
        ] {
            let dir = crate::archive::tests::temp_dir("registry-synced");
            let paths = Paths::under(dir.clone());
            receipts::write_atomic(&synced_file(&paths, DEFAULT_URL), record.as_bytes()).unwrap();
            let (url, server) = net::tests::serve(vec![respond("304 Not Modified", "\"e1\"", Vec::new())]);
            let outcome = sync_from(&paths, &url, &current).unwrap();
            assert!(matches!(outcome, SyncOutcome::Unchanged));
            let requests = server.join().unwrap();
            assert_eq!(requests[0].contains("if-none-match: \"e1\"\r\n"), sent, "{record}");
            std::fs::remove_dir_all(dir).ok();
        }
    }

    #[test]
    fn gunzip_is_capped() {
        let json = br#"{"schema": 1}"#;
        assert_eq!(&*gunzip(json, 4).unwrap(), json, "plain JSON passes through");
        assert_eq!(&*gunzip(&gzip(json), 100).unwrap(), json);
        let bomb = gzip(&vec![b' '; 10_000]);
        assert!(bomb.len() < 100);
        let e = gunzip(&bomb, 9_999).unwrap_err().to_string();
        assert!(e.contains("larger than 9999 bytes"), "{e}");
        assert!(gunzip(&gzip(json)[..10], 100).is_err(), "truncated");
    }

    #[test]
    fn load_uses_the_cache_only_when_it_is_valid_and_not_older() {
        let dir = crate::archive::tests::temp_dir("registry-load");
        let paths = Paths::under(dir.clone());
        std::fs::create_dir_all(&paths.cache).unwrap();
        let bundled = Index::parse(bundled().as_bytes()).unwrap();
        assert_eq!(load(&paths, DEFAULT_URL), bundled, "no cache");
        let cached = |generated_at: &str| {
            let mut i = bundled.clone();
            i.generated_at = generated_at.into();
            i.apps.truncate(1);
            std::fs::write(cache_file(&paths, DEFAULT_URL), serde_json::to_vec(&i).unwrap()).unwrap();
            i
        };
        let newer = cached("2999-01-01T00:00:00Z");
        assert_eq!(load(&paths, DEFAULT_URL), newer);
        cached("2000-01-01T00:00:00Z");
        assert_eq!(load(&paths, DEFAULT_URL), bundled, "older than the snapshot");
        let mut invalid = serde_json::to_value(&newer).unwrap();
        invalid["schema"] = 99.into();
        std::fs::write(cache_file(&paths, DEFAULT_URL), invalid.to_string()).unwrap();
        assert_eq!(load(&paths, DEFAULT_URL), bundled, "newer but invalid");
        std::fs::write(cache_file(&paths, DEFAULT_URL), "{\"generated_at\": \"2999").unwrap();
        assert_eq!(load(&paths, DEFAULT_URL), bundled, "truncated");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_bad_schema() {
        let bad = r#"{"schema": 99, "generated_at": "2030-01-01T00:00:00Z", "apps": []}"#;
        assert!(Index::parse(bad.as_bytes()).is_err());
    }
}
